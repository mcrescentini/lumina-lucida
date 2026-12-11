//! Phase 6 UI: index maintenance, libraries, advanced search, saved searches, quick filter.

use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::{Receiver, unbounded};
use egui::{RichText, Ui};

use super::App;
use crate::index::{Index, Query, SavedSearch};
use crate::meta::Label;
use crate::{cache, catalog, theme};

pub enum IndexMsg {
    Progress(usize),
    Done(usize),
}

#[derive(Default)]
pub struct SearchUi {
    pub open: bool,
    query: Query,
    save_name: String,
    indexing: Option<Receiver<IndexMsg>>,
    progress: Option<usize>,
    last: Option<String>,
}

/// Searchable text and the index entry (facets of the Filter panel) of each item.
pub type Hay = (u64, Vec<(usize, String, crate::index::Entry)>);

impl App {
    /// Keeps the index of the shown items fresh in the background and collects their searchable text.
    pub(super) fn start_indexing(&mut self) {
        let index = self.index.clone();
        let items = self.items.clone();
        let tx = self.hay_tx.clone();
        let epoch = self.epoch;
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            for (chunk_no, chunk) in items.chunks(48).enumerate() {
                // Without the index database (read-only disk…), read the files directly.
                let entries = match &index {
                    Some(index) => index.refresh(chunk),
                    None => chunk.iter().map(crate::index::entry_for).collect(),
                };
                let hay = entries.into_iter().enumerate().map(|(i, e)| (chunk_no * 48 + i, e.haystack(), e)).collect();
                if tx.send((epoch, hay)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn poll_index(&mut self) {
        let mut changed = false;
        while let Ok((epoch, hay)) = self.hay_rx.try_recv() {
            if epoch == self.epoch {
                for (i, text, entry) in hay {
                    self.haystack.insert(i, text);
                    self.entries.insert(i, entry);
                }
                changed = true;
            }
        }
        if changed && (!self.quick.trim().is_empty() || self.facets.active()) {
            self.rebuild_view();
        }
        if let Some(rx) = &self.search.indexing {
            while let Ok(m) = rx.try_recv() {
                match m {
                    IndexMsg::Progress(n) => self.search.progress = Some(n),
                    IndexMsg::Done(n) => {
                        self.search.progress = None;
                        self.search.indexing = None;
                        self.status = tf!("Indicizzazione completata: {n} foto", "Indexing complete: {n} photos");
                        break;
                    }
                }
            }
        }
    }

    pub(super) fn quick_match(&self, idx: usize) -> bool {
        let q = self.quick.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let name = self.items[idx].name.to_lowercase();
        let hay = self.haystack.get(&idx);
        q.split_whitespace().all(|w| name.contains(w) || hay.is_some_and(|h| h.contains(w)))
    }

    fn index_libraries(&mut self, roots: Vec<PathBuf>) {
        let Some(index) = self.index.clone() else { return };
        let (tx, rx) = unbounded();
        self.search.indexing = Some(rx);
        self.search.progress = Some(0);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut total = 0;
            for r in roots {
                let base = total;
                total += index.index_tree(&r, |n| {
                    let _ = tx.send(IndexMsg::Progress(base + n));
                    ctx.request_repaint();
                });
            }
            let _ = tx.send(IndexMsg::Done(total));
            ctx.request_repaint();
        });
    }

    fn run_search(&mut self, q: Query, name: &str) {
        let Some(index) = self.index.clone() else {
            self.status = tx!("Indice non disponibile", "Index not available").into();
            return;
        };
        let hits: Vec<PathBuf> = index.all().into_iter().filter(|(p, e)| q.matches(p, e)).map(|(p, _)| p).collect();
        let total = hits.len();
        let online: Vec<PathBuf> = hits.into_iter().filter(|p| p.exists()).collect();
        // Bring the sidecars along so ratings and labels show.
        let mut files = online.clone();
        for p in &online {
            if let (Some(dir), Some(stem)) = (p.parent(), p.file_stem()) {
                for ext in ["xmp", "XMP"] {
                    let s = dir.join(format!("{}.{ext}", stem.to_string_lossy()));
                    if s.exists() {
                        files.push(s);
                    }
                }
            }
        }
        let items = catalog::group(files);
        let n = items.len();
        self.set_items(items, Vec::new(), None, None);
        self.collection = Some(name.to_string());
        self.status = if total > n { tf!("{n} risultati ({} su dischi non collegati)", "{n} results ({} on disconnected drives)", total - n) } else { tf!("{n} risultati", "{n} results") };
        self.search.last = Some(name.to_string());
    }

    pub(super) fn saved_searches_panel(&mut self, ui: &mut Ui) {
        if self.prefs.saved_searches.is_empty() {
            return;
        }
        ui.add_space(14.0);
        ui.label(RichText::new(tx!("RICERCHE SALVATE", "SAVED SEARCHES")).small().color(theme::TEXT_DIM()));
        let mut run = None;
        let mut remove = None;
        for (i, s) in self.prefs.saved_searches.iter().enumerate() {
            ui.horizontal(|ui| {
                let on = self.collection.as_deref() == Some(s.name.as_str());
                if ui.selectable_label(on, &s.name).clicked() {
                    run = Some(s.clone());
                }
                if ui.small_button("×").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.prefs.saved_searches.remove(i);
        }
        if let Some(s) = run {
            self.run_search(s.query, &s.name);
        }
    }

    pub(super) fn search_window(&mut self, ctx: &egui::Context) {
        if !self.search.open {
            return;
        }
        let mut open = true;
        let mut go = false;
        let mut save = false;
        let mut add_lib = None;
        let mut reindex = false;
        let mut clear_cache = false;
        let index_len = self.index.as_ref().map_or(0, |i| i.len());
        egui::Window::new(tx!("Ricerca", "Search")).open(&mut open).default_width(520.0).show(ctx, |ui| {
            let q = &mut self.search.query;
            egui::Grid::new("search").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label(tx!("Testo", "Text"));
                ui.add(egui::TextEdit::singleline(&mut q.text).hint_text(tx!("nome, keyword, didascalia, luogo, autore…", "name, keyword, caption, place, creator…")).desired_width(320.0));
                ui.end_row();
                ui.label(tx!("Nome file", "File name"));
                ui.text_edit_singleline(&mut q.name);
                ui.end_row();
                ui.label(tx!("Keyword esatta", "Exact keyword"));
                ui.text_edit_singleline(&mut q.keyword);
                ui.end_row();
                ui.label(tx!("Fotocamera", "Camera"));
                ui.text_edit_singleline(&mut q.camera);
                ui.end_row();
                ui.label(tx!("Obiettivo", "Lens"));
                ui.text_edit_singleline(&mut q.lens);
                ui.end_row();
                ui.label(tx!("Stelle minime", "Minimum stars"));
                ui.horizontal(|ui| {
                    for (v, t) in [(0i8, tx!("Tutte", "All")), (1, "1+"), (2, "2+"), (3, "3+"), (4, "4+"), (5, "5"), (-1, tx!("Scartate", "Rejected"))] {
                        ui.selectable_value(&mut q.min_rating, v, t);
                    }
                });
                ui.end_row();
                ui.label(tx!("Etichetta", "Label"));
                egui::ComboBox::from_id_salt("q-label").selected_text(q.label.clone().unwrap_or_else(|| tx!("Qualsiasi", "Any").into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut q.label, None, tx!("Qualsiasi", "Any"));
                    for l in Label::ALL {
                        ui.selectable_value(&mut q.label, Some(l.xmp_name().to_string()), l.name());
                    }
                });
                ui.end_row();
                ui.label(tx!("Solo con tag", "Tagged only"));
                ui.checkbox(&mut q.tagged_only, "");
                ui.end_row();
                ui.label(tx!("Date (AAAA-MM-GG)", "Dates (YYYY-MM-DD)"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut q.date_from).hint_text(tx!("da", "from")).desired_width(100.0));
                    ui.add(egui::TextEdit::singleline(&mut q.date_to).hint_text(tx!("a", "to")).desired_width(100.0));
                });
                ui.end_row();
                ui.label(tx!("Dentro la cartella", "Inside folder"));
                ui.text_edit_singleline(&mut q.under);
                ui.end_row();
                ui.label(tx!("Vicino a (lat, lon)", "Near (lat, lon)"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut q.near).hint_text("45.46, 9.19").desired_width(140.0));
                    ui.add(egui::DragValue::new(&mut q.radius_km).range(0.0..=20000.0).suffix(" km"));
                });
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(tx!("Cerca", "Search")).fill(theme::ACCENT())).clicked() {
                    go = true;
                }
                ui.add(egui::TextEdit::singleline(&mut self.search.save_name).hint_text(tx!("nome ricerca", "search name")).desired_width(150.0));
                if ui.add_enabled(!self.search.save_name.trim().is_empty(), egui::Button::new(tx!("Salva ricerca", "Save search"))).clicked() {
                    save = true;
                }
            });
            ui.separator();
            ui.label(RichText::new(tx!("LIBRERIE INDICIZZATE", "INDEXED LIBRARIES")).small().color(theme::TEXT_DIM()));
            let mut remove = None;
            for (i, l) in self.prefs.libraries.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(l.display().to_string());
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.prefs.libraries.remove(i);
            }
            ui.horizontal(|ui| {
                if ui.button(tx!("Aggiungi libreria…", "Add library…")).clicked() {
                    add_lib = rfd::FileDialog::new().pick_folder();
                }
                if ui.add_enabled(self.search.indexing.is_none() && !self.prefs.libraries.is_empty(), egui::Button::new(tx!("Reindicizza", "Reindex"))).clicked() {
                    reindex = true;
                }
            });
            let state = match self.search.progress {
                Some(n) => tf!("Indicizzazione in corso: {n} foto…", "Indexing: {n} photos…"),
                None => tf!("{index_len} foto nell'indice. Le cartelle aperte vengono indicizzate automaticamente.", "{index_len} photos in the index. Opened folders are indexed automatically."),
            };
            ui.label(RichText::new(state).color(theme::TEXT_DIM()));
            ui.separator();
            if let Some(d) = cache::default_dir() {
                let (size, n) = cache::usage(&d);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tf!("Cache miniature: {n} file, {:.1} MB", "Thumbnail cache: {n} files, {:.1} MB", size as f64 / 1e6)).color(theme::TEXT_DIM()));
                    if ui.small_button(tx!("Svuota", "Clear")).clicked() {
                        clear_cache = true;
                    }
                });
            }
        });
        if go {
            let q = self.search.query.clone();
            self.run_search(q, tx!("Ricerca", "Search"));
        }
        if save {
            let name = self.search.save_name.trim().to_string();
            self.prefs.saved_searches.retain(|s| s.name != name);
            self.prefs.saved_searches.push(SavedSearch { name: name.clone(), query: self.search.query.clone() });
            self.status = tf!("Ricerca \"{name}\" salvata", "Search \"{name}\" saved");
        }
        if let Some(d) = add_lib {
            if !self.prefs.libraries.contains(&d) {
                self.prefs.libraries.push(d.clone());
            }
            self.index_libraries(vec![d]);
        }
        if reindex {
            let libs = self.prefs.libraries.clone();
            self.index_libraries(libs);
        }
        if clear_cache && let Some(d) = cache::default_dir() {
            let _ = cache::clear(&d);
        }
        if !open {
            self.search.open = false;
        }
    }
}

pub fn open_index() -> Option<Arc<Index>> {
    let p = Index::default_path()?;
    match Index::open(&p) {
        Ok(i) => Some(Arc::new(i)),
        Err(e) => {
            log::warn!("Indice non disponibile ({}): {e}", p.display());
            None
        }
    }
}
