//! Phase 7 UI: duplicates, similar photos and bursts.

use std::path::PathBuf;

use crossbeam_channel::{Receiver, unbounded};
use egui::{RichText, ScrollArea};

use super::{App, Mode};
use crate::catalog::{self, Item};
use crate::similar::{self, Signature};
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Exact,
    Name,
    Similar,
    Bursts,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Bursts, Kind::Similar, Kind::Exact, Kind::Name];
    fn label(self) -> &'static str {
        match self {
            Kind::Exact => tx!("Identici (contenuto)", "Identical (content)"),
            Kind::Name => tx!("Stesso nome", "Same name"),
            Kind::Similar => tx!("Simili", "Similar"),
            Kind::Bursts => tx!("Raffiche", "Bursts"),
        }
    }
}

/// One group of results: the files and, when computed, their sharpness.
#[derive(Clone)]
pub struct Group {
    pub files: Vec<(PathBuf, Option<f32>)>,
}

pub enum Msg {
    Progress(usize, usize),
    Done(Vec<Group>),
}

pub struct DupesUi {
    pub open: bool,
    kind: Kind,
    threshold: u32,
    ignore_rotation: bool,
    gap: i64,
    other: Option<PathBuf>,
    rx: Option<Receiver<Msg>>,
    progress: Option<(usize, usize)>,
    results: Vec<Group>,
}

impl Default for DupesUi {
    fn default() -> Self {
        Self { open: false, kind: Kind::Bursts, threshold: 10, ignore_rotation: false, gap: 2, other: None, rx: None, progress: None, results: Vec::new() }
    }
}

#[allow(clippy::too_many_arguments)]
fn analyse(kind: Kind, items: Vec<Item>, dates: Vec<Option<String>>, threshold: u32, ignore_rotation: bool, gap: i64, two_sets: Option<usize>, tx: &crossbeam_channel::Sender<Msg>, ctx: &egui::Context) {
    let cache = crate::cache::default_dir();
    let n = items.len();
    let sigs = |tx: &crossbeam_channel::Sender<Msg>| -> Vec<Option<Signature>> {
        items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                if i % 16 == 0 {
                    let _ = tx.send(Msg::Progress(i, n));
                    ctx.request_repaint();
                }
                similar::signature(cache.as_deref(), it.display()).ok()
            })
            .collect()
    };
    let (groups, sharp): (Vec<Vec<usize>>, Vec<Option<f32>>) = match kind {
        Kind::Exact => (similar::exact_groups(&items), vec![None; n]),
        Kind::Name => (similar::same_name_groups(&items), vec![None; n]),
        Kind::Similar | Kind::Bursts => {
            let s = sigs(tx);
            let ok: Vec<usize> = (0..n).filter(|&i| s[i].is_some()).collect();
            let packed: Vec<Signature> = ok.iter().map(|&i| s[i].unwrap_or(Signature { dhash: [0; 4], sharpness: 0.0 })).collect();
            let g = if kind == Kind::Similar {
                similar::similar_groups(&packed, threshold, ignore_rotation)
            } else {
                let times: Vec<Option<i64>> = ok.iter().map(|&i| dates[i].as_deref().and_then(similar::date_secs)).collect();
                similar::bursts(&times, &packed, gap, threshold)
            };
            let g = g.into_iter().map(|grp| grp.into_iter().map(|j| ok[j]).collect()).collect();
            (g, s.iter().map(|x| x.map(|x| x.sharpness)).collect())
        }
    };
    let groups = groups
        .into_iter()
        // Comparing two folders: keep only groups with members on both sides.
        .filter(|g: &Vec<usize>| two_sets.is_none_or(|split| g.iter().any(|&i| i < split) && g.iter().any(|&i| i >= split)))
        .map(|g| Group { files: g.into_iter().map(|i| (items[i].display().to_path_buf(), sharp[i])).collect() })
        .collect();
    let _ = tx.send(Msg::Done(groups));
    ctx.request_repaint();
}

impl App {
    pub(super) fn dupes_window(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.dupes.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    Msg::Progress(a, b) => self.dupes.progress = Some((a, b)),
                    Msg::Done(g) => {
                        self.dupes.results = g;
                        self.dupes.progress = None;
                        self.dupes.rx = None;
                        break;
                    }
                }
            }
        }
        if !self.dupes.open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut select: Option<Vec<PathBuf>> = None;
        let mut export = false;
        egui::Window::new(tx!("Duplicati e simili", "Duplicates and similar")).open(&mut open).default_size([560.0, 600.0]).show(ctx, |ui| {
            let d = &mut self.dupes;
            ui.horizontal_wrapped(|ui| {
                for k in Kind::ALL {
                    ui.selectable_value(&mut d.kind, k, k.label());
                }
            });
            match d.kind {
                Kind::Similar => {
                    ui.add(egui::Slider::new(&mut d.threshold, 0..=24).text(tx!("tolleranza", "tolerance")));
                    ui.checkbox(&mut d.ignore_rotation, tx!("Ignora la rotazione", "Ignore rotation"));
                }
                Kind::Bursts => {
                    ui.add(egui::Slider::new(&mut d.gap, 1..=10).text(tx!("secondi tra gli scatti", "seconds between shots")));
                    ui.add(egui::Slider::new(&mut d.threshold, 0..=24).text(tx!("tolleranza", "tolerance")));
                }
                _ => {}
            }
            ui.horizontal(|ui| {
                let label = d.other.as_ref().map_or(tx!("Solo la cartella corrente", "Current folder only").to_string(), |o| tf!("Confronta con {}", "Compare with {}", o.display()));
                ui.label(label);
                if ui.small_button(tx!("Seconda cartella…", "Second folder…")).clicked() {
                    d.other = rfd::FileDialog::new().pick_folder();
                }
                if d.other.is_some() && ui.small_button("×").clicked() {
                    d.other = None;
                }
            });
            ui.horizontal(|ui| {
                if ui.add_enabled(d.rx.is_none(), egui::Button::new(tx!("Analizza", "Analyse")).fill(theme::ACCENT())).clicked() {
                    start = true;
                }
                if ui.add_enabled(!d.results.is_empty(), egui::Button::new(tx!("Esporta CSV…", "Export CSV…"))).clicked() {
                    export = true;
                }
            });
            if let Some((a, b)) = d.progress {
                ui.add(egui::ProgressBar::new(a as f32 / b.max(1) as f32).text(format!("{a}/{b}")));
            }
            ui.separator();
            ui.label(RichText::new(tf!("{} gruppi", "{} groups", d.results.len())).color(theme::TEXT_DIM()));
            ScrollArea::vertical().show(ui, |ui| {
                for (gi, g) in d.results.iter().enumerate() {
                    let best = g.files.iter().enumerate().filter_map(|(i, (_, s))| s.map(|s| (i, s))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{}.", gi + 1)).color(theme::TEXT_DIM()));
                        if ui.small_button(tx!("Mostra", "Show")).clicked() {
                            select = Some(g.files.iter().map(|(p, _)| p.clone()).collect());
                        }
                    });
                    for (i, (p, s)) in g.files.iter().enumerate() {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let mut t = format!("   {name}");
                        if let Some(s) = s {
                            t += &tf!("   nitidezza {s:.0}", "   sharpness {s:.0}");
                        }
                        let text = if Some(i) == best && g.files.len() > 1 { RichText::new(tf!("{t}   ← più nitida", "{t}   ← sharpest")).color(theme::ACCENT()) } else { RichText::new(t) };
                        ui.label(text).on_hover_text(p.display().to_string());
                    }
                    ui.add_space(4.0);
                }
            });
        });
        if start {
            let mut items = self.items.clone();
            let mut dates: Vec<Option<String>> = (0..items.len()).map(|i| self.dates.get(&i).cloned()).collect();
            let split = self.dupes.other.as_ref().map(|o| {
                let n = items.len();
                if let Ok(s) = catalog::scan(o) {
                    for it in s.items {
                        dates.push(crate::meta::read_item_full(&it).1);
                        items.push(it);
                    }
                }
                n
            });
            let (tx, rx) = unbounded();
            self.dupes.rx = Some(rx);
            self.dupes.results.clear();
            let (kind, thr, rot, gap) = (self.dupes.kind, self.dupes.threshold, self.dupes.ignore_rotation, self.dupes.gap);
            let ctx = ctx.clone();
            std::thread::spawn(move || analyse(kind, items, dates, thr, rot, gap, split, &tx, &ctx));
        }
        if export && let Some(path) = rfd::FileDialog::new().set_file_name("duplicati.csv").save_file() {
            let mut csv = String::from("gruppo;file;nitidezza\n");
            for (gi, g) in self.dupes.results.iter().enumerate() {
                for (p, s) in &g.files {
                    csv += &format!("{};\"{}\";{}\n", gi + 1, p.display().to_string().replace('"', "\"\""), s.map(|s| format!("{s:.0}")).unwrap_or_default());
                }
            }
            self.status = match std::fs::write(&path, csv) {
                Ok(()) => tf!("Esportato {}", "Exported {}", path.display()),
                Err(e) => tf!("Esportazione fallita: {e}", "Export failed: {e}"),
            };
        }
        if let Some(paths) = select {
            // Select the group in the current folder and compare it.
            self.selection = self.view.iter().copied().filter(|&i| paths.iter().any(|p| p == self.items[i].display())).collect();
            if let Some(pos) = self.view.iter().position(|i| self.selection.contains(i)) {
                self.cursor = pos;
                self.mode = Mode::Compare;
                self.cmp_zoom = 1.0;
                self.scroll_strip = true;
            } else {
                self.status = tx!("Il gruppo è in un'altra cartella", "The group is in another folder").into();
            }
        }
        if !open {
            self.dupes.open = false;
        }
    }
}
