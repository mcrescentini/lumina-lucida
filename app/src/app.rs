//! The application: state, background results, keyboard, and the four areas of the window
//! (top bar, folders panel, content area with grid or viewer, info panel).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Key, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use serde::{Deserialize, Serialize};

mod dupes;
mod auto;
mod files;
mod map;
mod metaui;

#[cfg(test)]
pub use metaui::common_values as common_values_for_tests;
#[cfg(test)]
pub use files::extract_archive as extract_archive_for_tests;
mod outputui;
mod search;
mod view;
mod workspace;

use crate::catalog::{self, Item};
use crate::decode::{FullData, ThumbData};
use crate::loader::{Done, Kind, Loader};
use crate::meta::{Label, Meta};
use crate::paint;
use crate::theme;
use crate::writer::{Change, Job, Outcome, Writer};

const MAX_THUMBS: usize = 3000;
const MAX_RECENT: usize = 12;

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    recent: Vec<PathBuf>,
    thumb_size: f32,
    show_info: bool,
    show_folders: bool,
    auto_advance: bool,
    sort: Sort,
    recent_keywords: Vec<String>,
    sort_dests: Vec<PathBuf>,
    sort_copy: bool,
    editors: Vec<files::Editor>,
    ingest_dest: String,
    ingest_subfolder: String,
    ingest_rename: String,
    ingest_backup: String,
    slide_secs: f32,
    slide_random: bool,
    /// 0 = no overlay, 1 = name and position, 2 = template.
    osd_level: u8,
    osd_template: String,
    libraries: Vec<PathBuf>,
    saved_searches: Vec<crate::index::SavedSearch>,
    export: crate::output::ExportOptions,
    light_theme: bool,
    /// Convert photos to the monitor profile (on by default).
    monitor_color: bool,
    workspaces: Vec<workspace::Workspace>,
    shortcuts: Vec<workspace::Shortcut>,
    /// Update check (off by default) and where to look.
    check_updates: bool,
    update_url: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Sort {
    Name,
    Captured,
    Modified,
    Rating,
    Label,
}

impl Sort {
    const ALL: [Sort; 5] = [Sort::Name, Sort::Captured, Sort::Modified, Sort::Rating, Sort::Label];
    fn label(self) -> &'static str {
        match self {
            Sort::Name => "Nome",
            Sort::Captured => "Data scatto",
            Sort::Modified => "Data file",
            Sort::Rating => "Stelle",
            Sort::Label => "Etichetta",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KindFilter {
    All,
    Raw,
    Jpeg,
    Pairs,
}

impl KindFilter {
    const ALL: [KindFilter; 4] = [KindFilter::All, KindFilter::Raw, KindFilter::Jpeg, KindFilter::Pairs];
    fn label(self) -> &'static str {
        match self {
            KindFilter::All => "Tutti i file",
            KindFilter::Raw => "Con RAW",
            KindFilter::Jpeg => "Con JPEG",
            KindFilter::Pairs => "Coppie RAW+JPEG",
        }
    }
}

/// One undoable action: metadata edits (item, before, after) or file operations.
enum Action {
    Meta(Vec<(usize, Meta, Meta)>),
    Files(crate::fileops::Done),
}

impl Default for Prefs {
    fn default() -> Self {
        Self { recent: Vec::new(), thumb_size: 170.0, show_info: true, show_folders: true, auto_advance: false, sort: Sort::Name,
            recent_keywords: Vec::new(),
            sort_dests: Vec::new(),
            sort_copy: false,
            editors: Vec::new(),
            ingest_dest: String::new(),
            ingest_subfolder: String::new(),
            ingest_rename: String::new(),
            ingest_backup: String::new(),
            slide_secs: 3.0,
            slide_random: false,
            osd_level: 2,
            osd_template: "{name}   {pos}   {shutter}  {aperture}  {iso}  {focal}   {camera}".into(),
            libraries: Vec::new(),
            saved_searches: Vec::new(),
            export: crate::output::ExportOptions::default(),
            light_theme: false,
            monitor_color: true,
            workspaces: Vec::new(),
            shortcuts: Vec::new(),
            check_updates: false,
            update_url: String::new(),
        }
    }
}

struct Thumb {
    tex: TextureHandle,
    orientation: u8,
    size: [usize; 2],
}

struct Full {
    screen: TextureHandle,
    full: Option<TextureHandle>,
    /// Smaller levels, largest first.
    levels: Vec<TextureHandle>,
    /// Animation frames and their durations (ms).
    frames: Vec<(TextureHandle, u32)>,
    clip: TextureHandle,
    peak: TextureHandle,
    hist: Box<[[u32; 256]; 4]>,
    orientation: u8,
    size: [usize; 2],
    source: String,
    exif: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Grid,
    Viewer,
    Compare,
}

/// Viewer zoom: fit the window, or a fixed number of points per image pixel.
#[derive(Clone, Copy, PartialEq)]
enum Zoom {
    Fit,
    Scale(f32),
}

pub struct App {
    ctx: egui::Context,
    metaui: metaui::MetaUi,
    prefs: Prefs,
    folder: Option<PathBuf>,
    subdirs: Vec<PathBuf>,
    items: Vec<Item>,
    /// Filtered, ordered item indices.
    view: Vec<usize>,
    /// Position in `view`.
    cursor: usize,
    selection: BTreeSet<usize>,
    anchor: Option<usize>,
    epoch: u64,
    metas: HashMap<usize, Meta>,
    dates: HashMap<usize, String>,
    gps: HashMap<usize, crate::geo::Gps>,
    writer: Writer,
    pending_writes: usize,
    undo: Vec<Action>,
    redo: Vec<Action>,
    files: files::FilesUi,
    collection: Option<String>,
    show_clip: bool,
    show_peak: bool,
    loupe: bool,
    slideshow: Option<f64>,
    day_filter: Option<String>,
    cmp_zoom: f32,
    cmp_pan: Vec2,
    index: Option<std::sync::Arc<crate::index::Index>>,
    haystack: HashMap<usize, String>,
    hay_tx: crossbeam_channel::Sender<search::Hay>,
    hay_rx: crossbeam_channel::Receiver<search::Hay>,
    quick: String,
    search: search::SearchUi,
    dupes: dupes::DupesUi,
    map: map::MapUi,
    output: outputui::OutputUi,
    auto: auto::AutoUi,
    remote_rx: Option<crossbeam_channel::Receiver<crate::remote::Request>>,
    script_selecting: bool,
    about_open: bool,
    /// Items whose RAW was (or is being) developed automatically.
    developed: HashSet<usize>,
    stacks: bool,
    stack_members: HashMap<usize, Vec<usize>>,
    workspace: workspace::WorkspaceUi,
    update_rx: Option<crossbeam_channel::Receiver<Result<Option<crate::update::Release>, String>>>,
    update_found: Option<crate::update::Release>,
    displays: Vec<crate::display::Display>,
    display_rx: Option<std::sync::mpsc::Receiver<crate::display::Detection>>,
    display_now: Option<(u32, u64)>,
    thumbs: HashMap<usize, Thumb>,
    thumb_req: HashSet<usize>,
    fulls: HashMap<usize, Full>,
    full_req: HashSet<usize>,
    failed: HashMap<usize, String>,
    loader: Loader,
    mode: Mode,
    zoom: Zoom,
    pan: Vec2,
    shown_scale: f32,
    shown_item: Option<usize>,
    min_rating: i8,
    label_filter: Option<Label>,
    tag_filter: bool,
    kind_filter: KindFilter,
    scroll_grid: bool,
    scroll_strip: bool,
    grid_cols: usize,
    grid_offset: f32,
    grid_view_h: f32,
    status: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>) -> Self {
        let mut prefs: Prefs = cc.storage.and_then(|s| eframe::get_value(s, "prefs")).unwrap_or_default();
        prefs.recent.retain(|p| p.is_dir());
        let mut seen = HashSet::new();
        prefs.recent = prefs.recent.into_iter().map(|p| std::fs::canonicalize(&p).unwrap_or(p)).filter(|p| seen.insert(p.clone())).collect();
        theme::install_fonts(&cc.egui_ctx);
        theme::apply_theme(&cc.egui_ctx, prefs.light_theme);
        let (hay_tx, hay_rx) = crossbeam_channel::unbounded();
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            metaui: metaui::MetaUi::new(),
            prefs,
            folder: None,
            subdirs: Vec::new(),
            items: Vec::new(),
            view: Vec::new(),
            cursor: 0,
            selection: BTreeSet::new(),
            anchor: None,
            epoch: 0,
            metas: HashMap::new(),
            dates: HashMap::new(),
            gps: HashMap::new(),
            writer: Writer::new(cc.egui_ctx.clone()),
            pending_writes: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            files: files::FilesUi::default(),
            collection: None,
            show_clip: false,
            show_peak: false,
            loupe: false,
            slideshow: None,
            day_filter: None,
            cmp_zoom: 1.0,
            cmp_pan: Vec2::ZERO,
            index: search::open_index(),
            haystack: HashMap::new(),
            hay_tx,
            hay_rx,
            quick: String::new(),
            search: search::SearchUi::default(),
            dupes: dupes::DupesUi::default(),
            map: map::MapUi::new(cc.egui_ctx.clone()),
            output: outputui::OutputUi::default(),
            auto: auto::AutoUi::default(),
            remote_rx: crate::remote::serve(cc.egui_ctx.clone()),
            script_selecting: false,
            about_open: false,
            developed: HashSet::new(),
            stacks: false,
            stack_members: HashMap::new(),
            workspace: workspace::WorkspaceUi::default(),
            update_rx: None,
            update_found: None,
            displays: Vec::new(),
            display_rx: crate::display::detect_async(),
            display_now: None,
            thumbs: HashMap::new(),
            thumb_req: HashSet::new(),
            fulls: HashMap::new(),
            full_req: HashSet::new(),
            failed: HashMap::new(),
            loader: Loader::new(cc.egui_ctx.clone(), crate::cache::default_dir()),
            mode: Mode::Grid,
            zoom: Zoom::Fit,
            pan: Vec2::ZERO,
            shown_scale: 1.0,
            shown_item: None,
            min_rating: 0,
            label_filter: None,
            tag_filter: false,
            kind_filter: KindFilter::All,
            scroll_grid: false,
            scroll_strip: false,
            grid_cols: 1,
            grid_offset: 0.0,
            grid_view_h: 0.0,
            status: String::new(),
        };
        if let Some(p) = start {
            app.open_path(&p);
        }
        if app.prefs.check_updates && !app.prefs.update_url.trim().is_empty() {
            app.start_update_check();
        }
        app
    }

    // ----- folder & model -------------------------------------------------------------------

    /// Opens a folder, or the folder of a file with that file selected.
    fn open_path(&mut self, p: &Path) {
        if matches!(catalog::ext_of(p).as_str(), "zip" | "cbz") {
            self.open_archive(p);
        } else if p.is_dir() {
            self.open_folder(p.to_path_buf(), None);
        } else if let Some(parent) = p.parent() {
            self.open_folder(parent.to_path_buf(), Some(p.to_path_buf()));
        }
    }

    fn open_folder(&mut self, dir: PathBuf, select: Option<PathBuf>) {
        // One spelling per folder (relative paths, symlinks), so recents never repeat.
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        let select = select.map(|p| std::fs::canonicalize(&p).unwrap_or(p));
        let scan = match catalog::scan(&dir) {
            Ok(s) => s,
            Err(e) => {
                self.status = format!("Impossibile aprire {}: {e}", dir.display());
                return;
            }
        };
        self.prefs.recent.retain(|r| r != &dir);
        self.prefs.recent.insert(0, dir.clone());
        self.prefs.recent.truncate(MAX_RECENT);
        self.set_items(scan.items, scan.subdirs, Some(dir), select);
    }

    /// Replaces the shown items (a folder or a collection) and resets every per-item cache.
    fn set_items(&mut self, items: Vec<Item>, subdirs: Vec<PathBuf>, folder: Option<PathBuf>, select: Option<PathBuf>) {
        self.collection = None;
        self.epoch += 1;
        self.loader.reset(self.epoch);
        self.thumbs.clear();
        self.thumb_req.clear();
        self.fulls.clear();
        self.full_req.clear();
        self.failed.clear();
        self.metas.clear();
        self.dates.clear();
        self.gps.clear();
        self.developed.clear();
        self.metaui.invalidate();
        self.haystack.clear();
        // Item indices change: metadata undo no longer applies, file operations still do.
        self.undo.retain(|a| matches!(a, Action::Files(_)));
        self.redo.clear();
        self.selection.clear();
        self.anchor = None;
        self.items = items;
        self.subdirs = subdirs;
        self.loader.scan_meta(self.epoch, self.items.clone());
        self.folder = folder;
        self.cursor = 0;
        self.rebuild_view();
        if let Some(sel) = select {
            if let Some(pos) = self.view.iter().position(|&i| {
                let it = &self.items[i];
                [&it.jpeg, &it.raw, &it.other].into_iter().flatten().any(|f| f == &sel)
            }) {
                self.cursor = pos;
            }
            self.mode = Mode::Viewer;
        } else {
            self.mode = Mode::Grid;
        }
        self.select_only_cursor();
        self.scroll_grid = true;
        self.scroll_strip = true;
        self.grid_offset = 0.0;
        self.status.clear();
        self.start_indexing();
        self.run_hook("on_open_folder");
    }

    fn passes_filter(&self, idx: usize) -> bool {
        let m = self.metas.get(&idx).copied().unwrap_or_default();
        let rating_ok = if self.min_rating < 0 { m.rating < 0 } else { m.rating >= self.min_rating };
        let it = &self.items[idx];
        let kind_ok = match self.kind_filter {
            KindFilter::All => true,
            KindFilter::Raw => it.raw.is_some(),
            KindFilter::Jpeg => it.jpeg.is_some(),
            KindFilter::Pairs => it.raw.is_some() && it.jpeg.is_some(),
        };
        let day_ok = self.day_filter.as_ref().is_none_or(|d| self.dates.get(&idx).is_some_and(|x| x.get(..10).map(|s| s.replace(':', "-")).as_deref() == Some(d.as_str())));
        rating_ok && kind_ok && day_ok && self.quick_match(idx) && (!self.tag_filter || m.tagged) && self.label_filter.is_none_or(|l| m.label == Some(l))
    }

    fn filter_active(&self) -> bool {
        self.min_rating != 0 || self.label_filter.is_some() || self.tag_filter || self.kind_filter != KindFilter::All || self.day_filter.is_some() || !self.quick.trim().is_empty() || self.stacks
    }

    /// Recomputes the filtered list, keeping the cursor on the same item when it is still visible.
    fn rebuild_view(&mut self) {
        let current = self.current();
        let mut view: Vec<usize> = (0..self.items.len()).filter(|&i| self.passes_filter(i)).collect();
        let meta = |i: &usize| self.metas.get(i).copied().unwrap_or_default();
        match self.prefs.sort {
            Sort::Name => {}
            Sort::Captured => view.sort_by(|a, b| self.dates.get(a).cmp(&self.dates.get(b)).then(a.cmp(b))),
            Sort::Modified => view.sort_by(|a, b| self.items[*a].modified.cmp(&self.items[*b].modified).then(a.cmp(b))),
            Sort::Rating => view.sort_by(|a, b| meta(b).rating.cmp(&meta(a).rating).then(a.cmp(b))),
            Sort::Label => view.sort_by_key(|i| (meta(i).label.map_or(99, |l| l as u8), *i)),
        }
        if self.stacks {
            // One photo per burst: the others of the stack are hidden behind it.
            self.stack_members = self.compute_stacks(&view);
            let hidden: HashSet<usize> = self.stack_members.iter().flat_map(|(lead, m)| m.iter().copied().filter(move |i| i != lead)).collect();
            view.retain(|i| !hidden.contains(i));
        } else {
            self.stack_members.clear();
        }
        self.view = view;
        self.cursor = current.and_then(|c| self.view.iter().position(|&i| i == c)).unwrap_or(0).min(self.view.len().saturating_sub(1));
    }

    fn current(&self) -> Option<usize> {
        self.view.get(self.cursor).copied()
    }

    fn select_only_cursor(&mut self) {
        self.selection.clear();
        if let Some(c) = self.current() {
            self.selection.insert(c);
        }
        self.anchor = Some(self.cursor);
    }

    fn move_cursor(&mut self, to: isize, extend: bool) {
        if self.view.is_empty() {
            return;
        }
        let to = to.clamp(0, self.view.len() as isize - 1) as usize;
        self.cursor = to;
        if extend {
            let a = self.anchor.unwrap_or(to);
            self.selection = (a.min(to)..=a.max(to)).filter_map(|p| self.view.get(p).copied()).collect();
        } else {
            self.select_only_cursor();
        }
        self.scroll_grid = true;
        self.scroll_strip = true;
    }

    // ----- background results -----------------------------------------------------------------

    fn poll(&mut self, ctx: &egui::Context) {
        let mut meta_changed = false;
        // Bound the work per frame so a burst of results never stalls the UI.
        for _ in 0..64 {
            let Ok(done) = self.loader.rx.try_recv() else { break };
            match done {
                Done::Thumb { epoch, idx, data } if epoch == self.epoch => self.add_thumb(ctx, idx, data),
                Done::Placeholder { epoch, idx, data } if epoch == self.epoch && !self.thumbs.contains_key(&idx) => {
                    // Keep the request pending: the real thumbnail replaces this one.
                    let size = data.image.size;
                    let tex = ctx.load_texture(format!("thumb-{idx}"), data.image, TextureOptions::LINEAR);
                    self.thumbs.insert(idx, Thumb { tex, orientation: data.orientation, size });
                }
                Done::Full { epoch, idx, data } if epoch == self.epoch => self.add_full(ctx, idx, *data),
                Done::Meta { epoch, idx, meta, date, gps } if epoch == self.epoch => {
                    if let Some(g) = gps {
                        self.gps.insert(idx, g);
                    }
                    // An edit made while the scan was running wins over what the scan read.
                    self.metas.entry(idx).or_insert(meta);
                    if let Some(d) = date {
                        self.dates.insert(idx, d);
                    }
                    meta_changed = true;
                }
                Done::Failed { epoch, idx, kind, err } if epoch == self.epoch => {
                    match kind {
                        Kind::Thumb => self.thumb_req.remove(&idx),
                        Kind::Full | Kind::Develop => self.full_req.remove(&idx),
                    };
                    if kind == Kind::Develop {
                        self.status = format!("Sviluppo RAW non riuscito: {err}");
                        continue;
                    }
                    log::warn!("{}: {err}", self.items.get(idx).map(|i| i.name.as_str()).unwrap_or("?"));
                    self.failed.insert(idx, err);
                }
                _ => {}
            }
        }
        while let Ok(o) = self.writer.rx.try_recv() {
            self.pending_writes = self.pending_writes.saturating_sub(1);
            if self.pending_writes == 0 && !self.metaui.has_unsaved() {
                self.metaui.invalidate();
            }
            if let Outcome::Failed { epoch, path, err, .. } = o
                && epoch == self.epoch
            {
                self.status = format!("Errore salvataggio {}: {err}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
        }
        if meta_changed && (self.filter_active() || self.prefs.sort != Sort::Name) {
            self.rebuild_view();
        }
    }

    // ----- metadata edits ---------------------------------------------------------------------

    /// Items an edit applies to: the selection when the cursor is inside a multiple selection,
    /// otherwise the item under the cursor.
    fn edit_targets(&self) -> Vec<usize> {
        match self.current() {
            Some(c) if self.selection.len() > 1 && self.selection.contains(&c) => self.selection.iter().copied().collect(),
            Some(c) => vec![c],
            None => Vec::new(),
        }
    }

    fn writer_handle(&self) -> crossbeam_channel::Sender<Job> {
        self.writer.sender()
    }

    /// After queuing a write: the item now has (or will have) its sidecar, so later reads,
    /// moves and renames include it.
    pub(super) fn note_sidecar(&mut self, idx: usize) {
        let it = &mut self.items[idx];
        if it.sidecar.is_none() && (it.raw.is_some() || it.other.is_some()) {
            it.sidecar = Some(it.sidecar_path());
        }
    }

    fn write(&mut self, idx: usize, change: Change) {
        self.note_sidecar(idx);
        self.pending_writes += 1;
        self.writer.send(Job { epoch: self.epoch, targets: self.items[idx].write_targets(), change, iptc: Vec::new(), item: None, seq: 0, date: None, gps: None });
    }

    fn apply_change(&mut self, change: Change) {
        let targets = self.edit_targets();
        let mut entry = Vec::new();
        for idx in targets.iter().copied() {
            let before = self.metas.get(&idx).copied().unwrap_or_default();
            let after = change.applied(before);
            if before == after {
                continue;
            }
            self.metas.insert(idx, after);
            self.write(idx, change);
            entry.push((idx, before, after));
        }
        if entry.is_empty() {
            return;
        }
        self.undo.push(Action::Meta(entry));
        self.redo.clear();
        let n = targets.len();
        if self.filter_active() || matches!(self.prefs.sort, Sort::Rating | Sort::Label) {
            self.rebuild_view();
        }
        if change.rating.is_some() || change.label.is_some() {
            self.run_hook("on_rating");
        }
        if self.prefs.auto_advance && n == 1 {
            self.move_cursor(self.cursor as isize + 1, false);
        }
        self.status = if n > 1 { format!("{n} foto aggiornate") } else { String::new() };
    }

    fn undo_redo(&mut self, undo: bool) {
        let Some(action) = (if undo { self.undo.pop() } else { self.redo.pop() }) else { return };
        match action {
            Action::Meta(entry) => {
                for &(idx, before, after) in &entry {
                    let m = if undo { before } else { after };
                    self.metas.insert(idx, m);
                    self.write(idx, Change::full(m));
                }
                self.status = format!("{} {} foto", if undo { "Annullato su" } else { "Ripristinato su" }, entry.len());
                if undo { self.redo.push(Action::Meta(entry)) } else { self.undo.push(Action::Meta(entry)) }
                if self.filter_active() {
                    self.rebuild_view();
                }
            }
            Action::Files(done) if undo => {
                let errors = crate::fileops::undo(&done);
                self.status = match errors.first() {
                    Some(e) => format!("Annullamento incompleto: {e}"),
                    None => "Operazione sui file annullata".into(),
                };
                let back = done.moved.first().map(|(from, _)| from.clone());
                self.reload_folder(back);
            }
            Action::Files(_) => self.status = "Le operazioni sui file non si possono ripetere".into(),
        }
    }

    fn set_rating(&mut self, r: i8) {
        self.apply_change(Change { rating: Some(r), ..Default::default() });
    }

    /// Pressing the label of the current photo again removes it.
    fn toggle_label(&mut self, l: Label) {
        let cur = self.current().and_then(|c| self.metas.get(&c)).and_then(|m| m.label);
        let v = if cur == Some(l) { None } else { Some(l) };
        self.apply_change(Change { label: Some(v), ..Default::default() });
    }

    fn toggle_tag(&mut self) {
        let cur = self.current().and_then(|c| self.metas.get(&c)).is_some_and(|m| m.tagged);
        self.apply_change(Change { tagged: Some(!cur), ..Default::default() });
    }

    fn add_thumb(&mut self, ctx: &egui::Context, idx: usize, data: ThumbData) {
        let size = data.image.size;
        let tex = ctx.load_texture(format!("thumb-{idx}"), data.image, TextureOptions::LINEAR);
        self.thumb_req.remove(&idx);
        self.thumbs.insert(idx, Thumb { tex, orientation: data.orientation, size });
    }

    fn add_full(&mut self, ctx: &egui::Context, idx: usize, data: FullData) {
        self.full_req.remove(&idx);
        if data.source.starts_with("RAW sviluppato") && Some(idx) == self.current() {
            self.status = format!("{} pronto (D)", data.source);
        }
        let screen = ctx.load_texture(format!("screen-{idx}"), data.screen, TextureOptions::LINEAR);
        let full = data.full.map(|f| ctx.load_texture(format!("full-{idx}"), f, TextureOptions::LINEAR));
        let frames = data.frames.into_iter().enumerate().map(|(n, (f, ms))| (ctx.load_texture(format!("frame{n}-{idx}"), f, TextureOptions::LINEAR), ms)).collect();
        let levels = data.levels.into_iter().enumerate().map(|(n, l)| ctx.load_texture(format!("lvl{n}-{idx}"), l, TextureOptions::LINEAR)).collect();
        let clip = ctx.load_texture(format!("clip-{idx}"), data.clipping, TextureOptions::NEAREST);
        let peak = ctx.load_texture(format!("peak-{idx}"), data.peaking, TextureOptions::LINEAR);
        self.fulls.insert(idx, Full { screen, full, levels, frames, clip, peak, hist: data.histogram, orientation: data.orientation, size: data.size, source: data.source, exif: data.exif });
    }

    fn want_thumb(&mut self, idx: usize) {
        if !self.thumbs.contains_key(&idx) && !self.failed.contains_key(&idx) && self.thumb_req.insert(idx) {
            self.loader.want(self.epoch, idx, self.items[idx].display().to_path_buf(), Kind::Thumb);
        }
    }

    /// Current image first, then its neighbours: queued so that the current one is decoded first.
    fn request_fulls(&mut self) {
        let Some(cur) = self.current() else { return };
        // A small camera preview (DJI DNGs carry 960×720, some Sony 1616 px): develop the sensor
        // data in the background so the photo under the cursor is shown at full resolution.
        if let Some(f) = self.fulls.get(&cur)
            && f.source.starts_with("Anteprima incorporata")
            && f.size[0].max(f.size[1]) < 2000
            && let Some(raw) = self.items[cur].raw.clone()
            && self.developed.insert(cur)
        {
            self.loader.want(self.epoch, cur, raw, Kind::Develop);
            self.status = "Anteprima piccola: sviluppo del RAW in corso…".into();
        }
        let c = self.cursor as isize;
        let mut order: Vec<usize> = [c, c + 1, c - 1, c + 2].iter().filter_map(|&p| usize::try_from(p).ok()).filter_map(|p| self.view.get(p).copied()).collect();
        if self.mode == Mode::Compare {
            let mut cmp = self.compare_items();
            cmp.retain(|i| !order.contains(i));
            order.splice(1..1, cmp);
        }
        let keep: HashSet<usize> = order.iter().copied().collect();
        for d in self.loader.retain_full(|i| keep.contains(&i)) {
            self.full_req.remove(&d);
        }
        // Push lowest priority first: the worker pops the last one pushed.
        for &idx in order.iter().rev() {
            if !self.fulls.contains_key(&idx) && !self.failed.contains_key(&idx) && self.full_req.insert(idx) {
                self.loader.want(self.epoch, idx, self.items[idx].display().to_path_buf(), Kind::Full);
            }
        }
        // Keep a small window of decoded images around the cursor.
        let window: HashSet<usize> = (c - 3..=c + 4).filter_map(|p| usize::try_from(p).ok()).filter_map(|p| self.view.get(p).copied()).collect();
        self.fulls.retain(|k, _| window.contains(k) || order.contains(k));
    }

    fn evict_thumbs(&mut self, visible: &HashSet<usize>) {
        if self.thumbs.len() <= MAX_THUMBS {
            return;
        }
        let excess = self.thumbs.len() - MAX_THUMBS;
        let victims: Vec<usize> = self.thumbs.keys().filter(|k| !visible.contains(k)).take(excess).copied().collect();
        for v in victims {
            self.thumbs.remove(&v);
            self.thumb_req.remove(&v);
        }
    }

    // ----- input ------------------------------------------------------------------------------

    fn handle_drop(&mut self, ctx: &egui::Context) {
        let dropped: Option<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| { let p = f.path(); (!p.as_os_str().is_empty()).then(|| p.to_path_buf()) }));
        if let Some(p) = dropped {
            self.open_path(&p);
        }
    }

    fn pick_folder(&mut self) {
        let mut dlg = rfd::FileDialog::new();
        if let Some(f) = &self.folder {
            dlg = dlg.set_directory(f);
        }
        if let Some(dir) = dlg.pick_folder() {
            self.open_folder(dir, None);
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if self.custom_keys(ctx) {
            return;
        }
        let (cmd, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        if cmd && pressed(Key::O) {
            self.pick_folder();
            return;
        }
        if cmd && pressed(Key::A) {
            self.selection = self.view.iter().copied().collect();
            return;
        }
        if cmd && pressed(Key::D) {
            self.select_only_cursor();
            return;
        }
        if cmd && shift && pressed(Key::C) {
            self.copy_metadata();
            return;
        }
        if cmd && shift && pressed(Key::V) {
            self.paste_metadata();
            return;
        }
        if cmd && !shift && pressed(Key::I) {
            self.prefs.show_info = true;
            self.metaui.tab = metaui::RightTab::Metadata;
            return;
        }
        if cmd && !shift && pressed(Key::K) {
            self.auto.palette = true;
            return;
        }
        if cmd && shift && pressed(Key::K) {
            self.prefs.show_info = true;
            self.metaui.tab = metaui::RightTab::Keywords;
            return;
        }
        if cmd && shift && pressed(Key::E) {
            self.output.open = Some(outputui::Task::Export);
            return;
        }
        if cmd && pressed(Key::P) {
            self.print(ctx);
            return;
        }
        if cmd && pressed(Key::F) {
            self.search.open = true;
            return;
        }
        if cmd && pressed(Key::Backspace) {
            self.trash_targets();
            return;
        }
        if cmd && pressed(Key::OpenBracket) {
            self.rotate_targets(false);
            return;
        }
        if cmd && pressed(Key::CloseBracket) {
            self.rotate_targets(true);
            return;
        }
        if cmd && shift && pressed(Key::I) {
            self.open_ingest();
            return;
        }
        if cmd && pressed(Key::Z) {
            self.undo_redo(!shift);
            return;
        }
        if cmd {
            return;
        }
        if pressed(Key::F2) {
            self.files.rename_open = true;
        }
        let alt = ctx.input(|i| i.modifiers.alt);
        if alt {
            for (n, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].into_iter().enumerate() {
                if pressed(k) {
                    self.sort_manager_key(n);
                }
            }
            return;
        }
        for (k, r) in [(Key::Num0, 0i8), (Key::Num1, 1), (Key::Num2, 2), (Key::Num3, 3), (Key::Num4, 4), (Key::Num5, 5)] {
            if pressed(k) {
                self.set_rating(r);
            }
        }
        if pressed(Key::X) {
            self.set_rating(-1);
        }
        if pressed(Key::U) {
            self.set_rating(0);
        }
        for (k, l) in [(Key::Num6, Label::Red), (Key::Num7, Label::Yellow), (Key::Num8, Label::Green), (Key::Num9, Label::Blue)] {
            if pressed(k) {
                self.toggle_label(if shift && l == Label::Blue { Label::Purple } else { l });
            }
        }
        if pressed(Key::T) {
            self.toggle_tag();
        }
        if pressed(Key::C) {
            self.mode = if self.mode == Mode::Compare { Mode::Viewer } else { Mode::Compare };
            self.cmp_zoom = 1.0;
            self.cmp_pan = Vec2::ZERO;
        }
        if pressed(Key::L) {
            self.loupe = !self.loupe;
        }
        if pressed(Key::J) {
            self.show_clip = !self.show_clip;
        }
        if pressed(Key::P) {
            self.show_peak = !self.show_peak;
        }
        if pressed(Key::S) {
            self.toggle_slideshow(ctx);
        }
        if pressed(Key::O) {
            self.prefs.osd_level = (self.prefs.osd_level + 1) % 3;
        }
        if pressed(Key::R) {
            self.random_photo(ctx);
        }
        if pressed(Key::D)
            && let Some(idx) = self.current()
            && let Some(raw) = self.items[idx].raw.clone()
        {
            // Develop the sensor data for a real 100 % view (previews can be 1616 px).
            self.full_req.insert(idx);
            self.loader.want(self.epoch, idx, raw, Kind::Develop);
            self.status = "Sviluppo del RAW in corso…".into();
        }
        let c = self.cursor as isize;
        let cols = if self.mode == Mode::Grid { self.grid_cols.max(1) as isize } else { 1 };
        let page = if self.mode == Mode::Grid { cols * ((self.grid_view_h / (self.prefs.thumb_size + 42.0)).floor() as isize).max(1) } else { 10 };
        if pressed(Key::ArrowRight) {
            self.move_cursor(c + 1, shift);
        }
        if pressed(Key::ArrowLeft) {
            self.move_cursor(c - 1, shift);
        }
        if pressed(Key::ArrowDown) {
            self.move_cursor(c + cols, shift);
        }
        if pressed(Key::ArrowUp) {
            self.move_cursor(c - cols, shift);
        }
        if pressed(Key::PageDown) {
            self.move_cursor(c + page, shift);
        }
        if pressed(Key::PageUp) {
            self.move_cursor(c - page, shift);
        }
        if pressed(Key::Home) {
            self.move_cursor(0, shift);
        }
        if pressed(Key::End) {
            self.move_cursor(self.view.len() as isize - 1, shift);
        }
        if pressed(Key::Enter) || pressed(Key::Space) {
            self.mode = if self.mode == Mode::Grid { Mode::Viewer } else { Mode::Grid };
            self.scroll_grid = true;
            self.scroll_strip = true;
        }
        if pressed(Key::Escape) {
            let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            if fullscreen {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            } else if self.mode == Mode::Viewer {
                self.mode = Mode::Grid;
                self.scroll_grid = true;
            }
        }
        if pressed(Key::F) {
            let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
        if pressed(Key::Z) && self.mode == Mode::Viewer {
            self.zoom = match self.zoom {
                Zoom::Fit => Zoom::Scale(1.0 / ctx.pixels_per_point()),
                Zoom::Scale(_) => Zoom::Fit,
            };
            self.pan = Vec2::ZERO;
        }
        if pressed(Key::I) {
            self.prefs.show_info = !self.prefs.show_info;
        }
        if pressed(Key::Tab) {
            let show = !(self.prefs.show_info || self.prefs.show_folders);
            self.prefs.show_info = show;
            self.prefs.show_folders = show;
        }
    }

    // ----- top bar ----------------------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Lucida").font(theme::semibold(15.0)));
            ui.add_space(8.0);
            self.menus(ui);
            ui.add_space(8.0);
            if ui.button("Apri cartella…").on_hover_text("Cmd/Ctrl+O").clicked() {
                self.pick_folder();
            }
            ui.add_space(12.0);
            ui.separator();
            if ui.selectable_label(self.mode == Mode::Grid, "Griglia").clicked() {
                self.mode = Mode::Grid;
                self.scroll_grid = true;
            }
            if ui.selectable_label(self.mode == Mode::Viewer, "Visore").clicked() {
                self.mode = Mode::Viewer;
                self.scroll_strip = true;
            }
            if ui.selectable_label(self.mode == Mode::Compare, "Confronto").on_hover_text("C · 2–4 foto selezionate").clicked() {
                self.mode = Mode::Compare;
                self.scroll_strip = true;
            }
            ui.separator();
            self.workspace_menu(ui);
        });
        // Second row: filters, sorting, thumbnail size.
        ui.horizontal_wrapped(|ui| {
            ui.label("Stelle:");
            let mut changed = false;
            let mut counts = [0usize; 7];
            for i in 0..self.items.len() {
                let r = self.metas.get(&i).map_or(0, |m| m.rating);
                counts[(r + 1).clamp(0, 6) as usize] += 1;
            }
            let at_least = |r: i8| counts[(r + 1) as usize..].iter().sum::<usize>();
            for (v, txt) in [(0i8, "Tutte"), (1, "1+"), (2, "2+"), (3, "3+"), (4, "4+"), (5, "5"), (-1, "Scartate")] {
                let n = if v < 0 { counts[0] } else if v == 0 { self.items.len() } else { at_least(v) };
                if ui.selectable_label(self.min_rating == v, txt).on_hover_text(format!("{n} foto")).clicked() {
                    self.min_rating = v;
                    changed = true;
                }
            }
            ui.separator();
            ui.label("Etichetta:");
            for l in Label::ALL {
                let on = self.label_filter == Some(l);
                let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                ui.painter().circle_filled(rect.center(), if on { 7.0 } else { 5.5 }, l.color());
                if on {
                    ui.painter().circle_stroke(rect.center(), 8.5, Stroke::new(1.5, Color32::WHITE));
                }
                if resp.on_hover_text(l.italian()).clicked() {
                    self.label_filter = if on { None } else { Some(l) };
                    changed = true;
                }
            }
            if ui.selectable_label(self.tag_filter, "Tag").on_hover_text("Solo foto con tag").clicked() {
                self.tag_filter = !self.tag_filter;
                changed = true;
            }
            let kind = self.kind_filter;
            egui::ComboBox::from_id_salt("kind").selected_text(kind.label()).show_ui(ui, |ui| {
                for k in KindFilter::ALL {
                    ui.selectable_value(&mut self.kind_filter, k, k.label());
                }
            });
            changed |= kind != self.kind_filter;
            if ui.selectable_label(self.stacks, "Pile").on_hover_text("Raggruppa le raffiche (scatti a meno di 1 s): una foto per pila").clicked() {
                self.stacks = !self.stacks;
                changed = true;
            }
            if changed {
                self.rebuild_view();
                self.select_only_cursor();
                self.scroll_grid = true;
            }
            ui.separator();
            let q = ui.add(egui::TextEdit::singleline(&mut self.quick).hint_text("Filtra…").desired_width(130.0));
            if q.changed() {
                self.rebuild_view();
                self.select_only_cursor();
                self.scroll_grid = true;
            }
            let before = self.prefs.sort;
            egui::ComboBox::from_id_salt("sort").selected_text(format!("Ordina: {}", self.prefs.sort.label())).show_ui(ui, |ui| {
                for s in Sort::ALL {
                    ui.selectable_value(&mut self.prefs.sort, s, s.label());
                }
            });
            if before != self.prefs.sort {
                self.rebuild_view();
                self.scroll_grid = true;
            }
            ui.checkbox(&mut self.prefs.auto_advance, "Avanza").on_hover_text("Dopo stella/etichetta passa alla foto successiva");
            if self.mode == Mode::Grid {
                ui.separator();
                ui.add(egui::Slider::new(&mut self.prefs.thumb_size, 90.0..=320.0).show_value(false)).on_hover_text("Dimensione miniature");
            }
        });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let shown = self.view.len();
            let total = self.items.len();
            let mut s = if shown == total { format!("{total} foto") } else { format!("{shown} di {total} foto") };
            if self.selection.len() > 1 {
                s += &format!(" · {} selezionate", self.selection.len());
            }
            if self.mode == Mode::Viewer {
                s += &format!(" · zoom {:.0}%", self.shown_scale * ui.ctx().pixels_per_point() * 100.0);
            }
            if self.pending_writes > 0 {
                s += &format!(" · salvataggio {}", self.pending_writes);
            }
            let loading = self.thumb_req.len() + self.full_req.len();
            if loading > 0 {
                s += &format!(" · caricamento {loading}");
            }
            ui.label(egui::RichText::new(s).color(theme::TEXT_DIM()));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(&self.status).color(theme::TEXT_DIM()));
            });
        });
    }

    // ----- folders panel ----------------------------------------------------------------------

    fn folders_panel(&mut self, ui: &mut Ui) {
        let mut open: Option<PathBuf> = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(6.0);
            if let Some(folder) = self.folder.clone() {
                ui.label(egui::RichText::new("CARTELLA").small().color(theme::TEXT_DIM()));
                let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.display().to_string());
                ui.label(egui::RichText::new(name).strong()).on_hover_text(folder.display().to_string());
                if let Some(parent) = folder.parent()
                    && ui.selectable_label(false, "..   Cartella superiore").clicked()
                {
                    open = Some(parent.to_path_buf());
                }
                for d in &self.subdirs {
                    let n = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.selectable_label(false, format!("{n}/")).clicked() {
                        open = Some(d.clone());
                    }
                }
                ui.add_space(14.0);
            }
            if let Some(c) = &self.collection {
                ui.label(egui::RichText::new("COLLEZIONE").small().color(theme::TEXT_DIM()));
                ui.label(egui::RichText::new(c).strong());
                ui.add_space(14.0);
            }
            self.saved_searches_panel(ui);
            ui.add_space(14.0);
            ui.label(egui::RichText::new("RECENTI").small().color(theme::TEXT_DIM()));
            for r in &self.prefs.recent {
                let n = r.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.display().to_string());
                let current = self.folder.as_ref() == Some(r);
                if ui.selectable_label(current, n).on_hover_text(r.display().to_string()).clicked() {
                    open = Some(r.clone());
                }
            }
        });
        if let Some(p) = open {
            self.open_folder(p, None);
        }
    }

    fn left_panel(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("sortmgr").resizable(false).frame(Frame::new()).show(ui, |ui| {
            self.days_panel(ui);
            self.sort_manager(ui);
        });
        self.folders_panel(ui);
    }

    // ----- info panel -------------------------------------------------------------------------

    fn right_panel(&mut self, ui: &mut Ui) {
        self.right_tabs(ui);
        match self.metaui.tab {
            metaui::RightTab::Info => self.info_panel(ui),
            metaui::RightTab::Metadata => self.metadata_tab(ui),
            metaui::RightTab::Keywords => self.keywords_tab(ui),
            metaui::RightTab::Map => self.map_tab(ui),
        }
    }

    fn info_panel(&mut self, ui: &mut Ui) {
        let Some(idx) = self.current() else {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Nessuna foto selezionata").color(theme::TEXT_DIM()));
            return;
        };
        let item = self.items[idx].clone();
        let meta = self.metas.get(&idx).copied().unwrap_or_default();
        let mut action: Option<Change> = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(&item.name).font(theme::semibold(14.0)));
            ui.label(egui::RichText::new(item.kinds()).color(theme::TEXT_DIM()));
            ui.add_space(8.0);
            ui.label(egui::RichText::new("VALUTAZIONE").small().color(theme::TEXT_DIM()));
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
            let stars = paint::stars(ui.painter(), rect.left_center() + vec2(2.0, 0.0), 8.0, meta.rating.max(0), theme::STAR(), theme::TEXT_DIM(), true);
            if meta.rating < 0 {
                ui.painter().text(pos2(stars[4].right() + 12.0, rect.center().y), Align2::LEFT_CENTER, "Scartata", FontId::proportional(12.0), Color32::from_rgb(0xE5, 0x48, 0x4D));
            }
            if resp.clicked()
                && let Some(p) = resp.interact_pointer_pos()
                && let Some(n) = stars.iter().position(|r| r.contains(p))
            {
                let n = n as i8 + 1;
                action = Some(Change { rating: Some(if meta.rating == n { 0 } else { n }), ..Default::default() });
            }
            ui.horizontal(|ui| {
                if ui.selectable_label(meta.rating < 0, "Scarta (X)").clicked() {
                    action = Some(Change { rating: Some(if meta.rating < 0 { 0 } else { -1 }), ..Default::default() });
                }
                let mut tagged = meta.tagged;
                if ui.checkbox(&mut tagged, "Tag (T)").changed() {
                    action = Some(Change { tagged: Some(tagged), ..Default::default() });
                }
            });
            ui.add_space(4.0);
            ui.label(egui::RichText::new("ETICHETTA").small().color(theme::TEXT_DIM()));
            ui.horizontal_wrapped(|ui| {
                for l in Label::ALL {
                    let on = meta.label == Some(l);
                    let text = egui::RichText::new(l.italian()).color(if on { Color32::BLACK } else { theme::TEXT() });
                    let b = egui::Button::new(text).fill(if on { l.color() } else { theme::FIELD() }).stroke(Stroke::new(1.0, l.color()));
                    if ui.add(b).clicked() {
                        action = Some(Change { label: Some(if on { None } else { Some(l) }), ..Default::default() });
                    }
                }
            });
            ui.add_space(10.0);
            if let Some(full) = self.fulls.get(&idx) {
                ui.label(egui::RichText::new("ISTOGRAMMA").small().color(theme::TEXT_DIM()));
                self.histogram_widget(ui, full);
                ui.add_space(8.0);
            }
            ui.label(egui::RichText::new("INFORMAZIONI").small().color(theme::TEXT_DIM()));
            egui::Grid::new("info-grid").max_col_width(ui.available_width() - 90.0).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                if let Some(full) = self.fulls.get(&idx) {
                    let d = paint::oriented_size(full.size, ov(&self.metas, idx, full.orientation));
                    ui.label(egui::RichText::new("Pixel").color(theme::TEXT_DIM()));
                    ui.label(format!("{:.0} × {:.0}", d.x, d.y));
                    ui.end_row();
                    ui.label(egui::RichText::new("Sorgente").color(theme::TEXT_DIM()));
                    ui.label(&full.source);
                    ui.end_row();
                    for (k, v) in &full.exif {
                        ui.label(egui::RichText::new(k).color(theme::TEXT_DIM()));
                        // Exposure values in the monospaced face, as PhotoSplice shows numbers.
                        let numeric = matches!(k.as_str(), "Tempo" | "Diaframma" | "ISO" | "Focale" | "Compensazione" | "Data scatto");
                        ui.label(if numeric { egui::RichText::new(v).monospace() } else { egui::RichText::new(v) });
                        ui.end_row();
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(egui::RichText::new("CARTELLA").small().color(theme::TEXT_DIM()));
            ui.add(egui::Label::new(item.dir.display().to_string()).wrap());
            if let Some(err) = self.failed.get(&idx) {
                ui.add_space(8.0);
                ui.colored_label(Color32::from_rgb(0xE5, 0x48, 0x4D), err);
            }
        });
        if let Some(c) = action {
            self.apply_change(c);
        }
    }

    // ----- grid -------------------------------------------------------------------------------

    fn grid(&mut self, ui: &mut Ui) {
        if self.view.is_empty() {
            self.empty_message(ui);
            return;
        }
        let gap = 8.0;
        let cell = self.prefs.thumb_size;
        let label_h = 34.0;
        let width = ui.available_width();
        let cols = (((width - gap) / (cell + gap)).floor() as usize).max(1);
        self.grid_cols = cols;
        let rows = self.view.len().div_ceil(cols);
        let row_h = cell + label_h + gap;
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if self.scroll_grid {
            self.scroll_grid = false;
            let top = (self.cursor / cols) as f32 * row_h;
            let vh = self.grid_view_h.max(row_h);
            let mut off = self.grid_offset;
            if top < off {
                off = top;
            } else if top + row_h > off + vh {
                off = top + row_h - vh;
            }
            area = area.vertical_scroll_offset(off);
        }
        let left_pad = ((width - cols as f32 * (cell + gap) + gap) / 2.0).max(gap / 2.0);
        let mut visible = HashSet::new();
        let mut clicked: Option<(usize, bool)> = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let out = area.show_rows(ui, row_h, rows, |ui, range| {
            // Prefetch a couple of rows beyond the visible ones.
            let pre_end = (range.end + 2).min(rows);
            for r in range.start..pre_end {
                for c in 0..cols {
                    if let Some(&idx) = self.view.get(r * cols + c) {
                        self.want_thumb(idx);
                    }
                }
            }
            for r in range {
                let (row_rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                for c in 0..cols {
                    let pos = r * cols + c;
                    let Some(&idx) = self.view.get(pos) else { break };
                    visible.insert(idx);
                    let rect = Rect::from_min_size(row_rect.min + vec2(left_pad + c as f32 * (cell + gap), gap / 2.0), vec2(cell, cell + label_h));
                    let resp = ui.interact(rect, ui.id().with(("cell", idx)), Sense::click());
                    self.paint_cell(ui, rect, idx, pos == self.cursor, resp.hovered());
                    if resp.double_clicked() {
                        clicked = Some((pos, true));
                    } else if resp.clicked() {
                        clicked = Some((pos, false));
                    }
                }
            }
        });
        self.grid_offset = out.state.offset.y;
        self.grid_view_h = out.inner_rect.height();
        if let Some((pos, double)) = clicked {
            let (cmd, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
            if cmd {
                self.cursor = pos;
                let idx = self.view[pos];
                if !self.selection.remove(&idx) {
                    self.selection.insert(idx);
                }
                self.anchor = Some(pos);
            } else {
                self.move_cursor(pos as isize, shift);
            }
            if double {
                let idx = self.view[pos];
                if let Some(members) = self.stack_members.get(&idx).cloned() {
                    // Open the stack: show its photos side by side.
                    self.stacks = false;
                    self.rebuild_view();
                    self.selection = members.into_iter().take(4).collect();
                    if let Some(p) = self.view.iter().position(|&i| i == idx) {
                        self.cursor = p;
                    }
                    self.mode = Mode::Compare;
                } else {
                    self.mode = Mode::Viewer;
                }
                self.scroll_strip = true;
            }
        }
        self.evict_thumbs(&visible);
    }

    fn paint_cell(&self, ui: &Ui, rect: Rect, idx: usize, is_cursor: bool, hovered: bool) {
        let p = ui.painter();
        let selected = self.selection.contains(&idx);
        let bg = if selected {
            theme::CELL_SELECTED()
        } else if hovered {
            theme::FIELD().gamma_multiply(1.4)
        } else {
            theme::CELL()
        };
        p.rect_filled(rect, CornerRadius::same(6), bg);
        if is_cursor {
            p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(2.0, theme::ACCENT()), StrokeKind::Inside);
        }
        let side = rect.width();
        let img_area = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(side - 12.0, side - 12.0));
        let item = &self.items[idx];
        if let Some(t) = self.thumbs.get(&idx) {
            let r = paint::fit_rect(img_area, paint::oriented_size(t.size, ov(&self.metas, idx, t.orientation)));
            paint::image(p, t.tex.id(), r, ov(&self.metas, idx, t.orientation), Color32::WHITE);
        } else if self.failed.contains_key(&idx) {
            p.text(img_area.center(), Align2::CENTER_CENTER, "Non leggibile", FontId::proportional(11.0), theme::TEXT_DIM());
        } else {
            p.rect_filled(img_area.shrink(side * 0.18), CornerRadius::same(4), theme::FIELD());
        }
        if let Some(m) = self.stack_members.get(&idx) {
            let badge = Rect::from_min_size(pos2(img_area.right() - 34.0, img_area.top() + 4.0), vec2(30.0, 15.0));
            p.rect_filled(badge, CornerRadius::same(3), theme::ACCENT());
            p.text(badge.center(), Align2::CENTER_CENTER, format!("×{}", m.len()), FontId::proportional(10.0), Color32::WHITE);
        }
        if item.other.as_deref().is_some_and(catalog::is_video) {
            let badge = Rect::from_min_size(img_area.min + vec2(4.0, 4.0), vec2(40.0, 15.0));
            p.rect_filled(badge, CornerRadius::same(3), Color32::from_black_alpha(160));
            p.text(badge.center(), Align2::CENTER_CENTER, "VIDEO", FontId::proportional(9.5), Color32::WHITE);
        }
        if item.raw.is_some() && item.jpeg.is_some() {
            let badge = Rect::from_min_size(img_area.min + vec2(4.0, 4.0), vec2(56.0, 15.0));
            p.rect_filled(badge, CornerRadius::same(3), Color32::from_black_alpha(160));
            p.text(badge.center(), Align2::CENTER_CENTER, "RAW+JPG", FontId::proportional(9.5), Color32::WHITE);
        }
        let meta = self.metas.get(&idx).copied().unwrap_or_default();
        let text_y = img_area.bottom() + 4.0;
        paint::text_clipped(p, pos2(rect.center().x, text_y), &item.name, 11.0, theme::TEXT(), side - 12.0, true);
        let row_y = text_y + 21.0;
        if meta.rating < 0 {
            p.text(pos2(rect.left() + 8.0, row_y), Align2::LEFT_CENTER, "Scartata", FontId::proportional(10.5), Color32::from_rgb(0xE5, 0x48, 0x4D));
        } else if meta.rating > 0 {
            paint::stars(p, pos2(rect.left() + 8.0, row_y), 4.5, meta.rating, theme::STAR(), theme::TEXT_DIM(), false);
        }
        if let Some(l) = meta.label {
            p.circle_filled(pos2(rect.right() - 12.0, row_y), 5.0, l.color());
        }
        if meta.tagged {
            let r = Rect::from_center_size(pos2(rect.right() - 28.0, row_y), vec2(9.0, 9.0));
            p.rect_filled(r, CornerRadius::same(2), theme::ACCENT());
            p.line_segment([r.left_center() + vec2(1.5, 0.0), r.center_bottom() + vec2(0.0, -2.0)], Stroke::new(1.5, Color32::WHITE));
            p.line_segment([r.center_bottom() + vec2(0.0, -2.0), r.right_top() + vec2(-1.5, 2.0)], Stroke::new(1.5, Color32::WHITE));
        }
    }

    fn empty_message(&mut self, ui: &mut Ui) {
        let msg = if self.folder.is_none() {
            "Apri una cartella (Cmd/Ctrl+O) o trascinala qui"
        } else if self.items.is_empty() {
            "Nessuna immagine in questa cartella"
        } else {
            "Nessuna foto corrisponde al filtro"
        };
        let rect = ui.max_rect();
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, msg, FontId::proportional(15.0), theme::TEXT_DIM());
        if self.folder.is_none() {
            let b = Rect::from_center_size(rect.center() + vec2(0.0, 40.0), vec2(170.0, 30.0));
            if ui.put(b, egui::Button::new("Apri cartella…")).clicked() {
                self.pick_folder();
            }
        }
    }

    // ----- viewer -----------------------------------------------------------------------------

    fn viewer(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let Some(idx) = self.current() else {
            self.empty_message(ui);
            return;
        };
        if self.shown_item != Some(idx) {
            self.shown_item = Some(idx);
            if matches!(self.zoom, Zoom::Fit) {
                self.pan = Vec2::ZERO;
            }
        }
        let ppp = ui.ctx().pixels_per_point();
        let painter = ui.painter_at(rect);
        if let Some(full) = self.fulls.get(&idx) {
            let disp = paint::oriented_size(full.size, ov(&self.metas, idx, full.orientation));
            let fit = (rect.width() / disp.x).min(rect.height() / disp.y).min(1.0 / ppp);
            let mut scale = match self.zoom {
                Zoom::Fit => fit,
                Zoom::Scale(s) => s,
            };
            let pointer = resp.hover_pos().unwrap_or(rect.center());
            let mut new_scale = scale;
            if resp.hovered() {
                let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                new_scale *= pinch * (scroll / 400.0).exp();
            }
            if resp.double_clicked() {
                if self.items[idx].other.as_deref().is_some_and(catalog::is_video) {
                    // A video plays in the system player.
                    metaui::open_in_os(self.items[idx].display());
                } else {
                    new_scale = if matches!(self.zoom, Zoom::Fit) { 1.0 / ppp } else { fit };
                }
            }
            new_scale = new_scale.clamp(fit.min(0.02), 16.0 / ppp);
            if (new_scale - scale).abs() > f32::EPSILON {
                let center = rect.center() + self.pan;
                let new_center = pointer - (pointer - center) * (new_scale / scale);
                self.pan = new_center - rect.center();
                scale = new_scale;
                self.zoom = if (scale - fit).abs() < 1e-5 { Zoom::Fit } else { Zoom::Scale(scale) };
            }
            if resp.dragged() {
                self.pan += resp.drag_delta();
            }
            let size = disp * scale;
            let max = ((size - rect.size()) / 2.0).max(Vec2::ZERO);
            self.pan = self.pan.clamp(-max, max);
            if matches!(self.zoom, Zoom::Fit) {
                self.pan = Vec2::ZERO;
            }
            self.shown_scale = scale;
            let img_rect = Rect::from_center_size(rect.center() + self.pan, size);
            self.draw_full(&painter, idx, full, img_rect, ppp);
            if self.loupe
                && let Some(p) = resp.hover_pos()
            {
                self.loupe(&painter, idx, full, img_rect, p, ppp);
            }
        } else if let Some(t) = self.thumbs.get(&idx) {
            let r = paint::fit_rect(rect.shrink(16.0), paint::oriented_size(t.size, ov(&self.metas, idx, t.orientation)));
            paint::image(&painter, t.tex.id(), r, ov(&self.metas, idx, t.orientation), Color32::WHITE);
        } else if let Some(err) = self.failed.get(&idx) {
            painter.text(rect.center(), Align2::CENTER_CENTER, err, FontId::proportional(14.0), theme::TEXT_DIM());
        }
        if !self.fulls.contains_key(&idx) && !self.failed.contains_key(&idx) {
            egui::Spinner::new().size(22.0).paint_at(ui, Rect::from_center_size(rect.right_top() + vec2(-24.0, 24.0), Vec2::splat(22.0)));
        }
        self.osd(&painter, rect, idx);
    }

    /// On-screen overlay: name, position, rating, label.
    fn osd(&self, painter: &egui::Painter, rect: Rect, idx: usize) {
        if self.prefs.osd_level == 0 {
            return;
        }
        let meta = self.metas.get(&idx).copied().unwrap_or_default();
        let text = self.osd_text(idx);
        let galley = painter.layout_no_wrap(text, theme::medium(12.5), Color32::WHITE);
        let w = galley.size().x + 100.0;
        let bg = Rect::from_min_size(rect.left_top() + vec2(12.0, 12.0), vec2(w, 26.0));
        painter.rect_filled(bg, CornerRadius::same(6), Color32::from_black_alpha(150));
        painter.galley(pos2(bg.left() + 10.0, bg.center().y - galley.size().y / 2.0), galley.clone(), Color32::WHITE);
        let sx = bg.left() + 18.0 + galley.size().x;
        if meta.rating < 0 {
            painter.text(pos2(sx, bg.center().y), Align2::LEFT_CENTER, "Scartata", FontId::proportional(11.0), Color32::from_rgb(0xE5, 0x48, 0x4D));
        } else {
            paint::stars(painter, pos2(sx, bg.center().y), 5.0, meta.rating, theme::STAR(), Color32::from_white_alpha(70), true);
        }
        if let Some(l) = meta.label {
            painter.circle_filled(pos2(bg.right() - 10.0, bg.center().y), 5.0, l.color());
        }
    }

    fn filmstrip(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        let cell = (h - 10.0).max(40.0);
        let mut clicked = None;
        let scroll_now = std::mem::take(&mut self.scroll_strip);
        ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for pos in 0..self.view.len() {
                    let idx = self.view[pos];
                    let (rect, resp) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                    if scroll_now && pos == self.cursor {
                        ui.scroll_to_rect(rect, Some(Align::Center));
                    }
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    self.want_thumb(idx);
                    let p = ui.painter();
                    let selected = self.selection.contains(&idx);
                    p.rect_filled(rect, CornerRadius::same(4), if selected { theme::CELL_SELECTED() } else { theme::CELL() });
                    if let Some(t) = self.thumbs.get(&idx) {
                        let r = paint::fit_rect(rect.shrink(3.0), paint::oriented_size(t.size, ov(&self.metas, idx, t.orientation)));
                        paint::image(p, t.tex.id(), r, ov(&self.metas, idx, t.orientation), Color32::WHITE);
                    }
                    if let Some(l) = self.metas.get(&idx).and_then(|m| m.label) {
                        p.circle_filled(rect.right_bottom() + vec2(-7.0, -7.0), 4.0, l.color());
                    }
                    if pos == self.cursor {
                        p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(2.0, theme::ACCENT()), StrokeKind::Inside);
                    }
                    if resp.clicked() {
                        clicked = Some(pos);
                    }
                }
            });
        });
        if let Some(pos) = clicked {
            let shift = ui.input(|i| i.modifiers.shift);
            self.move_cursor(pos as isize, shift);
            self.scroll_strip = false;
        }
    }
}

impl App {
    fn start_update_check(&mut self) {
        let url = self.prefs.update_url.trim().to_string();
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.update_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::update::check(&url));
            ctx.request_repaint();
        });
    }

    fn poll_update(&mut self) {
        if let Some(rx) = &self.update_rx
            && let Ok(r) = rx.try_recv()
        {
            self.update_rx = None;
            match r {
                Ok(Some(rel)) => {
                    self.status = format!("Disponibile Lucida {} (Vista › Informazioni)", rel.version);
                    self.update_found = Some(rel);
                }
                Ok(None) => self.status = "Lucida è aggiornato".into(),
                Err(e) => log::warn!("controllo aggiornamenti: {e}"),
            }
        }
    }

    /// Picks the profile of the display the window is on and re-renders when it changes.
    fn sync_display(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.display_rx
            && let Ok(r) = rx.try_recv()
        {
            match r {
                Ok(d) => self.displays = d,
                Err(e) => log::warn!("profili monitor: {e}"),
            }
            self.display_rx = None;
        }
        let rect = ctx.input(|i| i.viewport().outer_rect).map(|r| [f64::from(r.min.x), f64::from(r.min.y), f64::from(r.width()), f64::from(r.height())]);
        let chosen = rect.and_then(|r| crate::display::display_for(&self.displays, r)).filter(|_| self.prefs.monitor_color);
        let key = chosen.map(|d| (d.id, d.icc.as_ref().map_or(0, |b| xxhash_rust::xxh3::xxh3_64(b))));
        if key != self.display_now {
            self.display_now = key;
            crate::decode::set_display_profile(chosen.and_then(|d| d.icc.as_deref().map(|v| v.as_slice())));
            // Everything on screen was converted for the previous display.
            self.developed.clear();
            self.thumbs.clear();
            self.thumb_req.clear();
            self.fulls.clear();
            self.full_req.clear();
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Informazioni su Lucida").open(&mut open).collapsible(false).default_width(440.0).show(ctx, |ui| {
            ui.heading(format!("Lucida {}", env!("CARGO_PKG_VERSION")));
            ui.label("Visualizzatore, selezione e metadati per JPEG e RAW. Interamente in Rust.");
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Licenza: MIT OR Apache-2.0").strong());
            ui.label("Contiene codice di PhotoSplice (decoder RAW, gestione colore, codec) — MIT OR Apache-2.0.");
            ui.label("Funzioni ispirate a Geeqie (GPL-2.0; nessun codice copiato), Photo Mechanic e Adobe Bridge.");
            ui.label("Mappe © OpenStreetMap contributors (ODbL). Geocodifica: Nominatim.");
            ui.label("Elenco completo delle librerie: THIRD-PARTY-NOTICES.md.");
            ui.add_space(6.0);
            if let Some(d) = self.display_now.and_then(|(id, _)| self.displays.iter().find(|d| d.id == id)) {
                ui.label(egui::RichText::new(format!("Schermo: {} · profilo {}", d.name, d.profile_name.as_deref().unwrap_or("sconosciuto"))).small().color(theme::TEXT_DIM()));
            } else {
                ui.label(egui::RichText::new("Schermo: profilo sRGB (gestione colore del monitor non attiva)").small().color(theme::TEXT_DIM()));
            }
            ui.separator();
            ui.checkbox(&mut self.prefs.check_updates, "Controlla gli aggiornamenti all'avvio");
            ui.horizontal(|ui| {
                ui.label("Indirizzo");
                ui.add(egui::TextEdit::singleline(&mut self.prefs.update_url).hint_text("https://…/latest.json").desired_width(260.0));
                if ui.add_enabled(!self.prefs.update_url.trim().is_empty() && self.update_rx.is_none(), egui::Button::new("Controlla ora")).clicked() {
                    self.start_update_check();
                }
            });
            if let Some(r) = &self.update_found {
                ui.label(egui::RichText::new(format!("Nuova versione {}: {}", r.version, r.notes)).color(theme::ACCENT()));
                if ui.button("Scarica").clicked() {
                    let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" }).arg(&r.url).spawn();
                }
            }
            let mode = if crate::paths::is_portable() { "portabile" } else { "standard" };
            ui.label(egui::RichText::new(format!("Modalità {mode} · impostazioni in {}", crate::paths::config_dir().map(|d| d.display().to_string()).unwrap_or_default())).small().color(theme::TEXT_DIM()));
        });
        if !open {
            self.about_open = false;
        }
    }
}

/// Orientation to display: the user's (XMP) when set, else the file's.
fn ov(metas: &HashMap<usize, Meta>, idx: usize, file: u8) -> u8 {
    metas.get(&idx).and_then(|m| m.orientation).unwrap_or(file)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.handle_drop(&ctx);
        self.handle_keys(&ctx);
        self.request_fulls();
        self.sync_meta_editor();
        self.templates_window(&ctx);
        self.file_windows(&ctx);
        self.slideshow_tick(&ctx);
        self.poll_index();
        self.search_window(&ctx);
        self.dupes_window(&ctx);
        self.geo_windows(&ctx);
        self.output_window(&ctx);
        self.poll_remote(&ctx);
        self.palette_window(&ctx);
        self.scripts_window(&ctx);
        self.hot_folder_tick(&ctx);
        self.about_window(&ctx);
        self.poll_update();
        self.shortcuts_window(&ctx);
        self.sync_display(&ctx);
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let chrome = !(fullscreen && self.mode != Mode::Grid);
        let bar = |fill: Color32| Frame::new().fill(fill).inner_margin(Margin::symmetric(10, 6));
        if chrome {
            egui::Panel::top("top").frame(bar(theme::CHROME())).show(ui, |ui| self.top_bar(ui));
            egui::Panel::bottom("status").frame(bar(theme::CHROME())).show(ui, |ui| self.status_bar(ui));
            if self.prefs.show_folders {
                egui::Panel::left("folders").resizable(true).default_size(220.0).size_range(150.0..=420.0).frame(bar(theme::PANEL())).show(ui, |ui| self.left_panel(ui));
            }
            if self.prefs.show_info {
                egui::Panel::right("info").resizable(true).default_size(280.0).size_range(200.0..=480.0).frame(bar(theme::PANEL())).show(ui, |ui| self.right_panel(ui));
            }
            if self.mode != Mode::Grid && !self.view.is_empty() {
                egui::Panel::bottom("filmstrip").exact_size(96.0).frame(bar(theme::PANEL())).show(ui, |ui| self.filmstrip(ui));
            }
        }
        egui::CentralPanel::default().frame(Frame::new().fill(theme::CANVAS()).inner_margin(Margin::same(if self.mode == Mode::Grid { 4 } else { 0 }))).show(ui, |ui| {
            match self.mode {
                Mode::Grid => self.grid(ui),
                Mode::Viewer => self.viewer(ui),
                Mode::Compare => self.compare(ui),
            }
        });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "prefs", &self.prefs);
    }
}

