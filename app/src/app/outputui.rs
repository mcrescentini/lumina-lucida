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
            gallery_title: "Galleria".into(),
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
                            Ok(p) => (format!("Fatto: {n} foto → {}", p.display()), Some(p)),
                            Err(e) => (format!("Errore: {e}"), None),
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
            Task::Export => "Esporta",
            Task::Sheet => "Contact sheet PDF",
            Task::Gallery => "Galleria web",
        };
        egui::Window::new(title).open(&mut open).default_width(460.0).show(ctx, |ui| {
            ui.label(format!("{n} foto"));
            let o = &mut self.prefs.export;
            match task {
                Task::Export => {
                    egui::Grid::new("export").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label("Formato");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut o.format, Format::Jpeg, "JPEG");
                            ui.selectable_value(&mut o.format, Format::Png, "PNG");
                            ui.selectable_value(&mut o.format, Format::Tiff, "TIFF");
                        });
                        ui.end_row();
                        if o.format == Format::Jpeg {
                            ui.label("Qualità");
                            ui.add(egui::Slider::new(&mut o.quality, 50..=100));
                            ui.end_row();
                        }
                        ui.label("Lato lungo (px)");
                        ui.add(egui::DragValue::new(&mut o.long_side).range(0..=20000)).on_hover_text("0 = dimensione originale");
                        ui.end_row();
                        ui.label("Nitidezza");
                        ui.add(egui::Slider::new(&mut o.sharpen, 0.0..=1.5));
                        ui.end_row();
                        ui.label("Metadati");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut o.meta, MetaMode::All, "Tutti");
                            ui.selectable_value(&mut o.meta, MetaMode::Copyright, "Solo copyright");
                            ui.selectable_value(&mut o.meta, MetaMode::None, "Nessuno");
                        });
                        ui.end_row();
                        ui.label("Rinomina");
                        ui.add(egui::TextEdit::singleline(&mut o.rename).hint_text("vuoto = nome originale"));
                        ui.end_row();
                        ui.label("Filigrana");
                        ui.add(egui::TextEdit::singleline(&mut o.watermark).hint_text("es. © {creator}"));
                        ui.end_row();
                        ui.label("RAW");
                        ui.checkbox(&mut o.develop_raw, "Sviluppa dal sensore (più lento, piena risoluzione)");
                        ui.end_row();
                    });
                }
                Task::Sheet => {
                    let out = &mut self.output;
                    egui::Grid::new("sheet").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label("Colonne × righe");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut out.sheet_cols).range(1..=8));
                            ui.label("×");
                            ui.add(egui::DragValue::new(&mut out.sheet_rows).range(1..=10));
                        });
                        ui.end_row();
                        ui.label("Titolo");
                        ui.text_edit_singleline(&mut out.sheet_title);
                        ui.end_row();
                        ui.label("Didascalia");
                        ui.text_edit_singleline(&mut out.sheet_caption);
                        ui.end_row();
                    });
                }
                Task::Gallery => {
                    ui.horizontal(|ui| {
                        ui.label("Titolo");
                        ui.text_edit_singleline(&mut self.output.gallery_title);
                    });
                    ui.label(RichText::new("Crea index.html con miniature, immagini da 2048 px e visore da tastiera.").small().color(theme::TEXT_DIM()));
                }
            }
            ui.label(RichText::new(vars::HELP).small().color(theme::TEXT_DIM()));
            ui.separator();
            if let Some((a, b)) = self.output.progress {
                ui.add(egui::ProgressBar::new(a as f32 / b.max(1) as f32).text(format!("{a}/{b}")));
            }
            if let Some((msg, path)) = &self.output.result {
                ui.label(msg);
                if let Some(p) = path
                    && ui.button("Mostra").clicked()
                {
                    reveal = Some(p.clone());
                }
            }
            let label = match task {
                Task::Export => "Esporta in…",
                Task::Sheet => "Crea PDF…",
                Task::Gallery => "Crea galleria in…",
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
                            let mut last = Err("nessuna foto".to_string());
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
