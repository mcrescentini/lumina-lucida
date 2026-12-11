//! Phase 10 UI: export, contact sheet, print and web gallery, all in the background.

use std::path::PathBuf;

use crossbeam_channel::{Receiver, unbounded};
use egui::RichText;

use super::App;
use crate::catalog::Item;
use crate::output;
use crate::{theme, vars};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Export,
    Sheet,
    Gallery,
}

pub enum Msg {
    Progress(usize, usize),
    /// Extra line for the result (skipped files, errors).
    Note(String),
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
    notes: Vec<String>,
    /// Set to stop the running export after the current photo.
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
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
            notes: Vec::new(),
            cancel: Default::default(),
        }
    }
}

impl App {
    fn output_items(&self) -> Vec<Item> {
        // The selection in view order; a single photo when nothing else is selected.
        let sel: Vec<Item> = self.view.iter().filter(|i| self.selection.contains(i)).map(|&i| self.items[i].clone()).collect();
        if sel.is_empty() { self.current().map(|i| vec![self.items[i].clone()]).unwrap_or_default() } else { sel }
    }

    pub(super) fn run_output(&mut self, ctx: &egui::Context, job: impl FnOnce(&crossbeam_channel::Sender<Msg>) -> (Result<PathBuf, String>, usize) + Send + 'static) {
        let (tx, rx) = unbounded();
        self.output.rx = Some(rx);
        self.output.result = None;
        self.output.notes.clear();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (r, n) = job(&tx);
            let _ = tx.send(Msg::Done(r, n));
            ctx.request_repaint();
        });
    }

    /// Progress of a background job in the status bar, with a stop button.
    pub(super) fn output_progress_ui(&mut self, ui: &mut egui::Ui) {
        let Some((a, b)) = self.output.progress else { return };
        if ui.small_button("×").on_hover_text(tx!("Interrompi l'esportazione", "Stop the export")).clicked() {
            self.output.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        ui.add(egui::ProgressBar::new(a as f32 / b.max(1) as f32).desired_width(120.0).text(format!("{a}/{b}")));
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
                    Msg::Note(s) => self.output.notes.push(s),
                    Msg::Done(r, n) => {
                        let mut res = match r {
                            Ok(p) => (tf!("Fatto: {n} foto → {}", "Done: {n} photos → {}", p.display()), Some(p)),
                            Err(e) => (tf!("Errore: {e}", "Error: {e}"), None),
                        };
                        for note in self.output.notes.drain(..) {
                            res.0 = format!("{}; {note}", res.0);
                        }
                        self.status = res.0.clone();
                        self.output.result = Some(res);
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
        let mut cancel = false;
        egui::Window::new(title).open(&mut open).default_width(if task == Task::Export { 560.0 } else { 460.0 }).show(ctx, |ui| {
            ui.label(tf!("{n} foto", "{n} photos"));
            match task {
                Task::Export => {
                    let templates = self.template_names();
                    self.export_presets_row(ui);
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.7).show(ui, |ui| {
                        super::exportui::export_form(ui, &mut self.prefs.export, &templates);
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
            ui.label(RichText::new(vars::help()).small().color(theme::TEXT_DIM())).on_hover_text(tx!("Variabili per Rinomina, Filigrana e didascalie", "Variables for Rename, Watermark and captions"));
            ui.separator();
            if let Some((a, b)) = self.output.progress {
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(a as f32 / b.max(1) as f32).desired_width(ui.available_width() - 90.0).text(format!("{a}/{b}")));
                    if ui.button(tx!("Interrompi", "Stop")).clicked() {
                        self.output.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                });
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
                Task::Export => tx!("Avvia esportazione", "Start export"),
                Task::Sheet => tx!("Crea PDF…", "Create PDF…"),
                Task::Gallery => tx!("Crea galleria in…", "Create gallery in…"),
            };
            ui.horizontal(|ui| {
                if ui.add_enabled(self.output.rx.is_none() && n > 0, egui::Button::new(label).fill(theme::ACCENT())).clicked() {
                    start = true;
                }
                if ui.button(tx!("Annulla", "Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if start {
            let items = self.output_items();
            let total = items.len();
            match task {
                Task::Export => {
                    let o = self.prefs.export.clone();
                    self.start_export(ctx, items, o);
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
        if !open || cancel {
            self.output.open = None;
        }
    }
}
