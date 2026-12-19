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
pub mod layout;
mod views;
mod renameui;
mod exportui;
mod about;
mod filter;
pub mod menu;
mod settings;
mod uploadui;
#[cfg(target_os = "macos")]
pub(crate) mod native_menu;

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
    /// Update check at startup (on by default) and where to look (empty: GitHub).
    check_updates: bool,
    update_url: String,
    /// A release the user chose to skip: no popup for it (a later one asks again).
    skipped_version: String,
    /// Version of the update preferences: 0 for settings saved when the check was off by default.
    update_prefs: u32,
    /// "auto" (system language), "it" or "en".
    language: String,
    /// Favourite folders (Favourites panel, right-click › Add to favourites).
    favorites: Vec<PathBuf>,
    /// Saved export settings (Export window, right-click › Export with).
    export_presets: Vec<crate::output::ExportPreset>,
    /// Panel groups and tabs.
    layout: layout::PanelLayout,
    grid_style: layout::GridStyle,
    /// Subfolders shown as cells in the grid.
    show_dirs: bool,
    /// The workspace last chosen (highlighted in the toolbar).
    workspace_name: String,
    /// Batch rename: the last settings and the saved presets.
    rename_spec: crate::rename::Spec,
    rename_presets: Vec<crate::rename::Preset>,
}

/// Payload of photos dragged from the grid (onto folders, export presets).
#[derive(Clone)]
pub struct PhotoDrag;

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
    fn id(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::Captured => "captured",
            Sort::Modified => "modified",
            Sort::Rating => "rating",
            Sort::Label => "label",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Sort::Name => tx!("Nome", "Name"),
            Sort::Captured => tx!("Data scatto", "Capture date"),
            Sort::Modified => tx!("Data file", "File date"),
            Sort::Rating => tx!("Stelle", "Stars"),
            Sort::Label => tx!("Etichetta", "Label"),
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
            check_updates: true,
            update_url: String::new(),
            skipped_version: String::new(),
            update_prefs: 0,
            language: "auto".into(),
            favorites: Vec::new(),
            export_presets: Vec::new(),
            layout: layout::PanelLayout::default(),
            grid_style: layout::GridStyle::Thumbs,
            show_dirs: true,
            workspace_name: String::new(),
            rename_spec: crate::rename::Spec::default(),
            rename_presets: Vec::new(),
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
    /// A RAW developed at screen detail: the textures hold half of `size`.
    reduced: bool,
    source: String,
    exif: Vec<(String, String)>,
}

impl Full {
    /// 0 the camera preview (or any other source), 1 a RAW developed at screen detail, 2 in full.
    fn rank(&self) -> u8 {
        rank_of(&self.source, self.reduced)
    }
}

fn rank_of(source: &str, reduced: bool) -> u8 {
    match (source.starts_with("RAW sviluppato"), reduced) {
        (false, _) => 0,
        (true, true) => 1,
        (true, false) => 2,
    }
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
    upload: uploadui::UploadUi,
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
    cmp_zoom: f32,
    cmp_pan: Vec2,
    index: Option<std::sync::Arc<crate::index::Index>>,
    haystack: HashMap<usize, String>,
    /// Index entries of the shown items (camera, lens, keywords… for the Filter panel).
    entries: HashMap<usize, crate::index::Entry>,
    facets: filter::Facets,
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
    settings_open: bool,
    /// A Control-click turned into a right click is in progress (macOS).
    ctrl_click: bool,
    renameui: renameui::RenameUi,
    exportui: exportui::ExportUi,
    nav: layout::NavUi,
    /// Menu choices from the native bar, run at the start of the next frame.
    menu_queue: Vec<String>,
    #[cfg(target_os = "macos")]
    native: Option<native_menu::NativeMenu>,
    /// Items whose RAW was (or is being) developed automatically, at screen detail.
    developed: HashSet<usize>,
    /// Items whose RAW was (or is being) developed at full resolution.
    developed_full: HashSet<usize>,
    stacks: bool,
    stack_members: HashMap<usize, Vec<usize>>,
    workspace: workspace::WorkspaceUi,
    update_rx: Option<crossbeam_channel::Receiver<Result<Option<crate::update::Release>, String>>>,
    update_found: Option<crate::update::Release>,
    /// The new-version popup is open.
    update_popup: bool,
    /// The running check was asked for by hand: it reports "up to date" and ignores a skipped version.
    update_manual: bool,
    /// Where to save the next frame captured with the `screenshot` action.
    screenshot_to: Option<PathBuf>,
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
        // The update check used to be off by default with no address: turn it on once, so that
        // everyone is told about new versions (it stays off for whoever turns it off from now on).
        if prefs.update_prefs < 1 {
            prefs.check_updates = true;
            prefs.update_prefs = 1;
        }
        let mut seen = HashSet::new();
        prefs.recent = prefs.recent.into_iter().map(|p| std::fs::canonicalize(&p).unwrap_or(p)).filter(|p| seen.insert(p.clone())).collect();
        // LUCIDA_LANG=en|it overrides the preference for this run only (screenshots, tests).
        let lang = std::env::var("LUCIDA_LANG").unwrap_or_else(|_| prefs.language.clone());
        crate::i18n::set_english(match lang.as_str() {
            "en" => true,
            "it" => false,
            _ => !crate::i18n::system_is_italian(),
        });
        prefs.rename_spec.relocalize();
        theme::install_fonts(&cc.egui_ctx);
        theme::apply_theme(&cc.egui_ctx, prefs.light_theme);
        let (hay_tx, hay_rx) = crossbeam_channel::unbounded();
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            metaui: metaui::MetaUi::new(),
            upload: uploadui::UploadUi::new(&cc.egui_ctx),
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
            cmp_zoom: 1.0,
            cmp_pan: Vec2::ZERO,
            index: search::open_index(),
            haystack: HashMap::new(),
            entries: HashMap::new(),
            facets: filter::Facets::default(),
            hay_tx,
            hay_rx,
            quick: String::new(),
            search: search::SearchUi::default(),
            dupes: dupes::DupesUi::default(),
            map: map::MapUi::new(cc.egui_ctx.clone()),
            output: outputui::OutputUi::default(),
            auto: auto::AutoUi::default(),
            // LUCIDA_NO_REMOTE: headless renders (README screenshots) must not take over the endpoint.
            remote_rx: if std::env::var_os("LUCIDA_NO_REMOTE").is_some() { None } else { crate::remote::serve(cc.egui_ctx.clone()) },
            script_selecting: false,
            about_open: false,
            settings_open: false,
            ctrl_click: false,
            renameui: renameui::RenameUi::default(),
            exportui: exportui::ExportUi::default(),
            nav: layout::NavUi::default(),
            menu_queue: Vec::new(),
            #[cfg(target_os = "macos")]
            native: None,
            developed: HashSet::new(),
            developed_full: HashSet::new(),
            stacks: false,
            stack_members: HashMap::new(),
            workspace: workspace::WorkspaceUi::default(),
            update_rx: None,
            update_found: None,
            update_popup: false,
            update_manual: false,
            screenshot_to: None,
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
        // No network from the tests.
        if app.prefs.check_updates && !cfg!(test) {
            app.start_update_check(false);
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
                self.status = tf!("Impossibile aprire {}: {e}", "Cannot open {}: {e}", dir.display());
                return;
            }
        };
        if !self.nav.navigating
            && let Some(old) = self.folder.clone()
            && old != dir
        {
            self.nav.back.push(old);
            self.nav.forward.clear();
        }
        self.nav.reveal = Some(dir.clone());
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
        self.developed_full.clear();
        self.metaui.invalidate();
        self.haystack.clear();
        self.entries.clear();
        if !self.facets.pinned {
            self.facets.clear();
        }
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
        rating_ok && self.quick_match(idx) && (!self.tag_filter || m.tagged) && self.label_filter.is_none_or(|l| m.label == Some(l)) && self.facets_pass(idx, None)
    }

    fn filter_active(&self) -> bool {
        self.min_rating != 0 || self.label_filter.is_some() || self.tag_filter || !self.quick.trim().is_empty() || self.stacks || self.facets.active()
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
                        Kind::Full | Kind::Develop | Kind::DevelopFull => self.full_req.remove(&idx),
                    };
                    if matches!(kind, Kind::Develop | Kind::DevelopFull) {
                        self.status = tf!("Sviluppo RAW non riuscito: {err}", "RAW development failed: {err}");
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
                self.status = tf!("Errore salvataggio {}: {err}", "Could not save {}: {err}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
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
        self.status = if n > 1 { tf!("{n} foto aggiornate", "{n} photos updated") } else { String::new() };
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
                self.status = tf!("{} {} foto", "{} {} photos", if undo { tx!("Annullato su", "Undone on") } else { tx!("Ripristinato su", "Redone on") }, entry.len());
                if undo { self.redo.push(Action::Meta(entry)) } else { self.undo.push(Action::Meta(entry)) }
                if self.filter_active() {
                    self.rebuild_view();
                }
            }
            Action::Files(done) if undo => {
                let errors = crate::fileops::undo(&done);
                self.status = match errors.first() {
                    Some(e) => tf!("Annullamento incompleto: {e}", "Undo incomplete: {e}"),
                    None => tx!("Operazione sui file annullata", "File operation undone").into(),
                };
                let back = done.moved.first().map(|(from, _)| from.clone());
                self.reload_folder(back);
            }
            Action::Files(_) => self.status = tx!("Le operazioni sui file non si possono ripetere", "File operations cannot be redone").into(),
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
        // A late, lesser result (the screen development after the full one) never replaces a
        // developed RAW.
        if let Some(f) = self.fulls.get(&idx)
            && f.rank() > 0
            && rank_of(&data.source, data.reduced) < f.rank()
        {
            return;
        }
        if data.source.starts_with("RAW sviluppato") && Some(idx) == self.current() {
            self.status = tf!("{} pronto (D)", "{} ready (D)", data.source);
        }
        // Older GPUs take 2048 px textures at most: shrink what does not fit, drop the full size.
        let max = ctx.input(|i| i.max_texture_side).max(512);
        let screen = ctx.load_texture(format!("screen-{idx}"), fit_texture(data.screen, max), TextureOptions::LINEAR);
        let full = data.full.filter(|f| f.size[0].max(f.size[1]) <= max).map(|f| ctx.load_texture(format!("full-{idx}"), f, TextureOptions::LINEAR));
        let frames = data.frames.into_iter().enumerate().map(|(n, (f, ms))| (ctx.load_texture(format!("frame{n}-{idx}"), fit_texture(f, max), TextureOptions::LINEAR), ms)).collect();
        let levels = data.levels.into_iter().enumerate().map(|(n, l)| ctx.load_texture(format!("lvl{n}-{idx}"), fit_texture(l, max), TextureOptions::LINEAR)).collect();
        let clip = ctx.load_texture(format!("clip-{idx}"), fit_texture(data.clipping, max), TextureOptions::NEAREST);
        let peak = ctx.load_texture(format!("peak-{idx}"), fit_texture(data.peaking, max), TextureOptions::LINEAR);
        self.fulls.insert(idx, Full { screen, full, levels, frames, clip, peak, hist: data.histogram, orientation: data.orientation, size: data.size, reduced: data.reduced, source: data.source, exif: data.exif });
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
        // data in the background so the photo under the cursor is shown sharp. At screen detail
        // (fast); the full resolution waits for a zoom past it.
        if self.develop_screen(cur) {
            self.status = tx!("Anteprima piccola: sviluppo del RAW in corso…", "Small preview: developing the RAW…").into();
        }
        // Once the current photo is settled, the next and the previous one are developed ahead,
        // so that moving to them shows the developed RAW at once. One at a time: they would
        // share the cores with the current one.
        let settled = self.fulls.get(&cur).is_some_and(|f| f.rank() > 0 || !self.developed.contains(&cur));
        if settled {
            let c = self.cursor as isize;
            for p in [c + 1, c - 1] {
                if let Some(&idx) = usize::try_from(p).ok().and_then(|p| self.view.get(p))
                    && self.develop_screen(idx)
                {
                    break;
                }
            }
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
            // A development dropped from the queue is asked for again when needed.
            self.developed.remove(&d);
            self.developed_full.remove(&d);
        }
        // Push lowest priority first: the worker pops the last one pushed.
        for &idx in order.iter().rev() {
            if !self.fulls.contains_key(&idx) && !self.failed.contains_key(&idx) && self.full_req.insert(idx) {
                self.loader.want(self.epoch, idx, self.items[idx].display().to_path_buf(), Kind::Full);
            }
        }
        // Keep a small window of decoded images around the cursor.
        let window: HashSet<usize> = (c - 3..=c + 4).filter_map(|p| usize::try_from(p).ok()).filter_map(|p| self.view.get(p).copied()).collect();
        let (developed, developed_full) = (&mut self.developed, &mut self.developed_full);
        self.fulls.retain(|k, f| {
            let keep = window.contains(k) || order.contains(k);
            // A developed RAW dropped here is developed again when the cursor comes back; a failed
            // development (the preview stays) is not retried.
            if !keep && f.rank() > 0 {
                developed.remove(k);
                developed_full.remove(k);
            }
            keep
        });
    }

    /// Queues the screen development of `idx` when its embedded preview is too small to view and
    /// it was not asked for yet. Returns whether it was queued.
    fn develop_screen(&mut self, idx: usize) -> bool {
        if let Some(f) = self.fulls.get(&idx)
            && f.source.starts_with("Anteprima incorporata")
            && f.size[0].max(f.size[1]) < 2000
            && let Some(raw) = self.items[idx].raw.clone()
            && self.developed.insert(idx)
        {
            self.loader.want(self.epoch, idx, raw, Kind::Develop);
            return true;
        }
        false
    }

    /// Queues the full-resolution development of `idx` once.
    fn develop_full(&mut self, idx: usize) -> bool {
        let Some(raw) = self.items[idx].raw.clone() else { return false };
        if !self.developed_full.insert(idx) {
            return false;
        }
        // The screen development is not needed any more (and never replaces the full one).
        self.developed.insert(idx);
        self.loader.want(self.epoch, idx, raw, Kind::DevelopFull);
        true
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
        if self.menu_keys(ctx) {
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
            self.focus_pane(layout::Pane::Metadata);
            return;
        }
        if cmd && !shift && pressed(Key::K) {
            self.auto.palette = true;
            return;
        }
        if cmd && shift && pressed(Key::K) {
            self.focus_pane(layout::Pane::Keywords);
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
            self.open_rename();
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
            && self.items[idx].raw.is_some()
            && self.fulls.get(&idx).is_none_or(|f| f.rank() < 2)
        {
            // Develop the sensor data for a real 100 % view (previews can be 1616 px).
            self.developed_full.remove(&idx);
            if self.develop_full(idx) {
                self.full_req.insert(idx);
                self.status = tx!("Sviluppo del RAW in corso…", "Developing the RAW…").into();
            }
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

    /// True when the menus live in the macOS menu bar instead of the window.
    fn native_menu_active(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.native.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    /// Installs the macOS menu bar; call from the creation callback, once `NSApp` exists.
    #[cfg(target_os = "macos")]
    pub fn install_native_menu(&mut self) {
        let model = self.menu_model();
        self.native = native_menu::NativeMenu::install(&model, &self.ctx);
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        if !self.native_menu_active() {
            self.menu_bar(ui);
            ui.add_space(2.0);
        }
        self.toolbar(ui);
        ui.add_space(2.0);
        self.path_bar(ui);
    }

    fn info_panel(&mut self, ui: &mut Ui) {
        let Some(idx) = self.current() else {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(tx!("Nessuna foto selezionata", "No photo selected")).color(theme::TEXT_DIM()));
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
            ui.label(egui::RichText::new(tx!("VALUTAZIONE", "RATING")).small().color(theme::TEXT_DIM()));
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
            let stars = paint::stars(ui.painter(), rect.left_center() + vec2(2.0, 0.0), 8.0, meta.rating.max(0), theme::STAR(), theme::TEXT_DIM(), true);
            if meta.rating < 0 {
                ui.painter().text(pos2(stars[4].right() + 12.0, rect.center().y), Align2::LEFT_CENTER, tx!("Scartata", "Rejected"), FontId::proportional(12.0), Color32::from_rgb(0xE5, 0x48, 0x4D));
            }
            if resp.clicked()
                && let Some(p) = resp.interact_pointer_pos()
                && let Some(n) = stars.iter().position(|r| r.contains(p))
            {
                let n = n as i8 + 1;
                action = Some(Change { rating: Some(if meta.rating == n { 0 } else { n }), ..Default::default() });
            }
            ui.horizontal(|ui| {
                if ui.selectable_label(meta.rating < 0, tx!("Scarta (X)", "Reject (X)")).clicked() {
                    action = Some(Change { rating: Some(if meta.rating < 0 { 0 } else { -1 }), ..Default::default() });
                }
                let mut tagged = meta.tagged;
                if ui.checkbox(&mut tagged, "Tag (T)").changed() {
                    action = Some(Change { tagged: Some(tagged), ..Default::default() });
                }
            });
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tx!("ETICHETTA", "LABEL")).small().color(theme::TEXT_DIM()));
            ui.horizontal_wrapped(|ui| {
                for l in Label::ALL {
                    let on = meta.label == Some(l);
                    let text = egui::RichText::new(l.name()).color(if on { Color32::BLACK } else { theme::TEXT() });
                    let b = egui::Button::new(text).fill(if on { l.color() } else { theme::FIELD() }).stroke(Stroke::new(1.0, l.color()));
                    if ui.add(b).clicked() {
                        action = Some(Change { label: Some(if on { None } else { Some(l) }), ..Default::default() });
                    }
                }
            });
            ui.add_space(10.0);
            if let Some(full) = self.fulls.get(&idx) {
                ui.label(egui::RichText::new(tx!("ISTOGRAMMA", "HISTOGRAM")).small().color(theme::TEXT_DIM()));
                self.histogram_widget(ui, full);
                ui.add_space(8.0);
            }
            ui.label(egui::RichText::new(tx!("INFORMAZIONI", "INFORMATION")).small().color(theme::TEXT_DIM()));
            egui::Grid::new("info-grid").max_col_width(ui.available_width() - 90.0).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                if let Some(full) = self.fulls.get(&idx) {
                    let d = paint::oriented_size(full.size, ov(&self.metas, idx, full.orientation));
                    ui.label(egui::RichText::new("Pixel").color(theme::TEXT_DIM()));
                    ui.label(format!("{:.0} × {:.0}", d.x, d.y));
                    ui.end_row();
                    ui.label(egui::RichText::new(tx!("Sorgente", "Source")).color(theme::TEXT_DIM()));
                    ui.label(crate::i18n::source_label(&full.source));
                    ui.end_row();
                    for (k, v) in &full.exif {
                        ui.label(egui::RichText::new(crate::i18n::exif_label(k)).color(theme::TEXT_DIM()));
                        // Exposure values in the monospaced face, as PhotoSplice shows numbers.
                        let numeric = matches!(k.as_str(), "Tempo" | "Diaframma" | "ISO" | "Focale" | "Compensazione" | "Data scatto");
                        ui.label(if numeric { egui::RichText::new(v).monospace() } else { egui::RichText::new(v) });
                        ui.end_row();
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(egui::RichText::new(tx!("CARTELLA", "FOLDER")).small().color(theme::TEXT_DIM()));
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
        // Right-click in the empty space around the photos; registered first so the cells win.
        let bg = ui.interact(ui.max_rect(), ui.id().with("grid-bg"), Sense::click());
        let has_dirs = self.prefs.show_dirs && self.folder.is_some() && !self.subdirs.is_empty();
        if self.view.is_empty() && !has_dirs {
            self.context_menu(&bg, Self::grid_menu);
            self.empty_message(ui);
            return;
        }
        let gap = 8.0;
        let cell = self.prefs.thumb_size;
        let label_h = 34.0;
        let width = ui.available_width();
        let cols = (((width - gap) / (cell + gap)).floor() as usize).max(1);
        self.grid_cols = cols;
        // Subfolders first, as cells ("Show folders").
        let dirs: Vec<PathBuf> = if self.prefs.show_dirs && self.folder.is_some() { self.subdirs.clone() } else { Vec::new() };
        let nf = dirs.len();
        let rows = (nf + self.view.len()).div_ceil(cols);
        let mut open_dir: Option<PathBuf> = None;
        let row_h = cell + label_h + gap;
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if self.scroll_grid {
            self.scroll_grid = false;
            let top = ((self.cursor + nf) / cols) as f32 * row_h;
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
                    if let Some(&idx) = (r * cols + c).checked_sub(nf).and_then(|p| self.view.get(p)) {
                        self.want_thumb(idx);
                    }
                }
            }
            for r in range {
                let (row_rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                for c in 0..cols {
                    let k = r * cols + c;
                    let rect = Rect::from_min_size(row_rect.min + vec2(left_pad + c as f32 * (cell + gap), gap / 2.0), vec2(cell, cell + label_h));
                    if k < nf {
                        let d = dirs[k].clone();
                        let resp = ui.interact(rect, ui.id().with(("dir", k)), Sense::click());
                        self.paint_folder_cell(ui, rect, &d, resp.hovered());
                        if resp.double_clicked() {
                            open_dir = Some(d.clone());
                        }
                        if resp.dnd_hover_payload::<PhotoDrag>().is_some() {
                            ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Inside);
                        }
                        if resp.dnd_release_payload::<PhotoDrag>().is_some() {
                            // Dropped photos: move (Alt/Option: copy), as in the system file manager.
                            let copy = ui.input(|i| i.modifiers.alt);
                            self.transfer_targets(&d, copy);
                        }
                        let dd = d.clone();
                        self.context_menu(&resp, |a| a.folder_menu(&dd));
                        continue;
                    }
                    let pos = k - nf;
                    let Some(&idx) = self.view.get(pos) else { break };
                    visible.insert(idx);
                    let resp = ui.interact(rect, ui.id().with(("cell", idx)), Sense::click_and_drag());
                    if resp.drag_started() && !self.selection.contains(&idx) {
                        self.cursor = pos;
                        self.selection = [idx].into();
                        self.anchor = Some(pos);
                    }
                    resp.dnd_set_drag_payload(PhotoDrag);
                    self.paint_cell(ui, rect, idx, pos == self.cursor, resp.hovered());
                    if resp.secondary_clicked() && !self.selection.contains(&idx) {
                        // Right-click on an unselected photo selects it, as in Finder.
                        self.cursor = pos;
                        self.selection = [idx].into();
                        self.anchor = Some(pos);
                    }
                    self.context_menu(&resp, Self::photo_menu);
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
        self.context_menu(&bg, Self::grid_menu);
        if let Some(d) = open_dir {
            self.open_folder(d, None);
            return;
        }
        if let Some((pos, double)) = clicked {
            self.click_photo(ui, pos, double);
        }
        self.evict_thumbs(&visible);
    }

    /// Click on the photo at `pos` of the view: select (Cmd toggles, Shift extends); double-click
    /// opens it, or opens the stack side by side.
    pub(super) fn click_photo(&mut self, ui: &Ui, pos: usize, double: bool) {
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
            p.text(img_area.center(), Align2::CENTER_CENTER, tx!("Non leggibile", "Unreadable"), FontId::proportional(11.0), theme::TEXT_DIM());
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
        if self.upload.sent.contains_key(item.display()) {
            // Sent to a server: a small arrow in the bottom corner (the tooltip-free hint; the
            // Filter panel and the Info tab say where).
            let c = pos2(img_area.right() - 10.0, img_area.bottom() - 10.0);
            p.circle_filled(c, 8.0, theme::ACCENT());
            p.text(c, Align2::CENTER_CENTER, "↑", FontId::proportional(11.0), Color32::WHITE);
        }
        let meta = self.metas.get(&idx).copied().unwrap_or_default();
        let text_y = img_area.bottom() + 4.0;
        paint::text_clipped(p, pos2(rect.center().x, text_y), &item.name, 11.0, theme::TEXT(), side - 12.0, true);
        let row_y = text_y + 21.0;
        if meta.rating < 0 {
            p.text(pos2(rect.left() + 8.0, row_y), Align2::LEFT_CENTER, tx!("Scartata", "Rejected"), FontId::proportional(10.5), Color32::from_rgb(0xE5, 0x48, 0x4D));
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
            tx!("Apri una cartella (Cmd/Ctrl+O) o trascinala qui", "Open a folder (Cmd/Ctrl+O) or drop it here")
        } else if self.items.is_empty() {
            tx!("Nessuna immagine in questa cartella", "No images in this folder")
        } else {
            tx!("Nessuna foto corrisponde al filtro", "No photo matches the filter")
        };
        let rect = ui.max_rect();
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, msg, FontId::proportional(15.0), theme::TEXT_DIM());
        if self.folder.is_none() {
            let b = Rect::from_center_size(rect.center() + vec2(0.0, 40.0), vec2(170.0, 30.0));
            if ui.put(b, egui::Button::new(tx!("Apri cartella…", "Open folder…"))).clicked() {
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
        self.context_menu(&resp, Self::photo_menu);
        if self.shown_item != Some(idx) {
            self.shown_item = Some(idx);
            if matches!(self.zoom, Zoom::Fit) {
                self.pan = Vec2::ZERO;
            }
        }
        let ppp = ui.ctx().pixels_per_point();
        let painter = ui.painter_at(rect);
        let mut pending_full = false;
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
            // Zoomed past the half-resolution development (or the loupe on it): develop in full.
            if full.reduced && (scale * ppp > 0.55 || self.loupe) {
                pending_full = true;
            }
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
        if pending_full && self.develop_full(idx) {
            self.status = tx!("Ingrandimento: sviluppo del RAW a piena risoluzione…", "Zoomed in: developing the RAW at full resolution…").into();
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
            painter.text(pos2(sx, bg.center().y), Align2::LEFT_CENTER, tx!("Scartata", "Rejected"), FontId::proportional(11.0), Color32::from_rgb(0xE5, 0x48, 0x4D));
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
                    if resp.secondary_clicked() && !self.selection.contains(&idx) {
                        self.cursor = pos;
                        self.selection = [idx].into();
                    }
                    self.context_menu(&resp, Self::photo_menu);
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

/// Release notes (GitHub Markdown) as plain text: headings and list markers dropped.
fn release_notes(md: &str) -> String {
    md.lines()
        .map(|l| {
            let t = l.trim_end();
            let t = t.trim_start_matches('#').trim_start();
            match t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                Some(item) => format!("• {item}"),
                None => t.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

impl App {
    fn start_update_check(&mut self, manual: bool) {
        self.update_manual = manual;
        let url = self.prefs.update_url.trim().to_string();
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.update_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::update::check(&url));
            ctx.request_repaint();
        });
    }

    /// Runs a palette action (used by headless renders).
    #[cfg(test)]
    pub fn act(&mut self, cmd: &str) {
        let ctx = self.ctx.clone();
        let _ = self.run_action(cmd, &ctx);
    }

    /// Saves a frame requested by the `screenshot <path>` action.
    fn save_screenshot(&mut self, ctx: &egui::Context) {
        if self.screenshot_to.is_none() {
            return;
        }
        ctx.request_repaint();
        let img = ctx.input(|i| i.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        }));
        if let (Some(img), Some(path)) = (img, self.screenshot_to.take()) {
            let [w, h] = img.size;
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                let _ = buf.save(&path);
            }
        }
    }

    fn poll_update(&mut self) {
        if let Some(rx) = &self.update_rx
            && let Ok(r) = rx.try_recv()
        {
            self.update_rx = None;
            match r {
                Ok(Some(rel)) => {
                    self.status = tf!("Disponibile Lucida {} (Vista › Informazioni)", "Lucida {} is available (View › About)", rel.number());
                    self.update_popup = self.update_manual || rel.number() != self.prefs.skipped_version;
                    self.update_found = Some(rel);
                }
                Ok(None) if self.update_manual => self.status = tx!("Lucida è aggiornato", "Lucida is up to date").into(),
                Ok(None) => {}
                Err(e) if self.update_manual => self.status = tf!("Controllo aggiornamenti non riuscito: {e}", "Update check failed: {e}"),
                Err(e) => log::warn!("controllo aggiornamenti: {e}"),
            }
        }
    }

    /// "A new version is available": download, remind me later (next start) or skip this version.
    fn update_window(&mut self, ctx: &egui::Context) {
        if !self.update_popup {
            return;
        }
        let Some(rel) = self.update_found.clone() else {
            self.update_popup = false;
            return;
        };
        enum Choice {
            Download,
            Later,
            Skip,
        }
        let mut choice = None;
        egui::Window::new(tx!("Aggiornamento disponibile", "Update available"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(440.0)
            .show(ctx, |ui| {
                ui.heading(tf!("È disponibile Lucida {}", "Lucida {} is available", rel.number()));
                ui.label(egui::RichText::new(tf!("Hai la versione {}.", "You have version {}.", env!("CARGO_PKG_VERSION"))).color(theme::TEXT_DIM()));
                let notes = release_notes(&rel.notes);
                if !notes.is_empty() {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        ui.label(notes);
                    });
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(egui::RichText::new(tx!("Scarica", "Download")).strong()).fill(theme::ACCENT())).clicked() {
                        choice = Some(Choice::Download);
                    }
                    if ui.button(tx!("Ricordamelo più tardi", "Remind me later")).clicked() {
                        choice = Some(Choice::Later);
                    }
                    if ui.button(tx!("Salta questa versione", "Skip this version")).clicked() {
                        choice = Some(Choice::Skip);
                    }
                });
            });
        match choice {
            Some(Choice::Download) => {
                metaui::open_in_os(std::path::Path::new(rel.download_url()));
                self.update_popup = false;
            }
            // Asked again at the next start.
            Some(Choice::Later) => self.update_popup = false,
            Some(Choice::Skip) => {
                self.prefs.skipped_version = rel.number().to_string();
                self.update_popup = false;
            }
            None => {}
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
        self.developed_full.clear();
            self.thumbs.clear();
            self.thumb_req.clear();
            self.fulls.clear();
            self.full_req.clear();
        }
    }
}

/// Shrinks `img` by averaging blocks of pixels until its longest side fits `max`.
fn fit_texture(img: egui::ColorImage, max: usize) -> egui::ColorImage {
    let [w, h] = img.size;
    if w.max(h) <= max {
        return img;
    }
    let k = w.max(h).div_ceil(max);
    let (nw, nh) = (w.div_ceil(k), h.div_ceil(k));
    let mut px = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for yy in y * k..((y + 1) * k).min(h) {
                for xx in x * k..((x + 1) * k).min(w) {
                    let c = img.pixels[yy * w + xx].to_array();
                    for i in 0..4 {
                        acc[i] += u32::from(c[i]);
                    }
                    n += 1;
                }
            }
            let a = acc.map(|v| (v / n.max(1)) as u8);
            px.push(egui::Color32::from_rgba_premultiplied(a[0], a[1], a[2], a[3]));
        }
    }
    egui::ColorImage { size: [nw, nh], pixels: px, source_size: egui::vec2(nw as f32, nh as f32) }
}

/// Orientation to display: the user's (XMP) when set, else the file's.
fn ov(metas: &HashMap<usize, Meta>, idx: usize, file: u8) -> u8 {
    metas.get(&idx).and_then(|m| m.orientation).unwrap_or(file)
}

impl eframe::App for App {
    /// Native menu clicks arrive here, before the frame: inside a text field the editing keys
    /// (select all, undo, redo) go back to the field, everything else runs as a menu command.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // macOS: Control-click is a right click (context menus), as in every Mac app.
        if cfg!(target_os = "macos") {
            ctrl_click_as_secondary(&mut raw.events, &mut self.ctrl_click);
        }
        #[cfg(target_os = "macos")]
        if let Some(n) = &self.native {
            let typing = ctx.egui_wants_keyboard_input();
            for id in n.take_events() {
                if typing && menu::TEXT_KEYS.contains(&id.as_str()) {
                    let (key, shift) = match id.as_str() {
                        "select.all" => (Key::A, false),
                        "undo" => (Key::Z, false),
                        _ => (Key::Z, true),
                    };
                    let modifiers = egui::Modifiers { command: true, mac_cmd: true, shift, ..Default::default() };
                    raw.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers });
                    raw.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers });
                } else {
                    self.menu_queue.push(id);
                }
            }
        }
        let _ = (ctx, raw);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        crate::renderer::frame();
        let ctx = ui.ctx().clone();
        for id in std::mem::take(&mut self.menu_queue) {
            self.menu_run(&id);
        }
        self.poll(&ctx);
        self.handle_drop(&ctx);
        self.handle_keys(&ctx);
        self.request_fulls();
        self.sync_meta_editor();
        self.templates_window(&ctx);
        self.xmp_import_window(&ctx);
        self.upload_tick();
        self.upload_windows(&ctx);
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
        self.settings_window(&ctx);
        self.poll_update();
        self.update_window(&ctx);
        self.save_screenshot(&ctx);
        self.shortcuts_window(&ctx);
        self.sync_display(&ctx);
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let chrome = !(fullscreen && self.mode != Mode::Grid);
        let bar = |fill: Color32| Frame::new().fill(fill).inner_margin(Margin::symmetric(10, 6));
        if chrome {
            egui::Panel::top("top").frame(bar(theme::CHROME())).show(ui, |ui| self.top_bar(ui));
            egui::Panel::bottom("status").frame(bar(theme::CHROME())).show(ui, |ui| self.status_bar(ui));
            self.side_panels(ui);
            if self.mode != Mode::Grid && !self.view.is_empty() {
                egui::Panel::bottom("filmstrip").exact_size(96.0).frame(bar(theme::PANEL())).show(ui, |ui| self.filmstrip(ui));
            }
        }
        egui::CentralPanel::default().frame(Frame::new().fill(theme::CANVAS()).inner_margin(Margin::same(if self.mode == Mode::Grid { 4 } else { 0 }))).show(ui, |ui| {
            match self.mode {
                Mode::Grid => match self.prefs.grid_style {
                    layout::GridStyle::Thumbs => self.grid(ui),
                    style => self.list_view(ui, style),
                },
                Mode::Viewer => self.viewer(ui),
                Mode::Compare => self.compare(ui),
            }
        });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "prefs", &self.prefs);
    }

    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Reflect this frame's changes (selection, mode, toggles) in the macOS menu bar.
        #[cfg(target_os = "macos")]
        if self.native.is_some() {
            let model = self.menu_model();
            if let Some(n) = self.native.as_mut() {
                n.sync(&model);
            }
        }
    }
}


/// Turns primary-button presses made with Control (and not Command) into secondary presses, and the
/// matching release too even if Control was let go first.
fn ctrl_click_as_secondary(events: &mut [egui::Event], active: &mut bool) {
    for e in events {
        if let egui::Event::PointerButton { button, pressed, modifiers, .. } = e
            && *button == egui::PointerButton::Primary
        {
            if *pressed && modifiers.ctrl && !modifiers.mac_cmd {
                *active = true;
            }
            if *active {
                *button = egui::PointerButton::Secondary;
                if !*pressed {
                    *active = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod ctrl_click_tests {
    #[test]
    fn control_click_becomes_right_click() {
        let ev = |pressed, ctrl| egui::Event::PointerButton { pos: egui::pos2(1.0, 1.0), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers { ctrl, ..Default::default() } };
        let mut active = false;
        let mut events = vec![ev(true, true), ev(false, false), ev(true, false)];
        super::ctrl_click_as_secondary(&mut events, &mut active);
        let buttons: Vec<_> = events.iter().map(|e| if let egui::Event::PointerButton { button, .. } = e { *button } else { unreachable!() }).collect();
        assert_eq!(buttons, [egui::PointerButton::Secondary, egui::PointerButton::Secondary, egui::PointerButton::Primary]);
    }
}
