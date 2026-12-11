//! The Export settings, laid out like Bridge's Export panel: presets, Save to, file format, image
//! size, metadata; and the export job itself (window, quick export by dragging onto a preset).

use std::path::PathBuf;

use egui::{RichText, Ui};

use super::App;
use super::outputui::Msg;
use crate::catalog::Item;
use crate::output::{self, Conflict, ExportOptions, ExportPreset, Format, Location, MetaMode, Resample, Resize, ResizeMode, Unit};
use crate::theme;

#[derive(Default)]
pub struct ExportUi {
    pub preset_name: String,
}

/// Section title in dialogs: small capitals, dimmed, with room above (like the side panels).
pub fn heading(ui: &mut Ui, s: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(s.to_uppercase()).small().strong().color(theme::TEXT_DIM()));
    ui.add_space(2.0);
}

impl ResizeMode {
    const ALL: [ResizeMode; 7] = [ResizeMode::None, ResizeMode::Percent, ResizeMode::Fit, ResizeMode::LongSide, ResizeMode::ShortSide, ResizeMode::Width, ResizeMode::Height];
    fn label(self) -> &'static str {
        match self {
            ResizeMode::None => tx!("Dimensioni originali", "Original size"),
            ResizeMode::Percent => tx!("Scala", "Scale"),
            ResizeMode::Fit => tx!("Adatta", "Fit"),
            ResizeMode::LongSide => tx!("Lato lungo", "Long side"),
            ResizeMode::ShortSide => tx!("Lato corto", "Short side"),
            ResizeMode::Width => tx!("Larghezza", "Width"),
            ResizeMode::Height => tx!("Altezza", "Height"),
        }
    }
}

impl Resample {
    const ALL: [Resample; 5] = [Resample::BicubicSharper, Resample::Bicubic, Resample::BicubicSmoother, Resample::Bilinear, Resample::Nearest];
    fn label(self) -> &'static str {
        match self {
            Resample::Bicubic => tx!("Bicubica (gradazioni uniformi)", "Bicubic (smooth gradients)"),
            Resample::BicubicSharper => tx!("Bicubica più nitida (riduzione)", "Bicubic sharper (reduction)"),
            Resample::BicubicSmoother => tx!("Bicubica più morbida (ingrandimento)", "Bicubic smoother (enlargement)"),
            Resample::Bilinear => tx!("Bilineare", "Bilinear"),
            Resample::Nearest => tx!("Vicina più prossima (bordi netti)", "Nearest neighbor (hard edges)"),
        }
    }
}

impl Unit {
    fn label(self) -> &'static str {
        match self {
            Unit::Px => "px",
            Unit::Cm => "cm",
            Unit::In => tx!("pollici", "inches"),
        }
    }
}

impl Conflict {
    fn label(self) -> &'static str {
        match self {
            Conflict::Unique => tx!("Crea un nome univoco", "Create unique name"),
            Conflict::Overwrite => tx!("Sovrascrivi", "Overwrite"),
            Conflict::Skip => tx!("Salta", "Skip"),
        }
    }
}

/// The settings form; `templates` are the metadata template names.
pub fn export_form(ui: &mut Ui, o: &mut ExportOptions, templates: &[String]) {
    heading(ui, tx!("Salva in", "Save to"));
    ui.horizontal(|ui| {
        if ui.radio(o.location == Location::Ask, tx!("Chiedi all'avvio", "Ask when starting")).clicked() {
            o.location = Location::Ask;
        }
        if ui.radio(o.location == Location::Original, tx!("Posizione originale", "Original location")).clicked() {
            o.location = Location::Original;
        }
        let folder = matches!(o.location, Location::Folder(_));
        if (ui.radio(folder, tx!("Cartella:", "Folder:")).clicked() || ui.button(tx!("Sfoglia…", "Browse…")).clicked())
            && let Some(d) = rfd::FileDialog::new().pick_folder()
        {
            o.location = Location::Folder(d);
        }
    });
    if let Location::Folder(f) = &o.location {
        ui.label(RichText::new(f.display().to_string()).small().color(theme::TEXT_DIM()));
    }
    ui.horizontal(|ui| {
        let mut sub = !o.subfolder.is_empty();
        if ui.checkbox(&mut sub, tx!("Salva in sottocartella con nome", "Save in subfolder named")).changed() {
            o.subfolder = if sub { tx!("Esportazione", "Export").into() } else { String::new() };
        }
        if sub {
            ui.add(egui::TextEdit::singleline(&mut o.subfolder).desired_width(140.0));
        }
    });
    ui.horizontal(|ui| {
        ui.label(tx!("Se il file esiste:", "If the file exists:"));
        egui::ComboBox::from_id_salt("exp-conflict").selected_text(o.conflict.label()).show_ui(ui, |ui| {
            for c in [Conflict::Unique, Conflict::Overwrite, Conflict::Skip] {
                ui.selectable_value(&mut o.conflict, c, c.label());
            }
        });
    });

    heading(ui, tx!("Tipo di immagine", "Image type"));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut o.format, Format::Jpeg, "JPEG");
        ui.selectable_value(&mut o.format, Format::Png, "PNG");
        ui.selectable_value(&mut o.format, Format::Tiff, "TIFF");
        if o.format == Format::Jpeg {
            ui.separator();
            ui.label(tx!("Qualità", "Quality"));
            let mut q = output::quality_to_12(o.quality);
            if ui.add(egui::Slider::new(&mut q, 0..=12)).on_hover_text(tx!("Scala di Bridge e Photoshop: 12 = massima", "Bridge and Photoshop scale: 12 = maximum")).changed() {
                o.quality = output::quality_from_12(q);
            }
        }
    });

    heading(ui, tx!("Dimensioni immagine", "Image size"));
    let mut r: Resize = o.resize();
    let before = r;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("exp-resize").selected_text(r.mode.label()).show_ui(ui, |ui| {
            for m in ResizeMode::ALL {
                ui.selectable_value(&mut r.mode, m, m.label());
            }
        });
        match r.mode {
            ResizeMode::None => {}
            ResizeMode::Percent => {
                ui.add(egui::DragValue::new(&mut r.percent).range(1.0..=1000.0).suffix(" %"));
            }
            ResizeMode::Fit => {
                ui.add(egui::DragValue::new(&mut r.w).range(1.0..=100_000.0).speed(4.0));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut r.h).range(1.0..=100_000.0).speed(4.0));
            }
            _ => {
                ui.add(egui::DragValue::new(&mut r.w).range(1.0..=100_000.0).speed(4.0));
            }
        }
        if !matches!(r.mode, ResizeMode::None | ResizeMode::Percent) {
            egui::ComboBox::from_id_salt("exp-unit").width(70.0).selected_text(r.unit.label()).show_ui(ui, |ui| {
                for u in [Unit::Px, Unit::Cm, Unit::In] {
                    ui.selectable_value(&mut r.unit, u, u.label());
                }
            });
        }
    });
    ui.horizontal(|ui| {
        ui.label(tx!("Risoluzione", "Resolution"));
        ui.add(egui::DragValue::new(&mut r.ppi).range(1..=4800).suffix(" ppi"));
        if r.mode != ResizeMode::None {
            ui.checkbox(&mut r.no_enlarge, tx!("Non ingrandire", "Don't enlarge"));
        }
    });
    if r.mode != ResizeMode::None {
        ui.horizontal(|ui| {
            ui.label(tx!("Metodo", "Method"));
            egui::ComboBox::from_id_salt("exp-method").width(240.0).selected_text(r.method.label()).show_ui(ui, |ui| {
                for m in Resample::ALL {
                    ui.selectable_value(&mut r.method, m, m.label());
                }
            });
        });
    }
    if r != before || o.resize.is_none() && r.mode != ResizeMode::LongSide {
        o.resize = Some(r);
    }
    ui.horizontal(|ui| {
        ui.label(tx!("Nitidezza", "Sharpening"));
        ui.add(egui::Slider::new(&mut o.sharpen, 0.0..=1.5).fixed_decimals(2));
    });

    heading(ui, tx!("Metadati", "Metadata"));
    ui.horizontal(|ui| {
        ui.label(tx!("Includi originali:", "Include original:"));
        egui::ComboBox::from_id_salt("exp-meta")
            .selected_text(match o.meta {
                MetaMode::All => tx!("Tutto", "All"),
                MetaMode::Copyright => tx!("Copyright e contatti", "Copyright and contact"),
                MetaMode::None => tx!("Nessuno", "None"),
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut o.meta, MetaMode::All, tx!("Tutto", "All"));
                ui.selectable_value(&mut o.meta, MetaMode::Copyright, tx!("Copyright e contatti", "Copyright and contact"));
                ui.selectable_value(&mut o.meta, MetaMode::None, tx!("Nessuno", "None"));
            });
        ui.add_enabled(o.meta == MetaMode::All, egui::Checkbox::new(&mut o.remove_location, tx!("Rimuovi informazioni sulla posizione", "Remove location info")));
    });
    ui.horizontal(|ui| {
        ui.label(tx!("Applica modello:", "Apply template:"));
        egui::ComboBox::from_id_salt("exp-tpl").selected_text(if o.template.is_empty() { tx!("Nessuno", "None").to_string() } else { o.template.clone() }).show_ui(ui, |ui| {
            ui.selectable_value(&mut o.template, String::new(), tx!("Nessuno", "None"));
            for t in templates {
                ui.selectable_value(&mut o.template, t.clone(), t);
            }
        });
        if !o.template.is_empty() {
            ui.selectable_value(&mut o.template_replace, false, tx!("Aggiungi", "Append"));
            ui.selectable_value(&mut o.template_replace, true, tx!("Sostituisci", "Replace"));
        }
    });
    ui.horizontal(|ui| {
        ui.label(tx!("Parole chiave aggiuntive:", "Additional keywords:"));
        ui.add(egui::TextEdit::singleline(&mut o.keywords).hint_text(tx!("separate da ;", "separated by ;")).desired_width(220.0));
    });

    heading(ui, tx!("Altro", "More"));
    egui::Grid::new("exp-more").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label(tx!("Rinomina", "Rename"));
        ui.add(egui::TextEdit::singleline(&mut o.rename).hint_text(tx!("vuoto = nome originale", "empty = original name")));
        ui.end_row();
        ui.label(tx!("Filigrana", "Watermark"));
        ui.add(egui::TextEdit::singleline(&mut o.watermark).hint_text(tx!("es. © {creator}", "e.g. © {creator}")));
        ui.end_row();
        ui.label("RAW");
        ui.checkbox(&mut o.develop_raw, tx!("Sviluppa dal sensore (più lento, piena risoluzione)", "Develop from the sensor (slower, full resolution)"));
        ui.end_row();
    });
}

impl App {
    /// User presets after the built-in ones.
    pub(super) fn all_export_presets(&self) -> Vec<ExportPreset> {
        output::builtin_presets().into_iter().chain(self.prefs.export_presets.iter().cloned()).collect()
    }

    /// The preset row of the Export window.
    pub(super) fn export_presets_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(tx!("Predefinito", "Preset"));
            let mut pick = None;
            let shown = if self.exportui.preset_name.is_empty() { tx!("(personalizzato)", "(custom)").to_string() } else { self.exportui.preset_name.clone() };
            egui::ComboBox::from_id_salt("exp-preset").width(180.0).selected_text(shown).show_ui(ui, |ui| {
                for p in self.all_export_presets() {
                    if ui.selectable_label(p.name == self.exportui.preset_name, &p.name).clicked() {
                        pick = Some(p);
                    }
                }
            });
            if let Some(p) = pick {
                self.exportui.preset_name = p.name;
                self.prefs.export = p.opts;
            }
            ui.add(egui::TextEdit::singleline(&mut self.exportui.preset_name).hint_text(tx!("nome predefinito", "preset name")).desired_width(130.0));
            let name = self.exportui.preset_name.trim().to_string();
            let builtin = output::builtin_presets().iter().any(|p| p.name == name);
            if ui.add_enabled(!name.is_empty() && !builtin, egui::Button::new(tx!("Salva", "Save"))).clicked() {
                let opts = ExportOptions { template_edits: Vec::new(), ..self.prefs.export.clone() };
                match self.prefs.export_presets.iter_mut().find(|p| p.name == name) {
                    Some(p) => p.opts = opts,
                    None => self.prefs.export_presets.push(ExportPreset { name: name.clone(), opts }),
                }
                self.status = tf!("Predefinito \"{name}\" salvato", "Preset \"{name}\" saved");
            }
            if ui.add_enabled(self.prefs.export_presets.iter().any(|p| p.name == name), egui::Button::new(tx!("Elimina", "Delete"))).clicked() {
                self.prefs.export_presets.retain(|p| p.name != name);
                self.exportui.preset_name.clear();
            }
        });
    }

    pub(super) fn template_names(&self) -> Vec<String> {
        self.metaui.templates.iter().map(|t| t.name.clone()).collect()
    }

    /// Exports `items` in the background with `o` (asks for the folder first when the preset says
    /// so). Progress and the result appear in the Export window and the status bar.
    pub(super) fn start_export(&mut self, ctx: &egui::Context, items: Vec<Item>, mut o: ExportOptions) {
        if items.is_empty() {
            return;
        }
        if !o.template.is_empty() {
            o.template_edits = self.metaui.templates.iter().find(|t| t.name == o.template).map(|t| t.edits.clone()).unwrap_or_default();
        }
        let asked: Option<PathBuf> = if o.location == Location::Ask {
            match rfd::FileDialog::new().pick_folder() {
                Some(d) => Some(d),
                None => return,
            }
        } else {
            None
        };
        let total = items.len();
        let c = ctx.clone();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.output.cancel = cancel.clone();
        self.status = tf!("Esportazione di {total} foto…", "Exporting {total} photos…");
        self.run_output(ctx, move |tx| {
            let mut last = None;
            let mut errors = Vec::new();
            let mut skipped = 0;
            let mut written = 0;
            for (i, it) in items.iter().enumerate() {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = tx.send(Msg::Note(tf!("interrotta dopo {i} di {total}", "stopped after {i} of {total}")));
                    break;
                }
                let _ = tx.send(Msg::Progress(i, total));
                c.request_repaint();
                let Some(dest) = o.dest_for(it, asked.as_deref()) else { continue };
                match output::export_one(it, i + 1, &dest, &o) {
                    Ok(Some(_)) => {
                        written += 1;
                        last = Some(dest);
                    }
                    Ok(None) => skipped += 1,
                    Err(e) => errors.push(format!("{}: {e}", it.name)),
                }
            }
            if skipped > 0 {
                let _ = tx.send(Msg::Note(tf!("{skipped} saltate (nome già presente)", "{skipped} skipped (name taken)")));
            }
            if let Some(e) = errors.first() {
                let _ = tx.send(Msg::Note(tf!("{} errori, il primo: {e}", "{} errors, first: {e}", errors.len())));
            }
            let r = match (last, errors.first()) {
                (Some(d), _) => Ok(d),
                (None, Some(e)) => Err(e.clone()),
                (None, None) => Err(tx!("nessuna foto esportata", "no photo exported").to_string()),
            };
            (r, written)
        });
    }
}
