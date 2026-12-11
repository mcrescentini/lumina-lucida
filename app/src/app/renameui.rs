//! The Batch Rename window, laid out like Bridge's: presets, destination folder, new filename
//! parts with − / +, options, preview.

use egui::{RichText, Ui};

use super::{Action, App};
use crate::rename::{self, Case, DateSource, DestMode, Facts, Planned, Spec, Token};
use crate::{catalog, fileops, theme};

#[derive(Default)]
pub struct RenameUi {
    pub open: bool,
    items: Vec<catalog::Item>,
    facts: Vec<Facts>,
    plan: Vec<Planned>,
    preset_name: String,
    show_all: bool,
}

/// The widgets of one part; true when something changed.
fn token_ui(ui: &mut Ui, n: usize, t: &mut Token) -> bool {
    let mut changed = false;
    let kinds = Token::kinds();
    let mut k = t.kind_index();
    egui::ComboBox::from_id_salt(("tok-kind", n)).width(150.0).selected_text(kinds[k].0).show_ui(ui, |ui| {
        for (i, (name, _)) in kinds.iter().enumerate() {
            if ui.selectable_value(&mut k, i, *name).changed() {
                changed = true;
            }
        }
    });
    if changed {
        *t = kinds[k].1.clone();
    }
    match t {
        Token::Text(s) => changed |= ui.add(egui::TextEdit::singleline(s).desired_width(170.0)).changed(),
        Token::CurrentName(c) => {
            egui::ComboBox::from_id_salt(("tok-case", n)).selected_text(c.label()).show_ui(ui, |ui| {
                for x in Case::ALL {
                    changed |= ui.selectable_value(c, x, x.label()).changed();
                }
            });
        }
        Token::PreservedName | Token::Folder => {}
        Token::Seq { start, digits } => {
            changed |= ui.add(egui::DragValue::new(start).range(0..=999_999)).on_hover_text(tx!("Valore iniziale", "Start at")).changed();
            const NAMES: [(&str, &str); 6] = [("Una cifra", "One digit"), ("Due cifre", "Two digits"), ("Tre cifre", "Three digits"), ("Quattro cifre", "Four digits"), ("Cinque cifre", "Five digits"), ("Sei cifre", "Six digits")];
            let name = |d: u8| {
                let (it, en) = NAMES[usize::from(d.clamp(1, 6)) - 1];
                if crate::i18n::en() { en } else { it }
            };
            egui::ComboBox::from_id_salt(("tok-digits", n)).selected_text(name(*digits)).show_ui(ui, |ui| {
                for d in 1..=6u8 {
                    changed |= ui.selectable_value(digits, d, name(d)).changed();
                }
            });
        }
        Token::Letter { upper } => {
            changed |= ui.selectable_value(upper, false, "a, b, c").changed();
            changed |= ui.selectable_value(upper, true, "A, B, C").changed();
        }
        Token::Date { source, format } => {
            egui::ComboBox::from_id_salt(("tok-src", n)).selected_text(source.label()).show_ui(ui, |ui| {
                for s in DateSource::ALL {
                    changed |= ui.selectable_value(source, s, s.label()).changed();
                }
            });
            egui::ComboBox::from_id_salt(("tok-fmt", n)).selected_text(rename::date_format_label(format)).show_ui(ui, |ui| {
                for f in rename::DATE_FORMATS {
                    if ui.selectable_label(format == f, rename::date_format_label(f)).clicked() {
                        *format = (*f).to_string();
                        changed = true;
                    }
                }
            });
        }
        Token::Meta(id) => {
            egui::ComboBox::from_id_salt(("tok-meta", n)).selected_text(rename::meta_label(id)).show_ui(ui, |ui| {
                for (k, _, _) in rename::META_FIELDS {
                    if ui.selectable_label(id == k, rename::meta_label(k)).clicked() {
                        *id = (*k).to_string();
                        changed = true;
                    }
                }
            });
        }
        Token::Replace { find, with, ignore_case } => {
            changed |= ui.add(egui::TextEdit::singleline(find).hint_text(tx!("trova", "find")).desired_width(80.0)).changed();
            changed |= ui.add(egui::TextEdit::singleline(with).hint_text(tx!("sostituisci con", "replace with")).desired_width(80.0)).changed();
            changed |= ui.checkbox(ignore_case, tx!("Ignora maiuscole", "Ignore case")).changed();
        }
    }
    changed
}

impl App {
    pub(super) fn open_rename(&mut self) {
        let items = self.target_items();
        if items.is_empty() {
            return;
        }
        self.renameui.facts = items.iter().map(Facts::read).collect();
        self.renameui.items = items;
        self.renameui.plan = rename::plan(&self.prefs.rename_spec, &self.renameui.items, &self.renameui.facts);
        self.renameui.open = true;
        self.renameui.show_all = false;
    }

    pub(super) fn rename_window(&mut self, ctx: &egui::Context) {
        if !self.renameui.open {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut changed = false;
        egui::Window::new(tx!("Rinomina in batch", "Batch Rename")).open(&mut open).default_width(640.0).collapsible(false).show(ctx, |ui| {
            // Presets.
            ui.horizontal(|ui| {
                ui.label(RichText::new(tx!("Predefiniti", "Presets")).strong());
                let mut pick = None;
                egui::ComboBox::from_id_salt("rename-preset").selected_text(if self.renameui.preset_name.is_empty() { tx!("(personalizzato)", "(custom)").to_string() } else { self.renameui.preset_name.clone() }).width(200.0).show_ui(ui, |ui| {
                    if ui.selectable_label(false, tx!("Predefinito di Lucida", "Lucida default")).clicked() {
                        pick = Some((String::new(), Spec::default()));
                    }
                    for p in &self.prefs.rename_presets {
                        if ui.selectable_label(p.name == self.renameui.preset_name, &p.name).clicked() {
                            pick = Some((p.name.clone(), p.spec.clone()));
                        }
                    }
                });
                if let Some((name, spec)) = pick {
                    self.renameui.preset_name = name;
                    self.prefs.rename_spec = spec;
                    changed = true;
                }
                ui.add(egui::TextEdit::singleline(&mut self.renameui.preset_name).hint_text(tx!("nome predefinito", "preset name")).desired_width(140.0));
                let name = self.renameui.preset_name.trim().to_string();
                if ui.add_enabled(!name.is_empty(), egui::Button::new(tx!("Salva", "Save"))).clicked() {
                    self.prefs.rename_presets.retain(|p| p.name != name);
                    self.prefs.rename_presets.push(rename::Preset { name: name.clone(), spec: self.prefs.rename_spec.clone() });
                    self.status = tf!("Predefinito \"{name}\" salvato", "Preset \"{name}\" saved");
                }
                if ui.add_enabled(self.prefs.rename_presets.iter().any(|p| p.name == name), egui::Button::new(tx!("Elimina", "Delete"))).clicked() {
                    self.prefs.rename_presets.retain(|p| p.name != name);
                    self.renameui.preset_name.clear();
                }
            });
            ui.separator();
            let spec = &mut self.prefs.rename_spec;
            // Destination.
            ui.label(RichText::new(tx!("Cartella di destinazione", "Destination folder")).strong());
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut spec.dest, DestMode::Same, tx!("Rinomina nella stessa cartella", "Rename in same folder")).changed();
                changed |= ui.radio_value(&mut spec.dest, DestMode::Move, tx!("Sposta in un'altra cartella", "Move to other folder")).changed();
                changed |= ui.radio_value(&mut spec.dest, DestMode::Copy, tx!("Copia in un'altra cartella", "Copy to other folder")).changed();
            });
            if spec.dest != DestMode::Same {
                ui.horizontal(|ui| {
                    if ui.button(tx!("Sfoglia…", "Browse…")).clicked()
                        && let Some(d) = rfd::FileDialog::new().pick_folder()
                    {
                        spec.folder = Some(d);
                        changed = true;
                    }
                    ui.label(RichText::new(spec.folder.as_ref().map_or_else(|| tx!("nessuna cartella scelta", "no folder chosen").to_string(), |f| f.display().to_string())).color(theme::TEXT_DIM()));
                });
            }
            ui.add_space(6.0);
            // Parts.
            ui.label(RichText::new(tx!("Nuovi nomi file", "New filenames")).strong());
            let mut remove = None;
            let mut insert = None;
            let len = spec.tokens.len();
            for (n, t) in spec.tokens.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= token_ui(ui, n, t);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("+").on_hover_text(tx!("Aggiungi una parte qui sotto", "Add a part below")).clicked() {
                            insert = Some(n + 1);
                        }
                        if ui.add_enabled(len > 1, egui::Button::new("−")).on_hover_text(tx!("Togli questa parte", "Remove this part")).clicked() {
                            remove = Some(n);
                        }
                    });
                });
            }
            if let Some(n) = remove {
                spec.tokens.remove(n);
                changed = true;
            }
            if let Some(n) = insert {
                spec.tokens.insert(n, Token::Text(String::new()));
                changed = true;
            }
            ui.add_space(6.0);
            // Options.
            ui.label(RichText::new(tx!("Opzioni", "Options")).strong());
            changed |= ui.checkbox(&mut spec.preserve, tx!("Mantieni il nome file corrente nei metadati XMP", "Preserve current filename in XMP metadata")).changed();
            ui.horizontal(|ui| {
                ui.label(tx!("Compatibilità:", "Compatibility:"));
                changed |= ui.checkbox(&mut spec.windows, "Windows").changed();
                changed |= ui.checkbox(&mut spec.mac, "macOS").changed();
                changed |= ui.checkbox(&mut spec.unix, "Unix").changed();
                ui.separator();
                ui.label(tx!("Estensione:", "Extension:"));
                egui::ComboBox::from_id_salt("ext-case").selected_text(spec.ext_case.label()).show_ui(ui, |ui| {
                    for c in Case::ALL {
                        changed |= ui.selectable_value(&mut spec.ext_case, c, c.label()).changed();
                    }
                });
            });
            ui.add_space(6.0);
            // Preview.
            ui.label(RichText::new(tx!("Anteprima", "Preview")).strong());
            if let Some(first) = self.renameui.plan.first() {
                egui::Grid::new("rename-first").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                    ui.label(RichText::new(tx!("Nome file corrente:", "Current filename:")).color(theme::TEXT_DIM()));
                    ui.label(&first.from);
                    ui.end_row();
                    ui.label(RichText::new(tx!("Nuovo nome file:", "New filename:")).color(theme::TEXT_DIM()));
                    ui.label(RichText::new(&first.to).strong());
                    ui.end_row();
                });
            }
            let conflicts = self.renameui.plan.iter().filter(|p| p.conflict).count();
            ui.label(tf!("{} file da elaborare", "{} files will be processed", self.renameui.items.len()));
            if conflicts > 0 {
                ui.label(RichText::new(tf!("{conflicts} nomi ripetuti o già presenti: verrà aggiunto _1, _2…", "{conflicts} names repeat or exist: _1, _2… will be added")).color(theme::ACCENT()));
            }
            if self.renameui.show_all {
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    egui::Grid::new("rename-all").num_columns(2).striped(true).spacing([16.0, 2.0]).show(ui, |ui| {
                        for p in &self.renameui.plan {
                            ui.label(RichText::new(&p.from).color(theme::TEXT_DIM()));
                            ui.label(if p.conflict { RichText::new(&p.to).color(theme::ACCENT()) } else { RichText::new(&p.to) });
                            ui.end_row();
                        }
                    });
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                let dest_ok = self.prefs.rename_spec.dest == DestMode::Same || self.prefs.rename_spec.folder.is_some();
                if ui.add_enabled(dest_ok, egui::Button::new(tx!("Rinomina", "Rename")).fill(theme::ACCENT())).clicked() {
                    apply = true;
                }
                if ui.button(tx!("Annulla", "Cancel")).clicked() {
                    cancel = true;
                }
                if ui.selectable_label(self.renameui.show_all, tx!("Anteprima", "Preview")).clicked() {
                    self.renameui.show_all = !self.renameui.show_all;
                }
            });
        });
        if changed {
            self.renameui.plan = rename::plan(&self.prefs.rename_spec, &self.renameui.items, &self.renameui.facts);
        }
        if apply {
            self.run_rename();
        }
        if !open || cancel || apply {
            self.renameui = RenameUi::default();
        }
    }

    fn run_rename(&mut self) {
        let spec = self.prefs.rename_spec.clone();
        let items = std::mem::take(&mut self.renameui.items);
        let facts = std::mem::take(&mut self.renameui.facts);
        let mut all = fileops::Done::default();
        let mut first = None;
        let mut errors = Vec::new();
        let mut done_n = 0;
        for (n, (it, f)) in items.iter().zip(&facts).enumerate() {
            let stem = spec.stem(it, n, f);
            if stem.is_empty() {
                continue;
            }
            let dest = spec.dest_dir(it);
            match fileops::transfer_cased(it, &dest, spec.dest == DestMode::Copy, Some(&stem), spec.ext_case) {
                Ok(d) => {
                    if spec.preserve {
                        rename::write_preserved(&d, &it.name);
                    }
                    if first.is_none() && rename::same_dir(&dest, &it.dir) {
                        first = d.moved.iter().map(|(_, to)| to.clone()).find(|p| catalog::ext_of(p) != "xmp");
                    }
                    done_n += 1;
                    all.extend(d);
                }
                Err(e) => errors.push(e),
            }
        }
        self.status = match errors.first() {
            Some(e) => tf!("{} errori: {e}", "{} errors: {e}", errors.len()),
            None => tf!("{done_n} foto rinominate", "{done_n} photos renamed"),
        };
        if !all.is_empty() {
            self.undo.push(Action::Files(all));
            self.redo.clear();
        }
        self.reload_folder(first);
    }
}
