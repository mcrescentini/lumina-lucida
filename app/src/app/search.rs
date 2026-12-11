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

pub type Hay = (u64, Vec<(usize, String)>);

impl App {
    /// Keeps the index of the shown items fresh in the background and collects their searchable text.
    pub(super) fn start_indexing(&mut self) {
        let Some(index) = self.index.clone() else { return };
        let items = self.items.clone();
        let tx = self.hay_tx.clone();
        let epoch = self.epoch;
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            for (chunk_no, chunk) in items.chunks(48).enumerate() {
                let entries = index.refresh(chunk);
                let hay = entries.iter().enumerate().map(|(i, e)| (chunk_no * 48 + i, e.haystack())).collect();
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
                self.haystack.extend(hay);
                changed = true;
            }
        }
        if changed && !self.quick.trim().is_empty() {
            self.rebuild_view();
        }
        if let Some(rx) = &self.search.indexing {
            while let Ok(m) = rx.try_recv() {
                match m {
                    IndexMsg::Progress(n) => self.search.progress = Some(n),
                    IndexMsg::Done(n) => {
                        self.search.progress = None;
                        self.search.indexing = None;
                        self.status = format!("Indicizzazione completata: {n} foto");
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
            self.status = "Indice non disponibile".into();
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
        self.status = if total > n { format!("{n} risultati ({} su dischi non collegati)", total - n) } else { format!("{n} risultati") };
        self.search.last = Some(name.to_string());
    }

    pub(super) fn saved_searches_panel(&mut self, ui: &mut Ui) {
        if self.prefs.saved_searches.is_empty() {
            return;
        }
        ui.add_space(14.0);
        ui.label(RichText::new("RICERCHE SALVATE").small().color(theme::TEXT_DIM()));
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
        egui::Window::new("Ricerca").open(&mut open).default_width(520.0).show(ctx, |ui| {
            let q = &mut self.search.query;
            egui::Grid::new("search").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Testo");
                ui.add(egui::TextEdit::singleline(&mut q.text).hint_text("nome, keyword, didascalia, luogo, autore…").desired_width(320.0));
                ui.end_row();
                ui.label("Nome file");
                ui.text_edit_singleline(&mut q.name);
                ui.end_row();
                ui.label("Keyword esatta");
                ui.text_edit_singleline(&mut q.keyword);
                ui.end_row();
                ui.label("Fotocamera");
                ui.text_edit_singleline(&mut q.camera);
                ui.end_row();
                ui.label("Obiettivo");
                ui.text_edit_singleline(&mut q.lens);
                ui.end_row();
                ui.label("Stelle minime");
                ui.horizontal(|ui| {
                    for (v, t) in [(0i8, "Tutte"), (1, "1+"), (2, "2+"), (3, "3+"), (4, "4+"), (5, "5"), (-1, "Scartate")] {
                        ui.selectable_value(&mut q.min_rating, v, t);
                    }
                });
                ui.end_row();
                ui.label("Etichetta");
                egui::ComboBox::from_id_salt("q-label").selected_text(q.label.clone().unwrap_or_else(|| "Qualsiasi".into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut q.label, None, "Qualsiasi");
                    for l in Label::ALL {
                        ui.selectable_value(&mut q.label, Some(l.xmp_name().to_string()), l.italian());
                    }
                });
                ui.end_row();
                ui.label("Solo con tag");
                ui.checkbox(&mut q.tagged_only, "");
                ui.end_row();
                ui.label("Date (AAAA-MM-GG)");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut q.date_from).hint_text("da").desired_width(100.0));
                    ui.add(egui::TextEdit::singleline(&mut q.date_to).hint_text("a").desired_width(100.0));
                });
                ui.end_row();
                ui.label("Dentro la cartella");
                ui.text_edit_singleline(&mut q.under);
                ui.end_row();
                ui.label("Vicino a (lat, lon)");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut q.near).hint_text("45.46, 9.19").desired_width(140.0));
                    ui.add(egui::DragValue::new(&mut q.radius_km).range(0.0..=20000.0).suffix(" km"));
                });
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new("Cerca").fill(theme::ACCENT())).clicked() {
                    go = true;
                }
                ui.add(egui::TextEdit::singleline(&mut self.search.save_name).hint_text("nome ricerca").desired_width(150.0));
                if ui.add_enabled(!self.search.save_name.trim().is_empty(), egui::Button::new("Salva ricerca")).clicked() {
                    save = true;
                }
            });
            ui.separator();
            ui.label(RichText::new("LIBRERIE INDICIZZATE").small().color(theme::TEXT_DIM()));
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
                if ui.button("Aggiungi libreria…").clicked() {
                    add_lib = rfd::FileDialog::new().pick_folder();
                }
                if ui.add_enabled(self.search.indexing.is_none() && !self.prefs.libraries.is_empty(), egui::Button::new("Reindicizza")).clicked() {
                    reindex = true;
                }
            });
            let state = match self.search.progress {
                Some(n) => format!("Indicizzazione in corso: {n} foto…"),
                None => format!("{index_len} foto nell'indice. Le cartelle aperte vengono indicizzate automaticamente."),
            };
            ui.label(RichText::new(state).color(theme::TEXT_DIM()));
            ui.separator();
            if let Some(d) = cache::default_dir() {
                let (size, n) = cache::usage(&d);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Cache miniature: {n} file, {:.1} MB", size as f64 / 1e6)).color(theme::TEXT_DIM()));
                    if ui.small_button("Svuota").clicked() {
                        clear_cache = true;
                    }
                });
            }
        });
        if go {
            let q = self.search.query.clone();
            self.run_search(q, "Ricerca");
        }
        if save {
            let name = self.search.save_name.trim().to_string();
            self.prefs.saved_searches.retain(|s| s.name != name);
            self.prefs.saved_searches.push(SavedSearch { name: name.clone(), query: self.search.query.clone() });
            self.status = format!("Ricerca \"{name}\" salvata");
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
