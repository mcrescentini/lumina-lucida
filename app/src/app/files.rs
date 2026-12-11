//! Phase 4 UI: menus, file operations, Sort Manager, batch rename, ingest, rotation,
//! external editors, collections.

use std::path::{Path, PathBuf};

use crossbeam_channel::Receiver;
use egui::{RichText, Ui};
use serde::{Deserialize, Serialize};

use super::{Action, App, Mode};
use crate::catalog::{self, Item};
use crate::ingest::{self, Progress};
use crate::jpegmeta;
use crate::theme;
use crate::vars;
use crate::writer::{Change, Job};
use crate::{fileops, meta::Meta};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Editor {
    pub name: String,
    /// Program path (an `.app` bundle on macOS).
    pub program: String,
    /// Arguments with `{file}`, `{files}`, `{dir}`; empty = the files.
    #[serde(default)]
    pub args: String,
}

#[derive(Default)]
pub struct FilesUi {
    pub rename_open: bool,
    rename_tpl: String,
    rename_preview: Vec<(String, String)>,
    pub ingest_open: bool,
    sources: Vec<(PathBuf, bool)>,
    dest: String,
    subfolder: String,
    rename: String,
    backup: String,
    only_new: bool,
    template: Option<usize>,
    ingest_rx: Option<Receiver<Progress>>,
    progress: Option<(usize, usize, String)>,
    result: Option<(String, Option<PathBuf>)>,
    pub editors_open: bool,
    new_editor: Editor,
}

#[derive(Serialize, Deserialize)]
struct CollectionFile {
    name: String,
    files: Vec<PathBuf>,
}

pub fn reveal_in_os(path: &Path) {
    let _ = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-R").arg(path).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()
    };
}

/// Expands `{file}`, `{files}`, `{dir}` in a plugin's argument template.
pub fn plugin_args(template: &str, files: &[PathBuf]) -> Vec<String> {
    if template.trim().is_empty() {
        return files.iter().map(|f| f.display().to_string()).collect();
    }
    let mut out = Vec::new();
    for a in template.split_whitespace() {
        if a == "{files}" {
            out.extend(files.iter().map(|f| f.display().to_string()));
        } else {
            let first = files.first().map(|f| f.display().to_string()).unwrap_or_default();
            let dir = files.first().and_then(|f| f.parent()).map(|d| d.display().to_string()).unwrap_or_default();
            out.push(a.replace("{file}", &first).replace("{dir}", &dir));
        }
    }
    out
}

fn launch(program: &str, args: &str, files: &[PathBuf]) -> std::io::Result<std::process::Child> {
    let args = plugin_args(args, files);
    if cfg!(target_os = "macos") && program.trim_end_matches('/').ends_with(".app") {
        std::process::Command::new("open").arg("-a").arg(program).args(&args).spawn()
    } else {
        std::process::Command::new(program).args(&args).spawn()
    }
}

impl App {
    fn target_items(&self) -> Vec<Item> {
        self.edit_targets().into_iter().map(|i| self.items[i].clone()).collect()
    }

    /// Rescans the current folder keeping view mode and, when possible, the photo under the cursor.
    pub(super) fn reload_folder(&mut self, select: Option<PathBuf>) {
        let mode = self.mode;
        let sel = select.or_else(|| self.current().map(|i| self.items[i].display().to_path_buf()));
        if let Some(dir) = self.folder.clone() {
            self.open_folder(dir, sel);
        }
        self.mode = mode;
    }

    pub(super) fn transfer_targets(&mut self, dest: &Path, copy: bool) {
        let items = self.target_items();
        let mut all = fileops::Done::default();
        let mut errors = Vec::new();
        for it in &items {
            match fileops::transfer(it, dest, copy, None) {
                Ok(d) => all.extend(d),
                Err(e) => errors.push(e),
            }
        }
        let verb = if copy { tx!("copiate", "copied") } else { tx!("spostate", "moved") };
        self.status = match errors.first() {
            Some(e) => tf!("{} errori: {e}", "{} errors: {e}", errors.len()),
            None => tf!("{} foto {verb} in {}", "{} photos {verb} to {}", items.len(), dest.display()),
        };
        if !all.is_empty() {
            self.undo.push(Action::Files(all));
            self.redo.clear();
        }
        if !copy {
            // The next photo takes the place of the moved ones.
            let next = self.view.get(self.cursor + 1).map(|&i| self.items[i].display().to_path_buf());
            self.reload_folder(next);
        }
    }

    pub(super) fn trash_targets(&mut self) {
        let items = self.target_items();
        let next = self.view.iter().skip(self.cursor + 1).map(|&i| &self.items[i]).find(|i| !items.iter().any(|t| t.display() == i.display())).map(|i| i.display().to_path_buf());
        let mut n = 0;
        for it in &items {
            match fileops::trash_item(it) {
                Ok(()) => n += 1,
                Err(e) => self.status = tf!("Cestino: {e}", "Trash: {e}"),
            }
        }
        if n > 0 {
            self.status = tf!("{n} foto spostate nel cestino", "{n} photos moved to trash");
        }
        self.reload_folder(next);
    }

    pub(super) fn rotate_targets(&mut self, clockwise: bool) {
        let mut entry = Vec::new();
        for idx in self.edit_targets() {
            let before = self.metas.get(&idx).copied().unwrap_or_default();
            let base = before.orientation.or_else(|| self.fulls.get(&idx).map(|f| f.orientation)).or_else(|| self.thumbs.get(&idx).map(|t| t.orientation)).unwrap_or(1);
            let o = jpegmeta::rotate_orientation(base, clockwise);
            let after = Meta { orientation: Some(o), ..before };
            self.metas.insert(idx, after);
            self.pending_writes += 1;
            self.note_sidecar(idx);
            self.writer.send(Job {
                epoch: self.epoch,
                targets: self.items[idx].write_targets(),
                change: Change { orientation: Some(o), ..Default::default() },
                iptc: Vec::new(),
                item: None,
                seq: 0,
                date: None,
                gps: None,
            });
            entry.push((idx, before, after));
        }
        if !entry.is_empty() {
            self.undo.push(Action::Meta(entry));
            self.redo.clear();
        }
    }

    pub(super) fn open_with(&mut self, program: Option<(String, String)>) {
        let files: Vec<PathBuf> = self.target_items().iter().map(|i| i.raw.clone().unwrap_or_else(|| i.display().to_path_buf())).collect();
        if files.is_empty() {
            return;
        }
        match program {
            Some((p, args)) => {
                if let Err(e) = launch(&p, &args, &files) {
                    self.status = tf!("Impossibile avviare {p}: {e}", "Cannot start {p}: {e}");
                }
            }
            None => {
                for f in files.iter().take(20) {
                    super::metaui::open_in_os(f);
                }
            }
        }
    }

    // ----- collections ------------------------------------------------------------------------

    fn save_collection(&mut self) {
        let files: Vec<PathBuf> = self.selection.iter().flat_map(|&i| self.items[i].files()).collect();
        if files.is_empty() {
            return;
        }
        let Some(path) = rfd::FileDialog::new().add_filter(tx!("Collezione Lucida", "Lucida collection"), &["lucida-collection"]).set_file_name("Collezione.lucida-collection").save_file() else { return };
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let json = serde_json::to_string_pretty(&CollectionFile { name, files }).unwrap_or_default();
        self.status = match crate::writer::atomic_write(&path, json.as_bytes()).or_else(|_| std::fs::write(&path, &json).map_err(|e| e.to_string())) {
            Ok(()) => tf!("Collezione salvata: {}", "Collection saved: {}", path.display()),
            Err(e) => tf!("Collezione non salvata: {e}", "Collection not saved: {e}"),
        };
    }

    /// Opens a ZIP/CBZ archive: its images are extracted once into the cache and shown as a folder.
    pub(super) fn open_archive(&mut self, path: &Path) {
        match extract_archive(path) {
            Ok((dir, n)) => {
                self.open_folder(dir, None);
                self.collection = Some(tf!("Archivio: {}", "Archive: {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                self.status = tf!("{n} immagini dall'archivio (copie di sola lettura in cache)", "{n} images from the archive (read-only copies in the cache)");
            }
            Err(e) => self.status = tf!("Archivio: {e}", "Archive: {e}"),
        }
    }

    fn open_collection(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter(tx!("Collezione Lucida", "Lucida collection"), &["lucida-collection", "gqv"]).pick_file() else { return };
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        let files: Vec<PathBuf> = if catalog::ext_of(&path) == "gqv" {
            // Geeqie collections: one quoted path per line.
            text.lines().filter(|l| l.starts_with('"')).map(|l| PathBuf::from(l.trim().trim_matches('"'))).collect()
        } else {
            serde_json::from_str::<CollectionFile>(&text).map(|c| c.files).unwrap_or_default()
        };
        let items = catalog::group(files.into_iter().filter(|p| p.exists()));
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.set_items(items, Vec::new(), None, None);
        self.collection = Some(name);
    }

    // ----- menus ------------------------------------------------------------------------------

    pub(super) fn menus(&mut self, ui: &mut Ui) {
        let has = self.current().is_some();
        ui.menu_button("File", |ui| {
            if ui.button(tx!("Apri cartella…   Cmd+O", "Open folder…   Cmd+O")).clicked() {
                self.pick_folder();
            }
            if ui.button(tx!("Ricerca…   Cmd+F", "Search…   Cmd+F")).clicked() {
                self.search.open = true;
            }
            if ui.button(tx!("Duplicati, simili e raffiche…", "Duplicates, similar and bursts…")).clicked() {
                self.dupes.open = true;
            }
            if ui.button(tx!("Importa da scheda…   Cmd+Maiusc+I", "Import from card…   Cmd+Shift+I")).clicked() {
                self.open_ingest();
            }
            ui.separator();
            if ui.add_enabled(has, egui::Button::new(tx!("Esporta…   Cmd+Maiusc+E", "Export…   Cmd+Shift+E"))).clicked() {
                self.output.open = Some(super::outputui::Task::Export);
            }
            if ui.add_enabled(has, egui::Button::new("Contact sheet PDF…")).clicked() {
                self.output.open = Some(super::outputui::Task::Sheet);
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Galleria web…", "Web gallery…"))).clicked() {
                self.output.open = Some(super::outputui::Task::Gallery);
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Stampa…   Cmd+P", "Print…   Cmd+P"))).clicked() {
                let ctx = ui.ctx().clone();
                self.print(&ctx);
            }
            ui.separator();
            if ui.add_enabled(!self.selection.is_empty(), egui::Button::new(tx!("Salva selezione come collezione…", "Save selection as collection…"))).clicked() {
                self.save_collection();
            }
            if ui.button(tx!("Apri collezione…", "Open collection…")).clicked() {
                self.open_collection();
            }
            if ui.button(tx!("Apri archivio ZIP/CBZ…", "Open ZIP/CBZ archive…")).clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter(tx!("Archivi", "Archives"), &["zip", "cbz"]).pick_file()
            {
                self.open_archive(&p);
            }
        });
        ui.menu_button(tx!("Vista", "View"), |ui| {
            ui.checkbox(&mut self.prefs.monitor_color, tx!("Colori del monitor (profilo ICC)", "Monitor colours (ICC profile)")).on_hover_text(tx!("Converte le foto nel profilo dello schermo su cui si trova la finestra", "Converts photos to the profile of the display the window is on"));
            if ui.checkbox(&mut self.prefs.light_theme, tx!("Tema chiaro", "Light theme")).changed() {
                theme::apply_theme(ui.ctx(), self.prefs.light_theme);
            }
            if ui.button(tx!("Informazioni su Lucida", "About Lucida")).clicked() {
                self.about_open = true;
            }
            ui.separator();
            ui.checkbox(&mut self.loupe, tx!("Lente 100%   L", "100% loupe   L"));
            ui.checkbox(&mut self.show_clip, tx!("Luci/ombre bruciate   J", "Clipped highlights/shadows   J"));
            ui.checkbox(&mut self.show_peak, "Focus peaking   P");
            ui.separator();
            ui.label(tx!("Lingua", "Language"));
            let before = self.prefs.language.clone();
            ui.radio_value(&mut self.prefs.language, "auto".to_string(), tx!("Automatica (sistema)", "Automatic (system)"));
            ui.radio_value(&mut self.prefs.language, "it".to_string(), "Italiano");
            ui.radio_value(&mut self.prefs.language, "en".to_string(), "English");
            if before != self.prefs.language {
                crate::i18n::set_english(match self.prefs.language.as_str() {
                    "en" => true,
                    "it" => false,
                    _ => !crate::i18n::system_is_italian(),
                });
            }
            ui.separator();
            ui.label(tx!("Foto 3D (MPO/JPS)", "3D photos (MPO/JPS)"));
            let mut st = crate::decode::STEREO.load(std::sync::atomic::Ordering::Relaxed);
            let before = st;
            ui.radio_value(&mut st, 0, tx!("Solo occhio sinistro", "Left eye only"));
            ui.radio_value(&mut st, 1, tx!("Anaglifo rosso/ciano", "Red/cyan anaglyph"));
            ui.radio_value(&mut st, 2, tx!("Affiancate", "Side by side"));
            if st != before {
                crate::decode::STEREO.store(st, std::sync::atomic::Ordering::Relaxed);
                self.fulls.clear();
                self.full_req.clear();
            }
            ui.separator();
            ui.label("Overlay (O)");
            ui.radio_value(&mut self.prefs.osd_level, 0, tx!("Nessuno", "None"));
            ui.radio_value(&mut self.prefs.osd_level, 1, tx!("Nome e posizione", "Name and position"));
            ui.radio_value(&mut self.prefs.osd_level, 2, tx!("Modello:", "Template:"));
            ui.text_edit_singleline(&mut self.prefs.osd_template).on_hover_text(super::view::OSD_HELP);
            ui.separator();
            let label = if self.slideshow.is_some() { tx!("Ferma slideshow   S", "Stop slideshow   S") } else { tx!("Avvia slideshow   S", "Start slideshow   S") };
            if ui.button(label).clicked() {
                let ctx = ui.ctx().clone();
                self.toggle_slideshow(&ctx);
            }
            ui.add(egui::Slider::new(&mut self.prefs.slide_secs, 1.0..=20.0).text(tx!("secondi", "seconds")));
            ui.checkbox(&mut self.prefs.slide_random, tx!("Ordine casuale", "Random order"));
            if ui.button(tx!("Foto casuale   R", "Random photo   R")).clicked() {
                let ctx = ui.ctx().clone();
                self.random_photo(&ctx);
            }
        });
        ui.menu_button(tx!("Strumenti", "Tools"), |ui| {
            if ui.button(tx!("Comandi…   Cmd+K", "Commands…   Cmd+K")).clicked() {
                self.auto.palette = true;
            }
            if ui.button(tx!("Script…", "Scripts…")).clicked() {
                self.auto.scripts_open = true;
            }
            if ui.button(tx!("Scorciatoie da tastiera…", "Keyboard shortcuts…")).clicked() {
                self.workspace.shortcuts_open = true;
            }
            let hot = self.auto.hot.is_some();
            if ui.selectable_label(hot, tx!("Cartella attiva (tethering)", "Hot folder (tethering)")).on_hover_text(tx!("I nuovi scatti salvati nella cartella compaiono subito", "New shots saved in the folder show up at once")).clicked() {
                self.toggle_hot_folder();
            }
            if let Some(h) = self.auto.hot.as_mut() {
                ui.checkbox(&mut h.follow, tx!("Mostra subito l'ultimo scatto", "Show the latest shot at once"));
            }
        });
        ui.menu_button(tx!("Foto", "Photo"), |ui| {
            if ui.add_enabled(has, egui::Button::new(tx!("Rinomina…   F2", "Rename…   F2"))).clicked() {
                self.files.rename_open = true;
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Copia in…", "Copy to…"))).clicked()
                && let Some(d) = rfd::FileDialog::new().pick_folder()
            {
                self.transfer_targets(&d, true);
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Sposta in…", "Move to…"))).clicked()
                && let Some(d) = rfd::FileDialog::new().pick_folder()
            {
                self.transfer_targets(&d, false);
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Sposta nel cestino   Cmd+Backspace", "Move to trash   Cmd+Backspace"))).clicked() {
                self.trash_targets();
            }
            ui.separator();
            if ui.add_enabled(has, egui::Button::new(tx!("Ruota a sinistra   Cmd+[", "Rotate left   Cmd+["))).clicked() {
                self.rotate_targets(false);
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Ruota a destra   Cmd+]", "Rotate right   Cmd+]"))).clicked() {
                self.rotate_targets(true);
            }
            ui.separator();
            if ui.add_enabled(has, egui::Button::new(tx!("Apri con l'app predefinita", "Open with the default app"))).clicked() {
                self.open_with(None);
            }
            for e in self.prefs.editors.clone() {
                if ui.add_enabled(has, egui::Button::new(tf!("Apri con {}", "Open with {}", e.name))).clicked() {
                    self.open_with(Some((e.program.clone(), e.args.clone())));
                }
            }
            if ui.button(tx!("Editor esterni…", "External editors…")).clicked() {
                self.files.editors_open = true;
            }
            if ui.add_enabled(has, egui::Button::new(tx!("Mostra nella cartella", "Show in folder"))).clicked()
                && let Some(i) = self.current()
            {
                reveal_in_os(self.items[i].display());
            }
        });
    }

    // ----- Sort Manager -----------------------------------------------------------------------

    pub(super) fn sort_manager(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        ui.label(RichText::new(tx!("SMISTAMENTO", "SORT MANAGER")).small().color(theme::TEXT_DIM()));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.prefs.sort_copy, true, tx!("Copia", "Copy"));
            ui.selectable_value(&mut self.prefs.sort_copy, false, tx!("Sposta", "Move"));
        });
        let mut remove = None;
        let mut go = None;
        for (i, d) in self.prefs.sort_dests.iter().enumerate() {
            let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string());
            ui.horizontal(|ui| {
                if ui.button(format!("{}  {name}", i + 1)).on_hover_text(format!("Alt+{}: {}", i + 1, d.display())).clicked() {
                    go = Some(d.clone());
                }
                if ui.small_button("×").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.prefs.sort_dests.remove(i);
        }
        if self.prefs.sort_dests.len() < 9 && ui.button(tx!("+ Destinazione…", "+ Destination…")).clicked()
            && let Some(d) = rfd::FileDialog::new().pick_folder()
        {
            self.prefs.sort_dests.push(d);
        }
        if let Some(d) = go {
            self.transfer_targets(&d, self.prefs.sort_copy);
        }
    }

    pub(super) fn sort_manager_key(&mut self, n: usize) {
        if let Some(d) = self.prefs.sort_dests.get(n).cloned() {
            self.transfer_targets(&d, self.prefs.sort_copy);
        }
    }

    // ----- windows ----------------------------------------------------------------------------

    pub(super) fn file_windows(&mut self, ctx: &egui::Context) {
        self.rename_window(ctx);
        self.ingest_window(ctx);
        self.editors_window(ctx);
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        if !self.files.rename_open {
            return;
        }
        if self.files.rename_tpl.is_empty() {
            self.files.rename_tpl = "{date:%Y%m%d}_{seq:4}".into();
        }
        let mut open = true;
        let mut apply = false;
        let items = self.target_items();
        egui::Window::new(tx!("Rinomina", "Rename")).open(&mut open).default_width(520.0).show(ctx, |ui| {
            ui.label(tf!("{} foto (RAW, JPEG e XMP di ogni foto vengono rinominati insieme)", "{} photos (RAW, JPEG and XMP of each photo are renamed together)", items.len()));
            let changed = ui.add(egui::TextEdit::singleline(&mut self.files.rename_tpl).desired_width(f32::INFINITY)).changed();
            ui.label(RichText::new(vars::help()).small().color(theme::TEXT_DIM()));
            if changed || self.files.rename_preview.is_empty() {
                self.files.rename_preview = items
                    .iter()
                    .take(12)
                    .enumerate()
                    .map(|(n, it)| (it.name.clone(), format!("{}.{}", ingest::sanitize(&vars::expand(&self.files.rename_tpl, &vars::Context::for_item(it, n + 1))), catalog::ext_of(it.display()))))
                    .collect();
            }
            ui.separator();
            egui::Grid::new("rename-preview").num_columns(2).show(ui, |ui| {
                for (a, b) in &self.files.rename_preview {
                    ui.label(RichText::new(a).color(theme::TEXT_DIM()));
                    ui.label(b);
                    ui.end_row();
                }
            });
            if items.len() > 12 {
                ui.label(RichText::new(tf!("… e altre {}", "… and {} more", items.len() - 12)).color(theme::TEXT_DIM()));
            }
            ui.separator();
            if ui.add(egui::Button::new(tx!("Rinomina", "Rename")).fill(theme::ACCENT())).clicked() {
                apply = true;
            }
        });
        if apply {
            let mut all = fileops::Done::default();
            let mut first = None;
            let mut errors = Vec::new();
            for (n, it) in items.iter().enumerate() {
                let stem = ingest::sanitize(&vars::expand(&self.files.rename_tpl, &vars::Context::for_item(it, n + 1)));
                if stem.is_empty() {
                    continue;
                }
                match fileops::transfer(it, &it.dir, false, Some(&stem)) {
                    Ok(d) => {
                        if first.is_none() {
                            first = d.moved.iter().map(|(_, to)| to.clone()).find(|p| catalog::ext_of(p) != "xmp");
                        }
                        all.extend(d);
                    }
                    Err(e) => errors.push(e),
                }
            }
            self.status = match errors.first() {
                Some(e) => tf!("{} errori: {e}", "{} errors: {e}", errors.len()),
                None => tf!("{} foto rinominate", "{} photos renamed", items.len()),
            };
            if !all.is_empty() {
                self.undo.push(Action::Files(all));
                self.redo.clear();
            }
            self.files.rename_open = false;
            self.files.rename_preview.clear();
            self.reload_folder(first);
        }
        if !open {
            self.files.rename_open = false;
            self.files.rename_preview.clear();
        }
    }

    pub(super) fn open_ingest(&mut self) {
        let f = &mut self.files;
        f.ingest_open = true;
        f.result = None;
        f.sources = ingest::find_cards().into_iter().map(|p| (p, true)).collect();
        if f.dest.is_empty() {
            f.dest = self.prefs.ingest_dest.clone();
            f.subfolder = if self.prefs.ingest_subfolder.is_empty() { "{date:%Y}/{date:%Y-%m-%d}".into() } else { self.prefs.ingest_subfolder.clone() };
            f.rename = self.prefs.ingest_rename.clone();
            f.backup = self.prefs.ingest_backup.clone();
            f.only_new = true;
        }
    }

    fn ingest_window(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.files.ingest_rx {
            while let Ok(p) = rx.try_recv() {
                match p {
                    Progress::Started { total } => self.files.progress = Some((0, total, String::new())),
                    Progress::File { done, total, name } => self.files.progress = Some((done, total, name)),
                    Progress::Finished { copied, skipped, errors, dest } => {
                        let mut s = tf!("Importate {copied} foto, {skipped} già importate o saltate.", "Imported {copied} photos, {skipped} already imported or skipped.");
                        if let Some(e) = errors.first() {
                            s += &tf!(" {} errori, il primo: {e}", " {} errors, the first: {e}", errors.len());
                        }
                        self.files.result = Some((s, dest));
                        self.files.progress = None;
                        self.files.ingest_rx = None;
                        break;
                    }
                }
            }
        }
        if !self.files.ingest_open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut open_dest = None;
        let templates: Vec<String> = self.metaui.templates.iter().map(|t| t.name.clone()).collect();
        egui::Window::new(tx!("Importa da scheda", "Import from card")).open(&mut open).default_width(560.0).show(ctx, |ui| {
            let busy = self.files.ingest_rx.is_some();
            let f = &mut self.files;
            ui.label(RichText::new(tx!("SORGENTI", "SOURCES")).small().color(theme::TEXT_DIM()));
            if f.sources.is_empty() {
                ui.label(RichText::new(tx!("Nessuna scheda con cartella DCIM trovata", "No card with a DCIM folder found")).color(theme::TEXT_DIM()));
            }
            for (p, on) in &mut f.sources {
                ui.checkbox(on, p.display().to_string());
            }
            ui.horizontal(|ui| {
                if ui.button(tx!("Aggiungi sorgente…", "Add source…")).clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    f.sources.push((d, true));
                }
                if ui.button(tx!("Cerca schede", "Find cards")).clicked() {
                    f.sources = ingest::find_cards().into_iter().map(|p| (p, true)).collect();
                }
            });
            ui.add_space(6.0);
            egui::Grid::new("ingest").num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label(tx!("Destinazione", "Destination"));
                ui.add(egui::TextEdit::singleline(&mut f.dest).desired_width(320.0));
                if ui.button("…").clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    f.dest = d.display().to_string();
                }
                ui.end_row();
                ui.label(tx!("Sottocartelle", "Subfolders"));
                ui.add(egui::TextEdit::singleline(&mut f.subfolder).desired_width(320.0));
                ui.label("");
                ui.end_row();
                ui.label(tx!("Rinomina", "Rename"));
                ui.add(egui::TextEdit::singleline(&mut f.rename).hint_text(tx!("vuoto = nome originale", "empty = original name")).desired_width(320.0));
                ui.label("");
                ui.end_row();
                ui.label("Backup");
                ui.add(egui::TextEdit::singleline(&mut f.backup).hint_text(tx!("seconda destinazione (facoltativa)", "second destination (optional)")).desired_width(320.0));
                if ui.button("…").clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    f.backup = d.display().to_string();
                }
                ui.end_row();
                ui.label(tx!("Modello IPTC", "IPTC template"));
                egui::ComboBox::from_id_salt("ingest-tpl").selected_text(f.template.and_then(|i| templates.get(i).cloned()).unwrap_or_else(|| tx!("Nessuno", "None").into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.template, None, tx!("Nessuno", "None"));
                    for (i, t) in templates.iter().enumerate() {
                        ui.selectable_value(&mut f.template, Some(i), t);
                    }
                });
                ui.label("");
                ui.end_row();
            });
            ui.checkbox(&mut f.only_new, tx!("Solo foto non ancora importate", "Only photos not imported yet"));
            ui.label(RichText::new(vars::help()).small().color(theme::TEXT_DIM()));
            ui.separator();
            if let Some((done, total, name)) = &f.progress {
                ui.add(egui::ProgressBar::new(if *total == 0 { 0.0 } else { *done as f32 / *total as f32 }).text(format!("{done}/{total}  {name}")));
            }
            if let Some((msg, dest)) = &f.result {
                ui.label(msg);
                if let Some(d) = dest
                    && ui.button(tx!("Apri la destinazione", "Open the destination")).clicked()
                {
                    open_dest = Some(d.clone());
                }
            }
            let ready = !busy && !f.dest.trim().is_empty() && f.sources.iter().any(|(_, on)| *on);
            if ui.add_enabled(ready, egui::Button::new(tx!("Importa", "Import")).fill(theme::ACCENT())).clicked() {
                start = true;
            }
        });
        if start {
            let f = &self.files;
            let opts = ingest::Options {
                sources: f.sources.iter().filter(|(_, on)| *on).map(|(p, _)| p.clone()).collect(),
                dest_root: PathBuf::from(f.dest.trim()),
                subfolder: f.subfolder.clone(),
                rename: f.rename.clone(),
                backup: Some(f.backup.trim()).filter(|b| !b.is_empty()).map(PathBuf::from),
                only_new: f.only_new,
                template: f.template.and_then(|i| self.metaui.templates.get(i)).map(|t| t.edits.clone()).unwrap_or_default(),
                log_path: crate::paths::config_dir().map(|d| d.join("ingest-log.txt")),
            };
            self.prefs.ingest_dest = f.dest.clone();
            self.prefs.ingest_subfolder = f.subfolder.clone();
            self.prefs.ingest_rename = f.rename.clone();
            self.prefs.ingest_backup = f.backup.clone();
            let (tx, rx) = crossbeam_channel::unbounded();
            self.files.ingest_rx = Some(rx);
            self.files.result = None;
            let ctx = ctx.clone();
            std::thread::spawn(move || ingest::run(&opts, &tx, &ctx));
        }
        if let Some(d) = open_dest {
            self.open_folder(d, None);
            self.mode = Mode::Grid;
        }
        if !open {
            self.files.ingest_open = false;
        }
    }

    fn editors_window(&mut self, ctx: &egui::Context) {
        if !self.files.editors_open {
            return;
        }
        let mut open = true;
        egui::Window::new(tx!("Editor esterni", "External editors")).open(&mut open).default_width(480.0).show(ctx, |ui| {
            let mut remove = None;
            for (i, e) in self.prefs.editors.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&e.name).strong());
                    ui.label(RichText::new(&e.program).color(theme::TEXT_DIM()));
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.prefs.editors.remove(i);
            }
            ui.separator();
            let ne = &mut self.files.new_editor;
            ui.horizontal(|ui| {
                ui.label(tx!("Nome", "Name"));
                ui.text_edit_singleline(&mut ne.name);
            });
            ui.horizontal(|ui| {
                ui.label(tx!("Argomenti", "Arguments"));
                ui.add(egui::TextEdit::singleline(&mut ne.args).hint_text(tx!("vuoto = i file; oppure es. --open {files}", "empty = the files; or e.g. --open {files}")));
            });
            ui.horizontal(|ui| {
                ui.label(tx!("Programma", "Program"));
                ui.text_edit_singleline(&mut ne.program);
                if ui.button("…").clicked()
                    && let Some(p) = rfd::FileDialog::new().pick_file()
                {
                    ne.program = p.display().to_string();
                    if ne.name.is_empty() {
                        ne.name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    }
                }
            });
            if ui.add_enabled(!ne.name.is_empty() && !ne.program.is_empty(), egui::Button::new(tx!("Aggiungi", "Add"))).clicked() {
                self.prefs.editors.push(std::mem::take(ne));
            }
            ui.label(RichText::new(tx!("Le foto RAW vengono aperte come RAW; le altre come file immagine.", "RAW photos are opened as RAW; the others as image files.")).small().color(theme::TEXT_DIM()));
        });
        if !open {
            self.files.editors_open = false;
        }
    }
}

/// Extracts the images of a ZIP archive into the cache (once per archive version).
pub fn extract_archive(path: &Path) -> Result<(PathBuf, usize), String> {
    let key = crate::cache::key(path).ok_or("archivio non leggibile")?;
    let dir = crate::paths::cache_dir().ok_or("cache non disponibile")?.join("archives").join(key);
    let done = dir.join(".complete");
    if done.exists() {
        let n = std::fs::read_dir(&dir).map(|r| r.count().saturating_sub(1)).unwrap_or(0);
        return Ok((dir, n));
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut n = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        // Flatten folders; keep only images we can show; never trust names from the archive.
        let Some(name) = entry.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else { continue };
        if name.starts_with('.') || !catalog::is_image_or_sidecar(Path::new(&name)) {
            continue;
        }
        let out = dir.join(format!("{:04}_{name}", i));
        let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut w).map_err(|e| e.to_string())?;
        n += 1;
    }
    std::fs::write(&done, b"").map_err(|e| e.to_string())?;
    Ok((dir, n))
}
