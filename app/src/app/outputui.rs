//! Phase 10 UI: export, contact sheet, print and web gallery, all in the background.

use std::path::PathBuf;

use crossbeam_channel::{Receiver, unbounded};
use egui::RichText;

use super::App;
use crate::catalog::Item;
use crate::output::{self, ExportOptions, Format, MetaMode};
use crate::{theme, vars};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Export,
    Sheet,
    Gallery,
}

pub enum Msg {
    Progress(usize, usize),
    Done(Result<PathBuf, String>, usize),
}

pub struct OutputUi {
    pub open: Option<Task>,
    sheet_cols: usize,
    sheet_rows: usize,
    sheet_title: String,
    sheet_caption: String,
    gallery_title: String,
    rx: Option<Receiver<Msg>>,
    progress: Option<(usize, usize)>,
    result: Option<(String, Option<PathBuf>)>,
}

impl Default for OutputUi {
    fn default() -> Self {
        Self {
            open: None,
            sheet_cols: 4,
            sheet_rows: 5,
            sheet_title: String::new(),
            sheet_caption: "{filename}  {shutter} f/{aperture}".into(),
            gallery_title: tx!("Galleria", "Gallery").into(),
            rx: None,
            progress: None,
            result: None,
        }
    }
}

impl App {
    fn output_items(&self) -> Vec<Item> {
        // The selection in view order; a single photo when nothing else is selected.
        let sel: Vec<Item> = self.view.iter().filter(|i| self.selection.contains(i)).map(|&i| self.items[i].clone()).collect();
        if sel.is_empty() { self.current().map(|i| vec![self.items[i].clone()]).unwrap_or_default() } else { sel }
    }

    fn run_output(&mut self, ctx: &egui::Context, job: impl FnOnce(&crossbeam_channel::Sender<Msg>) -> (Result<PathBuf, String>, usize) + Send + 'static) {
        let (tx, rx) = unbounded();
        self.output.rx = Some(rx);
        self.output.result = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (r, n) = job(&tx);
            let _ = tx.send(Msg::Done(r, n));
            ctx.request_repaint();
        });
    }

    pub(super) fn print(&mut self, ctx: &egui::Context) {
        let items = self.output_items();
        let caption = self.output.sheet_caption.clone();
        let c = ctx.clone();
        self.run_output(ctx, move |_| {
            let pdf = output::print_pages(&items, &caption);
            let path = std::env::temp_dir().join("Lucida-stampa.pdf");
            let r = std::fs::write(&path, pdf).map(|()| path.clone()).map_err(|e| e.to_string());
            if r.is_ok() {
                // The system viewer prints with the OS dialog (paper, printer, colour).
                super::metaui::open_in_os(&path);
            }
            c.request_repaint();
            (r, items.len())
        });
    }

    pub(super) fn output_window(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.output.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    Msg::Progress(a, b) => self.output.progress = Some((a, b)),
                    Msg::Done(r, n) => {
                        self.output.result = Some(match r {
                            Ok(p) => (tf!("Fatto: {n} foto → {}", "Done: {n} photos → {}", p.display()), Some(p)),
                            Err(e) => (tf!("Errore: {e}", "Error: {e}"), None),
                        });
                        self.output.progress = None;
                        self.output.rx = None;
                        break;
                    }
                }
            }
        }
        let Some(task) = self.output.open else { return };
        let mut open = true;
        let mut start = false;
        let mut reveal = None;
        let n = self.output_items().len();
        let title = match task {
            Task::Export => tx!("Esporta", "Export"),
            Task::Sheet => "Contact sheet PDF",
            Task::Gallery => tx!("Galleria web", "Web gallery"),
        };
        egui::Window::new(title).open(&mut open).default_width(460.0).show(ctx, |ui| {
            ui.label(tf!("{n} foto", "{n} photos"));
            let o = &mut self.prefs.export;
            match task {
                Task::Export => {
                    egui::Grid::new("export").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label(tx!("Formato", "Format"));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut o.format, Format::Jpeg, "JPEG");
                            ui.selectable_value(&mut o.format, Format::Png, "PNG");
                            ui.selectable_value(&mut o.format, Format::Tiff, "TIFF");
                        });
                        ui.end_row();
                        if o.format == Format::Jpeg {
                            ui.label(tx!("Qualità", "Quality"));
                            ui.add(egui::Slider::new(&mut o.quality, 50..=100));
                            ui.end_row();
                        }
                        ui.label(tx!("Lato lungo (px)", "Long side (px)"));
                        ui.add(egui::DragValue::new(&mut o.long_side).range(0..=20000)).on_hover_text(tx!("0 = dimensione originale", "0 = original size"));
                        ui.end_row();
                        ui.label(tx!("Nitidezza", "Sharpening"));
                        ui.add(egui::Slider::new(&mut o.sharpen, 0.0..=1.5));
                        ui.end_row();
                        ui.label(tx!("Metadati", "Metadata"));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut o.meta, MetaMode::All, tx!("Tutti", "All"));
                            ui.selectable_value(&mut o.meta, MetaMode::Copyright, tx!("Solo copyright", "Copyright only"));
                            ui.selectable_value(&mut o.meta, MetaMode::None, tx!("Nessuno", "None"));
                        });
                        ui.end_row();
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
                Task::Sheet => {
                    let out = &mut self.output;
                    egui::Grid::new("sheet").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label(tx!("Colonne × righe", "Columns × rows"));
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut out.sheet_cols).range(1..=8));
                            ui.label("×");
                            ui.add(egui::DragValue::new(&mut out.sheet_rows).range(1..=10));
                        });
                        ui.end_row();
                        ui.label(tx!("Titolo", "Title"));
                        ui.text_edit_singleline(&mut out.sheet_title);
                        ui.end_row();
                        ui.label(tx!("Didascalia", "Caption"));
                        ui.text_edit_singleline(&mut out.sheet_caption);
                        ui.end_row();
                    });
                }
                Task::Gallery => {
                    ui.horizontal(|ui| {
                        ui.label(tx!("Titolo", "Title"));
                        ui.text_edit_singleline(&mut self.output.gallery_title);
                    });
                    ui.label(RichText::new(tx!("Crea index.html con miniature, immagini da 2048 px e visore da tastiera.", "Creates index.html with thumbnails, 2048 px images and a keyboard viewer.")).small().color(theme::TEXT_DIM()));
                }
            }
            ui.label(RichText::new(vars::help()).small().color(theme::TEXT_DIM()));
            ui.separator();
            if let Some((a, b)) = self.output.progress {
                ui.add(egui::ProgressBar::new(a as f32 / b.max(1) as f32).text(format!("{a}/{b}")));
            }
            if let Some((msg, path)) = &self.output.result {
                ui.label(msg);
                if let Some(p) = path
                    && ui.button(tx!("Mostra", "Show")).clicked()
                {
                    reveal = Some(p.clone());
                }
            }
            let label = match task {
                Task::Export => tx!("Esporta in…", "Export to…"),
                Task::Sheet => tx!("Crea PDF…", "Create PDF…"),
                Task::Gallery => tx!("Crea galleria in…", "Create gallery in…"),
            };
            if ui.add_enabled(self.output.rx.is_none() && n > 0, egui::Button::new(label).fill(theme::ACCENT())).clicked() {
                start = true;
            }
        });
        if start {
            let items = self.output_items();
            let total = items.len();
            match task {
                Task::Export => {
                    if let Some(dest) = rfd::FileDialog::new().pick_folder() {
                        let o: ExportOptions = self.prefs.export.clone();
                        let c = ctx.clone();
                        self.run_output(ctx, move |tx| {
                            let mut last = Err(tx!("nessuna foto", "no photo").to_string());
                            let mut errors = Vec::new();
                            for (i, it) in items.iter().enumerate() {
                                let _ = tx.send(Msg::Progress(i, total));
                                c.request_repaint();
                                match output::export_item(it, i + 1, &dest, &o) {
                                    Ok(p) => last = Ok(p),
                                    Err(e) => errors.push(format!("{}: {e}", it.name)),
                                }
                            }
                            let r = match errors.first() {
                                Some(e) if last.is_err() => Err(e.clone()),
                                _ => last.map(|_| dest.clone()),
                            };
                            (r, total - errors.len())
                        });
                    }
                }
                Task::Sheet => {
                    if let Some(path) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("provini.pdf").save_file() {
                        let (cols, rows, title, cap) = (self.output.sheet_cols, self.output.sheet_rows, self.output.sheet_title.clone(), self.output.sheet_caption.clone());
                        let c = ctx.clone();
                        self.run_output(ctx, move |tx| {
                            let pdf = output::contact_sheet(&items, cols, rows, &title, &cap, |i| {
                                let _ = tx.send(Msg::Progress(i, total));
                                c.request_repaint();
                            });
                            (std::fs::write(&path, pdf).map(|()| path.clone()).map_err(|e| e.to_string()), total)
                        });
                    }
                }
                Task::Gallery => {
                    if let Some(dest) = rfd::FileDialog::new().pick_folder() {
                        let title = self.output.gallery_title.clone();
                        let c = ctx.clone();
                        self.run_output(ctx, move |tx| {
                            let r = output::web_gallery(&items, &dest, &title, |i| {
                                let _ = tx.send(Msg::Progress(i, total));
                                c.request_repaint();
                            });
                            (r, total)
                        });
                    }
                }
            }
        }
        if let Some(p) = reveal {
            super::files::reveal_in_os(&p);
        }
        if !open {
            self.output.open = None;
        }
    }
}
