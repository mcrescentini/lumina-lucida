//! Phase 3 UI: IPTC editor, keywords, templates, copy/paste of metadata, code replacement.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{RichText, ScrollArea, Ui};

use super::App;
use crate::codes::Codes;
use crate::iptc::{self, Edit, Mode, Template};
use crate::theme;
use crate::vars;
use crate::writer::{Change, Job};
use crate::xmp::Value;


/// (epoch, selection key, common values, fields whose values differ across the selection)
pub type Loaded = (u64, u64, BTreeMap<&'static str, Value>, HashSet<&'static str>);

/// State of the metadata editor for the photo under the cursor.
pub struct MetaUi {
    /// Which photos the editor shows (the cursor and the edit targets).
    key: Option<u64>,
    loaded: Option<BTreeMap<&'static str, Value>>,
    mixed: HashSet<&'static str>,
    text: HashMap<&'static str, String>,
    dirty: HashSet<&'static str>,
    kw_input: String,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    pub templates: Vec<Template>,
    pub show_templates: bool,
    /// An `.xmp` file read and waiting to be applied or saved as a template.
    pub xmp_import: Option<XmpPreview>,
    tpl_selected: usize,
    pub codes: Codes,
    pub clip: Option<Vec<Edit>>,
    config_dir: Option<PathBuf>,
    /// Keyword library (Lightroom export format, `keywords.txt` in the settings folder).
    library: Vec<crate::keywords::Node>,
    lib_filter: String,
}

impl MetaUi {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        let config_dir = crate::paths::config_dir();
        let templates = config_dir.as_ref().map(|d| iptc::load_templates(&d.join("templates.json"))).unwrap_or_default();
        let codes = config_dir.as_ref().map(|d| Codes::load(&d.join("codes.txt"))).unwrap_or_default();
        let library = config_dir.as_ref().and_then(|d| std::fs::read_to_string(d.join("keywords.txt")).ok()).map(|t| crate::keywords::parse(&t)).unwrap_or_default();
        Self {
            key: None,
            loaded: None,
            mixed: HashSet::new(),
            text: HashMap::new(),
            dirty: HashSet::new(),
            kw_input: String::new(),
            tx,
            rx,
            templates,
            show_templates: false,
            xmp_import: None,
            tpl_selected: 0,
            codes,
            clip: None,
            config_dir,
            library,
            lib_filter: String::new(),
        }
    }

    fn save_library(&self) {
        if let Some(d) = &self.config_dir {
            let _ = std::fs::create_dir_all(d);
            let _ = crate::writer::atomic_write(&d.join("keywords.txt"), crate::keywords::serialize(&self.library).as_bytes());
        }
    }

    fn templates_path(&self) -> Option<PathBuf> {
        self.config_dir.as_ref().map(|d| d.join("templates.json"))
    }

    fn save_templates(&self) -> Result<(), String> {
        match self.templates_path() {
            Some(p) => iptc::save_templates(&p, &self.templates),
            None => Err(tx!("cartella di configurazione non disponibile", "configuration folder not available").into()),
        }
    }

    pub fn has_unsaved(&self) -> bool {
        !self.dirty.is_empty()
    }

    pub fn invalidate(&mut self) {
        self.key = None;
        self.loaded = None;
        self.dirty.clear();
    }
}

/// The preview of an imported `.xmp` file.
pub struct XmpPreview {
    pub name: String,
    pub rows: Vec<XmpRow>,
    /// Metadata in the file that Lucida does not edit.
    pub skipped: Vec<String>,
}

pub struct XmpRow {
    pub edit: Edit,
    /// Why the row starts unticked, shown in place of the result.
    pub note: Option<&'static str>,
    /// Written when applied. Off by default when the text has codes Lucida doesn't know, so that
    /// another program's variables are never written into the photos as they are.
    pub on: bool,
    pub unknown: Vec<String>,
}

impl XmpPreview {
    pub fn new(import: iptc::XmpImport) -> Self {
        let rows = import
            .template
            .edits
            .into_iter()
            .map(|edit| {
                let unknown = vars::unknown(&edit.text);
                // A fixed date would replace every photo's own date: only when asked.
                let note = (edit.field == "date_created").then_some(tx!("(non scritta: ogni foto tiene la sua data; spunta per usare questa)", "(not written: each photo keeps its own date; tick to use this one)"));
                XmpRow { on: unknown.is_empty() && note.is_none(), unknown, note, edit }
            })
            .collect();
        Self { name: import.template.name, rows, skipped: import.skipped }
    }

    pub fn edits(&self) -> Vec<Edit> {
        self.rows.iter().filter(|r| r.on).map(|r| r.edit.clone()).collect()
    }
}

pub fn open_in_os(path: &std::path::Path) {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(cmd).arg(path).spawn();
}

impl App {
    /// Loads the IPTC fields of the photo under the cursor in the background.
    pub(super) fn sync_meta_editor(&mut self) {
        while let Ok((epoch, key, map, mixed)) = self.metaui.rx.try_recv() {
            if epoch == self.epoch && Some(key) == self.metaui.key {
                self.metaui.text = map.iter().map(|(k, v)| (*k, iptc::to_text(v))).collect();
                self.metaui.loaded = Some(map);
                self.metaui.mixed = mixed;
                self.metaui.dirty.clear();
            }
        }
        let targets = self.edit_targets();
        let key = (!targets.is_empty()).then(|| {
            let mut h = xxhash_rust::xxh3::Xxh3::new();
            for t in &targets {
                h.update(&t.to_le_bytes());
            }
            h.digest()
        });
        if key != self.metaui.key {
            if !self.metaui.dirty.is_empty() {
                self.status = tx!("Modifiche ai metadati non applicate scartate", "Unapplied metadata changes discarded").into();
            }
            self.metaui.key = key;
            self.metaui.loaded = None;
            self.metaui.text.clear();
            self.metaui.mixed.clear();
            self.metaui.dirty.clear();
            if let Some(key) = key {
                let items: Vec<_> = targets.iter().map(|&i| self.items[i].clone()).collect();
                let tx = self.metaui.tx.clone();
                let epoch = self.epoch;
                let ctx = self.ctx.clone();
                std::thread::spawn(move || {
                    let (common, mixed) = common_values(&items);
                    let _ = tx.send((epoch, key, common, mixed));
                    ctx.request_repaint();
                });
            }
        }
    }

    /// Sends IPTC edits for every edit target, with `{seq}` numbering in selection order.
    pub(super) fn apply_iptc(&mut self, edits: Vec<Edit>) {
        if edits.is_empty() {
            return;
        }
        let edits: Vec<Edit> = edits.into_iter().map(|e| Edit { text: self.metaui.codes.expand(&e.text), ..e }).collect();
        let targets = self.edit_targets();
        for (n, idx) in targets.iter().copied().enumerate() {
            self.pending_writes += 1;
            self.note_sidecar(idx);
            let item = self.items[idx].clone();
            self.writer.send(Job { epoch: self.epoch, targets: item.write_targets(), change: Change::default(), iptc: edits.clone(), item: Some(item), seq: n + 1, date: None, gps: None });
        }
        // The editor reloads from disk once the writer has finished (see `poll`).
        self.metaui.dirty.clear();
        self.status = tf!("Metadati applicati a {} foto", "Metadata applied to {} photos", targets.len());
    }

    fn editor_edits(&self) -> Vec<Edit> {
        self.metaui
            .dirty
            .iter()
            .map(|id| {
                let text = self.metaui.text.get(id).cloned().unwrap_or_default();
                let mode = if text.trim().is_empty() { Mode::Clear } else { Mode::Replace };
                Edit { field: id.to_string(), mode, text }
            })
            .collect()
    }

    pub(super) fn copy_metadata(&mut self) {
        let Some(map) = &self.metaui.loaded else {
            self.status = tx!("Metadati non ancora letti", "Metadata not read yet").into();
            return;
        };
        let edits: Vec<Edit> = map
            .iter()
            .filter(|(k, _)| **k != iptc::HIER_KEYWORDS.id)
            .map(|(k, v)| {
                let text = if *k == iptc::KEYWORDS.id {
                    // Keep the hierarchy when copying keywords.
                    match map.get(iptc::HIER_KEYWORDS.id) {
                        Some(h) => merge_hier(v, h),
                        None => iptc::to_text(v),
                    }
                } else {
                    iptc::to_text(v)
                };
                Edit { field: k.to_string(), mode: Mode::Replace, text }
            })
            .collect();
        self.status = tf!("{} campi copiati", "{} fields copied", edits.len());
        self.metaui.clip = Some(edits);
    }

    pub(super) fn clip_meta_ready(&self) -> bool {
        self.metaui.clip.is_some()
    }

    pub(super) fn paste_metadata(&mut self) {
        if let Some(edits) = self.metaui.clip.clone() {
            self.apply_iptc(edits);
        }
    }

    // ----- panels -----------------------------------------------------------------------------

    pub(super) fn metadata_tab(&mut self, ui: &mut Ui) {
        let n = self.edit_targets().len();
        if self.current().is_none() {
            return;
        }
        if self.metaui.loaded.is_none() {
            ui.spinner();
            return;
        }
        let mut apply = false;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut group = "";
            for f in iptc::FIELDS {
                if f.group != group {
                    group = f.group;
                    ui.add_space(6.0);
                    ui.label(RichText::new(iptc::group(f).to_uppercase()).small().color(theme::TEXT_DIM()));
                }
                let dirty = self.metaui.dirty.contains(f.id);
                ui.label(RichText::new(iptc::label(f)).color(if dirty { theme::ACCENT() } else { theme::TEXT_DIM() }));
                let mixed = self.metaui.mixed.contains(f.id) && !dirty;
                let text = self.metaui.text.entry(f.id).or_default();
                let edit = if f.multiline { egui::TextEdit::multiline(text).desired_rows(3) } else { egui::TextEdit::singleline(text) };
                // Different values across the selection: left alone unless typed into.
                let edit = if mixed { edit.hint_text(RichText::new(tx!("(valori diversi)", "(different values)")).italics()) } else { edit };
                let resp = ui.add(edit.desired_width(f32::INFINITY));
                if resp.changed() {
                    self.metaui.dirty.insert(f.id);
                }
                resp.context_menu(|ui| {
                    let value = self.metaui.text.get(f.id).cloned().unwrap_or_default();
                    if ui.add_enabled(!value.is_empty(), egui::Button::new(tx!("Copia valore", "Copy value"))).clicked() {
                        ui.ctx().copy_text(value.clone());
                        ui.close();
                    }
                    if ui.button(tx!("Applica a tutte le foto selezionate", "Apply to all selected photos")).clicked() {
                        self.metaui.dirty.insert(f.id);
                        apply = true;
                        ui.close();
                    }
                    if ui.button(tx!("Svuota campo", "Clear field")).clicked() {
                        self.metaui.text.insert(f.id, String::new());
                        self.metaui.dirty.insert(f.id);
                        ui.close();
                    }
                });
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command) {
                    apply = true;
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let label = if n > 1 { tf!("Applica a {n} foto", "Apply to {n} photos") } else { tx!("Applica", "Apply").to_string() };
                if ui.add_enabled(!self.metaui.dirty.is_empty(), egui::Button::new(label).fill(theme::ACCENT())).on_hover_text(tx!("Cmd/Ctrl+Invio", "Cmd/Ctrl+Enter")).clicked() {
                    apply = true;
                }
                if ui.add_enabled(!self.metaui.dirty.is_empty(), egui::Button::new(tx!("Annulla modifiche", "Discard changes"))).clicked() {
                    self.metaui.invalidate();
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new(vars::help()).small().color(theme::TEXT_DIM()));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tx!("Modelli…", "Templates…")).clicked() {
                    self.metaui.show_templates = true;
                }
                if ui.button(tx!("Copia metadati", "Copy metadata")).on_hover_text(tx!("Cmd/Ctrl+Maiusc+C", "Cmd/Ctrl+Shift+C")).clicked() {
                    self.copy_metadata();
                }
                if ui.add_enabled(self.metaui.clip.is_some(), egui::Button::new(tx!("Incolla", "Paste"))).on_hover_text(tx!("Cmd/Ctrl+Maiusc+V", "Cmd/Ctrl+Shift+V")).clicked() {
                    self.paste_metadata();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("CODE REPLACEMENT").small().color(theme::TEXT_DIM()));
            let path = self.metaui.codes.path.clone();
            ui.label(tf!("{} codici · scrivi \\codice\\ nei campi", "{} codes · type \\code\\ in the fields", self.metaui.codes.len()));
            ui.horizontal(|ui| {
                if ui.button(tx!("Ricarica", "Reload")).clicked()
                    && let Some(p) = &path
                {
                    self.metaui.codes = Codes::load(p);
                }
                if ui.button(tx!("Apri file", "Open file")).clicked()
                    && let Some(p) = &path
                {
                    if !p.exists() {
                        if let Some(d) = p.parent() {
                            let _ = std::fs::create_dir_all(d);
                        }
                        let _ = std::fs::write(p, "# codice<TAB>testo<TAB>variante 2…\nar\tAnna Rossi\tA. Rossi\n");
                    }
                    open_in_os(p);
                }
            });
        });
        if apply {
            let edits = self.editor_edits();
            self.apply_iptc(edits);
        }
    }

    pub(super) fn keywords_tab(&mut self, ui: &mut Ui) {
        if self.current().is_none() {
            return;
        }
        let Some(map) = self.metaui.loaded.clone() else {
            ui.spinner();
            return;
        };
        let flat = match map.get(iptc::KEYWORDS.id) {
            Some(Value::Bag(l)) | Some(Value::Seq(l)) => l.clone(),
            _ => Vec::new(),
        };
        let hier = match map.get(iptc::HIER_KEYWORDS.id) {
            Some(Value::Bag(l)) | Some(Value::Seq(l)) => l.clone(),
            _ => Vec::new(),
        };
        let n = self.edit_targets().len();
        let mut edits: Vec<Edit> = Vec::new();
        ui.add_space(6.0);
        ui.label(RichText::new(tx!("KEYWORD DELLA FOTO", "PHOTO KEYWORDS")).small().color(theme::TEXT_DIM()));
        ui.horizontal_wrapped(|ui| {
            if flat.is_empty() {
                ui.label(RichText::new(tx!("Nessuna keyword", "No keywords")).color(theme::TEXT_DIM()));
            }
            for k in &flat {
                let full = hier.iter().find(|h| h.rsplit('|').next() == Some(k.as_str()));
                let b = ui.add(egui::Button::new(format!("{k}  ×")).fill(theme::CELL_SELECTED()));
                let b = match full {
                    Some(h) => b.on_hover_text(h.replace('|', " › ")),
                    None => b,
                };
                if b.clicked() {
                    edits.push(Edit { field: "keywords".into(), mode: Mode::Remove, text: k.clone() });
                }
                b.context_menu(|ui| {
                    if ui.button(tx!("Rimuovi dalle foto selezionate", "Remove from selected photos")).clicked() {
                        edits.push(Edit { field: "keywords".into(), mode: Mode::Remove, text: k.clone() });
                        ui.close();
                    }
                    if ui.button(tx!("Aggiungi a tutte le foto selezionate", "Add to all selected photos")).clicked() {
                        edits.push(Edit { field: "keywords".into(), mode: Mode::Append, text: full.cloned().unwrap_or_else(|| k.clone()) });
                        ui.close();
                    }
                    if ui.button(tx!("Copia keyword", "Copy keyword")).clicked() {
                        ui.ctx().copy_text(k.clone());
                        ui.close();
                    }
                });
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(if n > 1 { tf!("AGGIUNGI A {n} FOTO", "ADD TO {n} PHOTOS") } else { tx!("AGGIUNGI", "ADD").into() }).small().color(theme::TEXT_DIM()));
        let resp = ui.add(egui::TextEdit::singleline(&mut self.metaui.kw_input).hint_text("mare, estate, Luoghi|Italia|Roma").desired_width(f32::INFINITY));
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.metaui.kw_input.trim().is_empty() {
            let text = self.metaui.codes.expand(&std::mem::take(&mut self.metaui.kw_input));
            for k in text.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                self.prefs.recent_keywords.retain(|r| r != k);
                self.prefs.recent_keywords.insert(0, k.to_string());
                crate::keywords::insert(&mut self.metaui.library, k);
            }
            self.metaui.save_library();
            self.prefs.recent_keywords.truncate(60);
            edits.push(Edit { field: "keywords".into(), mode: Mode::Append, text });
        }
        ui.label(RichText::new(tx!("Invio per aggiungere · A|B|C crea una keyword gerarchica", "Enter to add · A|B|C makes a hierarchical keyword")).small().color(theme::TEXT_DIM()));
        if !self.prefs.recent_keywords.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(tx!("RECENTI", "RECENT")).small().color(theme::TEXT_DIM()));
            ui.horizontal_wrapped(|ui| {
                for k in self.prefs.recent_keywords.clone() {
                    let leaf = k.rsplit('|').next().unwrap_or(&k).to_string();
                    let on = flat.contains(&leaf);
                    if ui.selectable_label(on, &leaf).on_hover_text(k.replace('|', " › ")).clicked() {
                        let mode = if on { Mode::Remove } else { Mode::Append };
                        edits.push(Edit { field: "keywords".into(), mode, text: if on { leaf } else { k } });
                    }
                }
            });
        }
        ui.add_space(10.0);
        ui.label(RichText::new(tx!("LIBRERIA", "LIBRARY")).small().color(theme::TEXT_DIM()));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.metaui.lib_filter).hint_text(tx!("Cerca…", "Search…")).desired_width(130.0));
            if ui.small_button(tx!("Importa…", "Import…")).on_hover_text(tx!("File di keyword esportato da Lightroom o Photo Mechanic", "Keyword file exported from Lightroom or Photo Mechanic")).clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter("Keyword", &["txt"]).pick_file()
                && let Ok(t) = std::fs::read_to_string(&p)
            {
                for (path, cat) in crate::keywords::paths(&crate::keywords::parse(&t)) {
                    if !cat {
                        crate::keywords::insert(&mut self.metaui.library, &path);
                    }
                }
                self.metaui.save_library();
            }
            if ui.small_button(tx!("Esporta…", "Export…")).clicked()
                && let Some(p) = rfd::FileDialog::new().set_file_name("keyword.txt").save_file()
            {
                let _ = std::fs::write(p, crate::keywords::serialize(&self.metaui.library));
            }
        });
        if self.metaui.library.is_empty() {
            ui.label(RichText::new(tx!("Vuota: le keyword aggiunte vengono salvate qui, oppure importa l'esportazione di Lightroom.", "Empty: added keywords are saved here, or import Lightroom's export.")).small().color(theme::TEXT_DIM()));
        }
        let filter = self.metaui.lib_filter.trim().to_lowercase();
        let library = self.metaui.library.clone();
        egui::ScrollArea::vertical().max_height(320.0).id_salt("kw-lib").show(ui, |ui| {
            fn node_ui(ui: &mut Ui, n: &crate::keywords::Node, prefix: &str, flat: &[String], hier: &[String], filter: &str, edits: &mut Vec<Edit>) {
                let path = if prefix.is_empty() { n.name.clone() } else { format!("{prefix}|{}", n.name) };
                let matches = |p: &str| filter.is_empty() || p.to_lowercase().contains(filter);
                let any_match = crate::keywords::paths(std::slice::from_ref(n)).iter().any(|(p, _)| matches(&format!("{prefix}|{p}")));
                if !any_match {
                    return;
                }
                let on = hier.iter().any(|h| h.eq_ignore_ascii_case(&path)) || (!n.category && flat.iter().any(|f| f.eq_ignore_ascii_case(&n.name)));
                let row = |ui: &mut Ui, edits: &mut Vec<Edit>| {
                    if n.category {
                        ui.label(RichText::new(&n.name).italics());
                    } else {
                        let mut v = on;
                        let r = ui.checkbox(&mut v, &n.name).on_hover_text(path.replace('|', " › "));
                        if r.changed() {
                            edits.push(Edit { field: "keywords".into(), mode: if v { Mode::Append } else { Mode::Remove }, text: if v { path.clone() } else { n.name.clone() } });
                        }
                        r.context_menu(|ui| {
                            if ui.button(tx!("Aggiungi alle foto selezionate", "Add to selected photos")).clicked() {
                                edits.push(Edit { field: "keywords".into(), mode: Mode::Append, text: path.clone() });
                                ui.close();
                            }
                            if ui.button(tx!("Rimuovi dalle foto selezionate", "Remove from selected photos")).clicked() {
                                edits.push(Edit { field: "keywords".into(), mode: Mode::Remove, text: n.name.clone() });
                                ui.close();
                            }
                            if ui.button(tx!("Copia percorso keyword", "Copy keyword path")).clicked() {
                                ui.ctx().copy_text(path.replace('|', " > "));
                                ui.close();
                            }
                        });
                    }
                };
                if n.children.is_empty() {
                    row(ui, edits);
                } else {
                    let id = ui.make_persistent_id(("kw", &path));
                    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, !filter.is_empty())
                        .show_header(ui, |ui| row(ui, edits))
                        .body(|ui| {
                            for c in &n.children {
                                node_ui(ui, c, &path, flat, hier, filter, edits);
                            }
                        });
                }
            }
            for n in &library {
                node_ui(ui, n, "", &flat, &hier, &filter, &mut edits);
            }
        });
        for e in edits {
            self.apply_iptc(vec![e]);
        }
    }

    /// Asks for an `.xmp` file and opens its preview.
    pub(super) fn import_xmp(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("XMP", &["xmp", "XMP"]).pick_file() else { return };
        match self.load_xmp_preview(&path) {
            Ok(p) => self.metaui.xmp_import = Some(p),
            Err(e) => self.status = tf!("Import XMP non riuscito: {e}", "XMP import failed: {e}"),
        }
    }

    pub(super) fn load_xmp_preview(&self, path: &std::path::Path) -> Result<XmpPreview, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes);
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "XMP".into());
        iptc::template_from_xmp(&text, &name).map(XmpPreview::new)
    }

    pub(super) fn xmp_import_window(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.metaui.xmp_import.take() else { return };
        let mut open = true;
        let mut apply = false;
        let mut save = false;
        let mut cancel = false;
        let targets = self.edit_targets().len();
        let loaded = self.metaui.loaded.clone().unwrap_or_default();
        let mixed = self.metaui.mixed.clone();
        egui::Window::new(tf!("Importa XMP: {}", "Import XMP: {}", p.name)).id(egui::Id::new("xmp-import")).open(&mut open).default_size([940.0, 600.0]).show(ctx, |ui| {
            let unknown: Vec<&str> = p.rows.iter().flat_map(|r| r.unknown.iter().map(String::as_str)).collect();
            if !unknown.is_empty() {
                ui.colored_label(
                    theme::STAR(),
                    tf!(
                        "Codici che Lucida non conosce: {}. I campi che li contengono sono esclusi; spuntali per scriverli così come sono.",
                        "Codes Lucida doesn't know: {}. The fields holding them are left out; tick them to write them as they are.",
                        unknown.join(" ")
                    ),
                );
            }
            if !p.skipped.is_empty() {
                ui.label(
                    RichText::new(tf!("Nel file ma non gestiti da Lucida (non importati): {}", "In the file but not handled by Lucida (not imported): {}", p.skipped.join(", ")))
                        .small()
                        .color(theme::TEXT_DIM()),
                );
            }
            ui.separator();
            ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                egui::Grid::new("xmp-grid").num_columns(4).spacing([8.0, 4.0]).striped(true).show(ui, |ui| {
                    ui.label(RichText::new(tx!("Campo", "Field")).strong());
                    ui.label(RichText::new(tx!("Modo", "Mode")).strong());
                    ui.label(RichText::new(tx!("Valore nel file", "Value in the file")).strong());
                    ui.label(RichText::new(tx!("Risultato (foto corrente)", "Result (current photo)")).strong());
                    ui.end_row();
                    for r in &mut p.rows {
                        let Some(f) = iptc::field(&r.edit.field) else { continue };
                        ui.checkbox(&mut r.on, iptc::label(&f));
                        egui::ComboBox::from_id_salt(("xmp-mode", f.id)).width(110.0).selected_text(r.edit.mode.label()).show_ui(ui, |ui| {
                            for m in [Mode::Replace, Mode::Append, Mode::FillEmpty] {
                                ui.selectable_value(&mut r.edit.mode, m, m.label());
                            }
                        });
                        if f.multiline || r.edit.text.contains('\n') {
                            ui.add_enabled_ui(r.on, |ui| ui.add_sized([280.0, 64.0], egui::TextEdit::multiline(&mut r.edit.text)));
                        } else {
                            ui.add_enabled_ui(r.on, |ui| ui.add_sized([280.0, ui.spacing().interact_size.y], egui::TextEdit::singleline(&mut r.edit.text)));
                        }
                        let result = if !r.on {
                            RichText::new(r.note.unwrap_or(tx!("(non scritto)", "(not written)"))).color(theme::TEXT_DIM())
                        } else if mixed.contains(f.id) && r.edit.mode != Mode::Replace {
                            RichText::new(tx!("(diverso per ogni foto)", "(differs per photo)")).color(theme::TEXT_DIM())
                        } else {
                            let v = iptc::combine(&f, loaded.get(f.id).cloned(), r.edit.mode, &r.edit.text);
                            RichText::new(v.map(|v| iptc::to_text(&v)).unwrap_or_else(|| "—".into()))
                        };
                        ui.add(egui::Label::new(result).truncate());
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let any = p.rows.iter().any(|r| r.on);
                if ui.add_enabled(any && targets > 0, egui::Button::new(tf!("Applica a {targets} foto", "Apply to {targets} photos")).fill(theme::ACCENT())).clicked() {
                    apply = true;
                }
                if ui.add_enabled(any, egui::Button::new(tx!("Salva come modello", "Save as template"))).clicked() {
                    save = true;
                }
                if ui.button(tx!("Annulla", "Cancel")).clicked() {
                    cancel = true;
                }
            });
            ui.label(RichText::new(tx!(
                "Sostituisci: il valore del file prende il posto di quello della foto. Aggiungi: unisce le liste (parole chiave, persone). Solo se vuoto: scrive solo dove il campo è vuoto.",
                "Replace: the file's value takes the place of the photo's. Append: merges lists (keywords, people). Only if empty: writes only where the field is empty."
            )).small().color(theme::TEXT_DIM()));
        });
        if apply {
            self.apply_iptc(p.edits());
        } else if save {
            self.metaui.templates.push(Template { name: p.name.clone(), edits: p.edits() });
            self.metaui.tpl_selected = self.metaui.templates.len() - 1;
            self.metaui.show_templates = true;
            self.status = match self.metaui.save_templates() {
                Ok(()) => tf!("Modello \"{}\" salvato", "Template \"{}\" saved", p.name),
                Err(e) => tf!("Modelli non salvati: {e}", "Templates not saved: {e}"),
            };
        }
        if open && !apply && !save && !cancel {
            self.metaui.xmp_import = Some(p);
        }
    }

    /// Saves a template as an `.xmp` file (asks where when `to` is `None`); the message for the
    /// status bar, `None` when the user cancelled.
    pub(super) fn export_template_xmp(&self, t: &Template, to: Option<&std::path::Path>) -> Result<Option<String>, String> {
        let name = crate::ingest::sanitize(&t.name);
        let path = match to {
            Some(p) => p.to_path_buf(),
            None => match rfd::FileDialog::new().add_filter("XMP", &["xmp"]).set_file_name(format!("{}.xmp", if name.is_empty() { "modello" } else { &name })).save_file() {
                Some(p) => p,
                None => return Ok(None),
            },
        };
        let (x, left_out) = iptc::template_to_xmp(t)?;
        crate::writer::atomic_write(&path, x.as_bytes())?;
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Some(if left_out.is_empty() {
            tf!("Modello esportato in {file}", "Template exported to {file}")
        } else {
            let labels: Vec<&str> = left_out.iter().filter_map(|id| iptc::field(id)).map(|f| iptc::label(&f)).collect();
            tf!(
                "Modello esportato in {file}; non esportabili in XMP (Svuota/Rimuovi voci): {}",
                "Template exported to {file}; not exportable to XMP (Clear/Remove entries): {}",
                labels.join(", ")
            )
        }))
    }

    pub(super) fn templates_window(&mut self, ctx: &egui::Context) {
        if !self.metaui.show_templates {
            return;
        }
        let mut open = true;
        let mut apply: Option<Vec<Edit>> = None;
        let mut save = false;
        let mut from_xmp = false;
        let mut to_xmp = false;
        egui::Window::new(tx!("Modelli metadati", "Metadata templates")).open(&mut open).default_size([560.0, 620.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("tpl")
                    .selected_text(self.metaui.templates.get(self.metaui.tpl_selected).map(|t| t.name.clone()).unwrap_or_else(|| tx!("Nessun modello", "No template").into()))
                    .show_ui(ui, |ui| {
                        for (i, t) in self.metaui.templates.iter().enumerate() {
                            ui.selectable_value(&mut self.metaui.tpl_selected, i, &t.name);
                        }
                    });
                if ui.button(tx!("Nuovo", "New")).clicked() {
                    let edits = self
                        .metaui
                        .text
                        .iter()
                        .filter(|(_, v)| !v.trim().is_empty())
                        .map(|(k, v)| Edit { field: k.to_string(), mode: Mode::Replace, text: v.clone() })
                        .collect();
                    self.metaui.templates.push(Template { name: tf!("Modello {}", "Template {}", self.metaui.templates.len() + 1), edits });
                    self.metaui.tpl_selected = self.metaui.templates.len() - 1;
                    save = true;
                }
                if ui.button(tx!("Da file XMP…", "From XMP file…")).clicked() {
                    from_xmp = true;
                }
                if ui.add_enabled(!self.metaui.templates.is_empty(), egui::Button::new(tx!("Esporta XMP…", "Export XMP…"))).clicked() {
                    to_xmp = true;
                }
                if ui.add_enabled(!self.metaui.templates.is_empty(), egui::Button::new(tx!("Elimina", "Delete"))).clicked() {
                    self.metaui.templates.remove(self.metaui.tpl_selected);
                    self.metaui.tpl_selected = self.metaui.tpl_selected.saturating_sub(1);
                    save = true;
                }
            });
            ui.label(RichText::new(tx!("\"Nuovo\" parte dai campi compilati della foto corrente.", "\"New\" starts from the filled-in fields of the current photo.")).small().color(theme::TEXT_DIM()));
            ui.separator();
            let sel = self.metaui.tpl_selected;
            let Some(t) = self.metaui.templates.get_mut(sel) else {
                ui.label(tx!("Crea un modello con \"Nuovo\".", "Create a template with \"New\"."));
                return;
            };
            ui.horizontal(|ui| {
                ui.label(tx!("Nome", "Name"));
                save |= ui.text_edit_singleline(&mut t.name).changed();
            });
            ScrollArea::vertical().max_height(440.0).show(ui, |ui| {
                egui::Grid::new("tpl-grid").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
                    for f in iptc::FIELDS.iter().chain([&iptc::KEYWORDS]) {
                        let pos = t.edits.iter().position(|e| e.field == f.id);
                        let mut on = pos.is_some();
                        if ui.checkbox(&mut on, iptc::label(f)).changed() {
                            if on {
                                t.edits.push(Edit { field: f.id.into(), mode: Mode::Replace, text: String::new() });
                            } else if let Some(p) = pos {
                                t.edits.remove(p);
                            }
                            save = true;
                        }
                        if let Some(e) = t.edits.iter_mut().find(|e| e.field == f.id) {
                            egui::ComboBox::from_id_salt(("mode", f.id)).width(110.0).selected_text(e.mode.label()).show_ui(ui, |ui| {
                                for m in Mode::ALL {
                                    save |= ui.selectable_value(&mut e.mode, m, m.label()).changed();
                                }
                            });
                            save |= ui.add(egui::TextEdit::singleline(&mut e.text).desired_width(260.0)).changed();
                        } else {
                            ui.label("");
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            let n = self.selection.len().max(1);
            if ui.add(egui::Button::new(tf!("Applica a {n} foto", "Apply to {n} photos")).fill(theme::ACCENT())).clicked() {
                apply = Some(t.edits.clone());
            }
            ui.label(RichText::new(vars::help()).small().color(theme::TEXT_DIM()));
        });
        if save && let Err(e) = self.metaui.save_templates() {
            self.status = tf!("Modelli non salvati: {e}", "Templates not saved: {e}");
        }
        if let Some(e) = apply {
            self.apply_iptc(e);
        }
        if from_xmp {
            self.import_xmp();
        }
        if to_xmp && let Some(t) = self.metaui.templates.get(self.metaui.tpl_selected).cloned() {
            self.status = match self.export_template_xmp(&t, None) {
                Ok(Some(msg)) => msg,
                Ok(None) => self.status.clone(),
                Err(e) => tf!("Modello non esportato: {e}", "Template not exported: {e}"),
            };
        }
        if !open {
            self.metaui.show_templates = false;
        }
    }
}

/// Values shared by all `items`, and the fields whose values differ among them.
pub fn common_values(items: &[crate::catalog::Item]) -> (BTreeMap<&'static str, Value>, HashSet<&'static str>) {
    let all: Vec<BTreeMap<&'static str, Value>> = items.iter().map(iptc::read_all).collect();
    let mut common = BTreeMap::new();
    let mut mixed = HashSet::new();
    let ids: HashSet<&'static str> = all.iter().flat_map(|m| m.keys().copied()).collect();
    for id in ids {
        let first = all[0].get(id);
        if all.iter().all(|m| m.get(id) == first) {
            if let Some(v) = first {
                common.insert(id, v.clone());
            }
        } else {
            mixed.insert(id);
        }
    }
    (common, mixed)
}

fn merge_hier(flat: &Value, hier: &Value) -> String {
    let (Value::Bag(f) | Value::Seq(f)) = flat else { return iptc::to_text(flat) };
    let h: Vec<String> = match hier {
        Value::Bag(l) | Value::Seq(l) => l.clone(),
        _ => Vec::new(),
    };
    f.iter().map(|k| h.iter().find(|x| x.rsplit('|').next() == Some(k.as_str())).cloned().unwrap_or_else(|| k.clone())).collect::<Vec<_>>().join(", ")
}
