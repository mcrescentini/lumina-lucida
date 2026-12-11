//! Bridge-style layout: four tabbed panel groups (left top/bottom, right top/bottom) around the
//! content, a toolbar with history and workspaces, a path bar, and a status bar with the
//! thumbnail size and the view styles. Tabs move between groups by dragging; workspaces keep
//! the arrangement.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Align, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::{App, Mode, Sort};
use crate::{paint, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pane {
    Favorites,
    Folders,
    Filter,
    Collections,
    Sort,
    Export,
    Preview,
    Info,
    Metadata,
    Keywords,
    Map,
}

impl Pane {
    pub const ALL: [Pane; 11] = [Pane::Favorites, Pane::Folders, Pane::Filter, Pane::Collections, Pane::Sort, Pane::Export, Pane::Preview, Pane::Info, Pane::Metadata, Pane::Keywords, Pane::Map];

    pub fn title(self) -> &'static str {
        match self {
            Pane::Favorites => tx!("Preferiti", "Favourites"),
            Pane::Folders => tx!("Cartelle", "Folders"),
            Pane::Filter => tx!("Filtro", "Filter"),
            Pane::Collections => tx!("Raccolte", "Collections"),
            Pane::Sort => tx!("Smistamento", "Sort"),
            Pane::Export => tx!("Esporta", "Export"),
            Pane::Preview => tx!("Anteprima", "Preview"),
            Pane::Info => "Info",
            Pane::Metadata => tx!("Metadati", "Metadata"),
            Pane::Keywords => tx!("Parole chiave", "Keywords"),
            Pane::Map => tx!("Mappa", "Map"),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Pane::Favorites => "favorites",
            Pane::Folders => "folders",
            Pane::Filter => "filter",
            Pane::Collections => "collections",
            Pane::Sort => "sort",
            Pane::Export => "export",
            Pane::Preview => "preview",
            Pane::Info => "info",
            Pane::Metadata => "metadata",
            Pane::Keywords => "keywords",
            Pane::Map => "map",
        }
    }

    pub fn from_id(s: &str) -> Option<Pane> {
        Pane::ALL.into_iter().find(|p| p.id() == s)
    }

    /// Where the pane goes when reopened from the Window menu.
    fn home(self) -> usize {
        match self {
            Pane::Favorites | Pane::Folders => 0,
            Pane::Filter | Pane::Collections | Pane::Sort | Pane::Export => 1,
            Pane::Preview | Pane::Info => 2,
            Pane::Metadata | Pane::Keywords | Pane::Map => 3,
        }
    }
}

/// Group 0 left top, 1 left bottom, 2 right top, 3 right bottom.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelLayout {
    pub groups: [Vec<Pane>; 4],
    pub active: [usize; 4],
}

impl Default for PanelLayout {
    /// The "Browse" workspace: folders left, filter below, preview and metadata right.
    fn default() -> Self {
        PanelLayout {
            groups: [vec![Pane::Favorites, Pane::Folders], vec![Pane::Filter, Pane::Collections, Pane::Sort, Pane::Export], vec![Pane::Preview, Pane::Info], vec![Pane::Metadata, Pane::Keywords, Pane::Map]],
            active: [1, 0, 0, 0],
        }
    }
}

impl PanelLayout {
    pub fn of(groups: [Vec<Pane>; 4]) -> Self {
        PanelLayout { groups, active: [0; 4] }
    }

    pub fn contains(&self, p: Pane) -> bool {
        self.groups.iter().any(|g| g.contains(&p))
    }

    fn remove(&mut self, p: Pane) {
        for (g, panes) in self.groups.iter_mut().enumerate() {
            if let Some(i) = panes.iter().position(|&x| x == p) {
                panes.remove(i);
                if self.active[g] >= i && self.active[g] > 0 {
                    self.active[g] -= 1;
                }
            }
        }
    }

    pub fn move_to(&mut self, p: Pane, g: usize) {
        self.remove(p);
        self.groups[g].push(p);
        self.active[g] = self.groups[g].len() - 1;
    }

    /// Shows `p`, adding it to its usual group when it is closed.
    pub fn focus(&mut self, p: Pane) -> usize {
        for (g, panes) in self.groups.iter().enumerate() {
            if let Some(i) = panes.iter().position(|&x| x == p) {
                self.active[g] = i;
                return g;
            }
        }
        let g = p.home();
        self.move_to(p, g);
        g
    }

    pub fn toggle(&mut self, p: Pane) {
        if self.contains(p) {
            self.remove(p);
        } else {
            self.focus(p);
        }
    }

    /// Visible pane of group `g`.
    fn shown(&self, g: usize) -> Option<Pane> {
        let panes = &self.groups[g];
        panes.get(self.active[g].min(panes.len().saturating_sub(1))).copied()
    }

}

/// How the content shows the photos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GridStyle {
    #[default]
    Thumbs,
    Details,
    List,
}

#[derive(Clone)]
struct TabDrag(Pane);

/// Small drawn icons: the bundled fonts have no glyphs for these.
#[derive(Clone, Copy)]
enum Icon {
    Grid,
    Details,
    List,
    Viewer,
    Compare,
}

fn icon_button(ui: &mut Ui, icon: Icon, on: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 20.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, CornerRadius::same(4), theme::ACCENT());
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(4), theme::FIELD());
    }
    let c = if on { Color32::WHITE } else { theme::TEXT() };
    let r = egui::Rect::from_center_size(rect.center(), vec2(14.0, 12.0));
    let stroke = Stroke::new(1.3, c);
    match icon {
        Icon::Grid => {
            for i in 0..3 {
                for j in 0..3 {
                    let cell = egui::Rect::from_min_size(r.min + vec2(i as f32 * 5.0, j as f32 * 4.3), vec2(3.6, 3.0));
                    p.rect_filled(cell, CornerRadius::same(1), c);
                }
            }
        }
        Icon::Details => {
            for j in 0..2 {
                let y = r.top() + j as f32 * 6.5;
                p.rect_filled(egui::Rect::from_min_size(pos2(r.left(), y), vec2(5.0, 5.0)), CornerRadius::same(1), c);
                p.hline(r.left() + 7.0..=r.right(), y + 1.2, stroke);
                p.hline(r.left() + 7.0..=r.right() - 3.0, y + 3.8, stroke);
            }
        }
        Icon::List => {
            for j in 0..4 {
                let y = r.top() + 1.0 + j as f32 * 3.4;
                p.hline(r.left()..=r.right(), y, stroke);
            }
        }
        Icon::Viewer => {
            p.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            p.rect_filled(r.shrink(3.0), CornerRadius::same(1), c);
        }
        Icon::Compare => {
            let (a, b) = r.split_left_right_at_fraction(0.5);
            p.rect_stroke(a.shrink2(vec2(0.8, 0.0)), CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            p.rect_stroke(b.shrink2(vec2(0.8, 0.0)), CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
        }
    }
    resp.on_hover_text(tip)
}

/// State of the navigation (history, folder tree) that is not saved.
#[derive(Default)]
pub struct NavUi {
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    /// Set while a folder is opened from the history, so it is not recorded again.
    pub navigating: bool,
    /// Subfolders read so far, by folder (filled lazily as the tree opens).
    children: HashMap<PathBuf, Vec<PathBuf>>,
    /// Open the tree down to this folder (after it was opened elsewhere).
    pub reveal: Option<PathBuf>,
    path_edit: Option<String>,
}

impl NavUi {
    pub fn forget_children(&mut self) {
        self.children.clear();
    }
}

/// Visible subfolders of `dir`, sorted without case.
pub fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| e.file_type().map(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir())).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
    v
}

/// The volumes under "Computer": macOS `/Volumes` (the startup disk is `/`), Windows drive
/// letters, Linux `/` and removable media.
pub fn volumes() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if cfg!(target_os = "macos") {
        for v in subfolders(Path::new("/Volumes")) {
            let name = v.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let real = std::fs::canonicalize(&v).unwrap_or(v);
            out.push((name, real));
        }
        if !out.iter().any(|(_, p)| p == Path::new("/")) {
            out.insert(0, ("Macintosh HD".into(), PathBuf::from("/")));
        }
        out.sort_by_key(|(_, p)| p != Path::new("/"));
    } else if cfg!(windows) {
        for c in b'A'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", c as char));
            if p.exists() {
                out.push((format!("{}:", c as char), p));
            }
        }
    } else {
        out.push(("/".into(), PathBuf::from("/")));
        let user = std::env::var("USER").unwrap_or_default();
        for base in [format!("/media/{user}"), format!("/run/media/{user}"), "/mnt".into()] {
            for v in subfolders(Path::new(&base)) {
                out.push((v.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), v));
            }
        }
    }
    out
}

/// The path as breadcrumbs: (label, folder), the volume first.
pub fn crumbs(dir: &Path) -> Vec<(String, PathBuf)> {
    let vols = volumes();
    let vol = vols.iter().filter(|(_, v)| dir.starts_with(v)).max_by_key(|(_, v)| v.components().count()).cloned();
    let (mut out, rest) = match vol {
        Some((name, v)) => {
            let rest = dir.strip_prefix(&v).map(Path::to_path_buf).unwrap_or_default();
            (vec![(name, v.clone())], (v, rest))
        }
        None => (Vec::new(), (PathBuf::new(), dir.to_path_buf())),
    };
    let (mut cur, rest) = rest;
    for c in rest.components() {
        cur.push(c);
        let label = c.as_os_str().to_string_lossy().into_owned();
        if label == std::path::MAIN_SEPARATOR_STR {
            continue;
        }
        out.push((label, cur.clone()));
    }
    out
}

/// Icons of places (sidebar, folder tree, path bar), drawn with the painter so that they never
/// depend on the glyphs of a font.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Computer,
    Drive,
    External,
    Home,
    Desktop,
    Pictures,
    Documents,
    Downloads,
    Folder,
    Favorite,
    Recent,
}

impl Place {
    /// The icon of a volume root returned by [`volumes`].
    fn of_volume(p: &Path) -> Place {
        if p == Path::new("/") || (cfg!(windows) && p.to_string_lossy().to_ascii_uppercase().starts_with("C:")) { Place::Drive } else { Place::External }
    }
}

/// Paints `icon` centred in `rect` (about 16×16); folders are filled with `folder`.
pub fn paint_place(p: &egui::Painter, rect: egui::Rect, icon: Place, c: Color32, folder: Color32) {
    use egui::{Pos2, Shape, pos2};
    let r = egui::Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
    let (l, t, w, h) = (r.left(), r.top(), r.width(), r.height());
    let at = |x: f32, y: f32| pos2(l + x * w, t + y * h);
    let s = Stroke::new(1.3, c);
    match icon {
        Place::Folder => {
            let tab = vec![at(0.0, 0.18), at(0.38, 0.18), at(0.48, 0.3), at(1.0, 0.3), at(1.0, 0.88), at(0.0, 0.88)];
            p.add(Shape::convex_polygon(tab, folder.gamma_multiply(0.75), Stroke::NONE));
            p.rect_filled(egui::Rect::from_min_max(at(0.0, 0.38), at(1.0, 0.88)), CornerRadius::same(2), folder);
        }
        Place::Computer => {
            p.rect_stroke(egui::Rect::from_min_max(at(0.02, 0.1), at(0.98, 0.7)), CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.line_segment([at(0.5, 0.7), at(0.5, 0.86)], s);
            p.line_segment([at(0.28, 0.9), at(0.72, 0.9)], s);
        }
        Place::Drive | Place::External => {
            let body = egui::Rect::from_min_max(at(0.0, 0.3), at(1.0, 0.78));
            p.rect_stroke(body, CornerRadius::same(3), s, egui::StrokeKind::Inside);
            p.circle_filled(at(0.8, 0.54), 1.4, c);
            if icon == Place::External {
                // Cable going out of the left side.
                p.line_segment([at(0.0, 0.54), at(-0.08, 0.54)], s);
                p.line_segment([at(0.18, 0.54), at(0.5, 0.54)], s);
            } else {
                p.line_segment([at(0.18, 0.54), at(0.6, 0.54)], s);
            }
        }
        Place::Home => {
            p.add(Shape::line(vec![at(0.0, 0.5), at(0.5, 0.08), at(1.0, 0.5)], s));
            p.add(Shape::line(vec![at(0.16, 0.38), at(0.16, 0.92), at(0.84, 0.92), at(0.84, 0.38)], s));
            p.rect_filled(egui::Rect::from_min_max(at(0.4, 0.6), at(0.6, 0.92)), CornerRadius::ZERO, c);
        }
        Place::Desktop => {
            let scr = egui::Rect::from_min_max(at(0.0, 0.12), at(1.0, 0.82));
            p.rect_stroke(scr, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.rect_filled(egui::Rect::from_min_max(at(0.0, 0.12), at(1.0, 0.26)), CornerRadius::same(1), c);
            p.rect_filled(egui::Rect::from_min_max(at(0.62, 0.38), at(0.82, 0.56)), CornerRadius::same(1), c);
        }
        Place::Pictures => {
            let fr = egui::Rect::from_min_max(at(0.0, 0.12), at(1.0, 0.88));
            p.rect_stroke(fr, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.add(Shape::convex_polygon(vec![at(0.12, 0.8), at(0.42, 0.42), at(0.66, 0.8)], c, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(0.5, 0.8), at(0.7, 0.56), at(0.9, 0.8)], c, Stroke::NONE));
            p.circle_filled(at(0.74, 0.32), 1.6, c);
        }
        Place::Documents => {
            p.add(Shape::line(vec![at(0.18, 0.04), at(0.62, 0.04), at(0.84, 0.26), at(0.84, 0.96), at(0.18, 0.96), at(0.18, 0.04)], s));
            p.add(Shape::line(vec![at(0.62, 0.04), at(0.62, 0.26), at(0.84, 0.26)], s));
            for y in [0.46, 0.62, 0.78] {
                p.line_segment([at(0.32, y), at(0.7, y)], Stroke::new(1.0, c));
            }
        }
        Place::Downloads => {
            p.line_segment([at(0.5, 0.06), at(0.5, 0.66)], s);
            p.add(Shape::line(vec![at(0.24, 0.42), at(0.5, 0.68), at(0.76, 0.42)], s));
            p.line_segment([at(0.1, 0.92), at(0.9, 0.92)], s);
        }
        Place::Favorite => {
            let ctr = r.center();
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
                    let rad = if i % 2 == 0 { 7.0 } else { 3.0 };
                    ctr + vec2(a.cos(), a.sin()) * rad
                })
                .collect();
            p.add(Shape::closed_line(pts, s));
        }
        Place::Recent => {
            p.circle_stroke(r.center(), 6.3, s);
            p.line_segment([r.center(), r.center() + vec2(0.0, -4.0)], s);
            p.line_segment([r.center(), r.center() + vec2(3.0, 1.5)], s);
        }
    }
}

/// A selectable row with a place icon and a label (sidebar, tree, path bar).
pub fn place_row(ui: &mut Ui, icon: Place, label: &str, selected: bool) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_color = if selected { ui.visuals().selection.stroke.color } else { ui.visuals().widgets.inactive.text_color() };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, text_color);
    let pad = vec2(6.0, 3.0);
    let size = vec2(pad.x * 2.0 + 16.0 + 6.0 + galley.size().x, (galley.size().y.max(16.0) + pad.y * 2.0).max(22.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, CornerRadius::same(4), ui.visuals().selection.bg_fill);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(4), theme::FIELD());
        }
        let icon_rect = egui::Rect::from_min_size(egui::pos2(rect.left() + pad.x, rect.center().y - 8.0), vec2(16.0, 16.0));
        let ic = if selected { text_color } else { theme::TEXT_DIM() };
        paint_place(p, icon_rect, icon, ic, if selected { text_color } else { theme::ACCENT() });
        p.galley(egui::pos2(icon_rect.right() + 6.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
    }
    resp
}

/// The icon of a standard folder, or a plain folder.
fn place_of(dir: &Path) -> Place {
    let is = |d: Option<PathBuf>| d.as_deref() == Some(dir);
    if is(dirs::home_dir()) {
        Place::Home
    } else if is(dirs::desktop_dir()) {
        Place::Desktop
    } else if is(dirs::picture_dir()) {
        Place::Pictures
    } else if is(dirs::document_dir()) {
        Place::Documents
    } else if is(dirs::download_dir()) {
        Place::Downloads
    } else {
        Place::Folder
    }
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

impl App {
    pub(super) fn focus_pane(&mut self, p: Pane) {
        let g = self.prefs.layout.focus(p);
        if g < 2 {
            self.prefs.show_folders = true;
        } else {
            self.prefs.show_info = true;
        }
    }


    // ----- side panels ------------------------------------------------------------------------

    pub(super) fn side_panels(&mut self, ui: &mut Ui) {
        let dragging = egui::DragAndDrop::has_payload_of_type::<TabDrag>(ui.ctx());
        let l = &self.prefs.layout;
        let left = self.prefs.show_folders && (dragging || !l.groups[0].is_empty() || !l.groups[1].is_empty());
        let right = self.prefs.show_info && (dragging || !l.groups[2].is_empty() || !l.groups[3].is_empty());
        let frame = Frame::new().fill(theme::PANEL()).inner_margin(Margin::symmetric(8, 6));
        if left {
            egui::Panel::left("left-col").resizable(true).default_size(260.0).size_range(170.0..=460.0).frame(frame).show(ui, |ui| self.column(ui, 0));
        }
        if right {
            egui::Panel::right("right-col").resizable(true).default_size(300.0).size_range(220.0..=560.0).frame(frame).show(ui, |ui| self.column(ui, 2));
        }
    }

    /// One side column: top group `g`, bottom group `g + 1`.
    fn column(&mut self, ui: &mut Ui, g: usize) {
        let dragging = egui::DragAndDrop::has_payload_of_type::<TabDrag>(ui.ctx());
        let top = !self.prefs.layout.groups[g].is_empty() || dragging;
        let bottom = !self.prefs.layout.groups[g + 1].is_empty() || dragging;
        if top && bottom {
            let h = ui.available_height();
            egui::Panel::top(egui::Id::new(("col-top", g))).resizable(true).default_size(h * 0.45).size_range(80.0..=(h - 80.0).max(81.0)).frame(Frame::new().inner_margin(Margin { bottom: 6, ..Default::default() })).show(ui, |ui| self.group(ui, g));
            self.group(ui, g + 1);
        } else if top {
            self.group(ui, g);
        } else {
            self.group(ui, g + 1);
        }
    }

    fn group(&mut self, ui: &mut Ui, g: usize) {
        let area = ui.max_rect();
        let target = ui.interact(area, egui::Id::new(("group", g)), Sense::hover());
        let panes = self.prefs.layout.groups[g].clone();
        if panes.is_empty() {
            ui.centered_and_justified(|ui| ui.label(RichText::new(tx!("Trascina qui un pannello", "Drag a panel here")).small().color(theme::TEXT_DIM())));
        } else {
            let active = self.prefs.layout.active[g].min(panes.len() - 1);
            let mut moved: Option<(Pane, Option<usize>)> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, &p) in panes.iter().enumerate() {
                    let text = RichText::new(p.title()).font(if i == active { theme::semibold(12.5) } else { egui::FontId::proportional(12.5) });
                    let r = ui.selectable_label(i == active, text).interact(Sense::drag());
                    r.dnd_set_drag_payload(TabDrag(p));
                    if r.clicked() {
                        self.prefs.layout.active[g] = i;
                    }
                    r.context_menu(|ui| {
                        for (to, name) in [(0, tx!("Sinistra in alto", "Left top")), (1, tx!("Sinistra in basso", "Left bottom")), (2, tx!("Destra in alto", "Right top")), (3, tx!("Destra in basso", "Right bottom"))] {
                            if to != g && ui.button(tf!("Sposta: {name}", "Move: {name}")).clicked() {
                                moved = Some((p, Some(to)));
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button(tx!("Chiudi pannello", "Close panel")).clicked() {
                            moved = Some((p, None));
                            ui.close();
                        }
                    });
                }
            });
            if let Some((p, to)) = moved {
                match to {
                    Some(to) => self.prefs.layout.move_to(p, to),
                    None => self.prefs.layout.remove(p),
                }
            }
            let y = ui.cursor().top();
            ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, Color32::from_white_alpha(18)));
            ui.add_space(4.0);
            if let Some(p) = self.prefs.layout.shown(g) {
                ui.push_id(("pane", p.id()), |ui| self.pane(ui, p));
            }
        }
        if let Some(hover) = target.dnd_hover_payload::<TabDrag>() {
            let _ = hover;
            ui.painter().rect_stroke(area.shrink(1.0), CornerRadius::same(4), Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Inside);
        }
        if let Some(d) = target.dnd_release_payload::<TabDrag>() {
            self.prefs.layout.move_to(d.0, g);
        }
    }

    fn pane(&mut self, ui: &mut Ui, p: Pane) {
        match p {
            Pane::Favorites => self.favorites_pane(ui),
            Pane::Folders => self.folder_tree(ui),
            Pane::Filter => self.filter_pane(ui),
            Pane::Collections => {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    self.collections_pane(ui);
                    self.saved_searches_panel(ui);
                });
            }
            Pane::Sort => {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.sort_manager(ui));
            }
            Pane::Export => self.export_pane(ui),
            Pane::Preview => self.preview_pane(ui),
            Pane::Info => self.info_panel(ui),
            Pane::Metadata => self.metadata_tab(ui),
            Pane::Keywords => self.keywords_tab(ui),
            Pane::Map => self.map_tab(ui),
        }
    }

    // ----- folders ----------------------------------------------------------------------------

    fn favorites_pane(&mut self, ui: &mut Ui) {
        let mut open = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let home = dirs::home_dir();
            let mut std: Vec<(String, PathBuf)> = Vec::new();
            if let Some(h) = &home {
                std.push((tx!("Inizio", "Home").to_string(), h.clone()));
            }
            for (name, d) in [(tx!("Scrivania", "Desktop"), dirs::desktop_dir()), (tx!("Immagini", "Pictures"), dirs::picture_dir()), (tx!("Documenti", "Documents"), dirs::document_dir()), (tx!("Download", "Downloads"), dirs::download_dir())] {
                if let Some(d) = d.filter(|d| d.is_dir()) {
                    std.push((name.to_string(), d));
                }
            }
            let favs: Vec<(String, PathBuf)> = self.prefs.favorites.iter().map(|f| (name_of(f), f.clone())).collect();
            let n_std = std.len();
            for (i, (name, d)) in std.into_iter().chain(favs).enumerate() {
                let current = self.folder.as_deref() == Some(d.as_path());
                let icon = if i < n_std { place_of(&d) } else { Place::Favorite };
                let r = place_row(ui, icon, &name, current).on_hover_text(d.display().to_string());
                if r.clicked() {
                    open = Some(d.clone());
                }
                self.context_menu(&r, |a| a.folder_menu(&d));
            }
            ui.add_space(6.0);
            if let Some(f) = self.folder.clone()
                && !self.prefs.favorites.contains(&f)
                && ui.small_button(tx!("+ Aggiungi la cartella corrente", "+ Add the current folder")).clicked()
            {
                self.prefs.favorites.push(f);
            }
            if !self.prefs.recent.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(tx!("RECENTI", "RECENT")).small().color(theme::TEXT_DIM()));
                for r in self.prefs.recent.clone().into_iter().take(8) {
                    let current = self.folder.as_ref() == Some(&r);
                    let resp = place_row(ui, Place::Recent, &name_of(&r), current).on_hover_text(r.display().to_string());
                    if resp.clicked() {
                        open = Some(r.clone());
                    }
                    self.context_menu(&resp, |a| a.folder_menu(&r));
                }
            }
        });
        if let Some(d) = open {
            self.open_folder(d, None);
        }
    }

    /// The tree from "Computer" down, read lazily as folders open.
    fn folder_tree(&mut self, ui: &mut Ui) {
        let mut open: Option<PathBuf> = None;
        let reveal = self.nav.reveal.take();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let id = ui.make_persistent_id("tree-computer");
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true)
                .show_header(ui, |ui| {
                    place_row(ui, Place::Computer, tx!("Computer", "Computer"), false);
                })
                .body(|ui| {
                    for (name, v) in volumes() {
                        let icon = Place::of_volume(&v);
                        self.tree_node(ui, &v, &name, icon, reveal.as_deref(), &mut open);
                    }
                    if let Some(h) = dirs::home_dir() {
                        self.tree_node(ui, &h, tx!("Inizio", "Home"), Place::Home, reveal.as_deref(), &mut open);
                    }
                });
        });
        if let Some(d) = open {
            self.open_folder(d, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_node(&mut self, ui: &mut Ui, dir: &Path, label: &str, icon: Place, reveal: Option<&Path>, open: &mut Option<PathBuf>) {
        let id = ui.make_persistent_id(("tree", dir));
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
        // Opening a folder elsewhere unfolds the tree down to it.
        if let Some(r) = reveal
            && r != dir
            && r.starts_with(dir)
        {
            state.set_open(true);
        }
        let current = self.folder.as_deref() == Some(dir);
        let header = state.show_header(ui, |ui| {
            let r = place_row(ui, icon, label, current).on_hover_text(dir.display().to_string());
            if r.clicked() {
                *open = Some(dir.to_path_buf());
            }
            if current && reveal.is_some() {
                r.scroll_to_me(Some(Align::Center));
            }
            let d = dir.to_path_buf();
            self.context_menu(&r, |a| a.folder_menu(&d));
            // Photos dropped on a folder: move (Alt/Option: copy).
            if let Some(payload) = r.dnd_release_payload::<super::PhotoDrag>() {
                let copy = ui.input(|i| i.modifiers.alt);
                let _ = payload;
                self.transfer_targets(dir, copy);
            }
        });
        header.body(|ui| {
            let kids = self.nav.children.entry(dir.to_path_buf()).or_insert_with(|| subfolders(dir)).clone();
            if kids.is_empty() {
                ui.label(RichText::new(tx!("(vuota)", "(empty)")).small().color(theme::TEXT_DIM()));
            }
            for k in kids {
                let label = name_of(&k);
                let icon = place_of(&k);
                self.tree_node(ui, &k, &label, icon, reveal, open);
            }
        });
    }

    fn collections_pane(&mut self, ui: &mut Ui) {
        if let Some(c) = &self.collection {
            ui.label(RichText::new(tx!("COLLEZIONE APERTA", "OPEN COLLECTION")).small().color(theme::TEXT_DIM()));
            ui.label(RichText::new(c).strong());
            ui.add_space(8.0);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!self.selection.is_empty(), egui::Button::new(tx!("Salva selezione…", "Save selection…"))).clicked() {
                self.save_collection();
            }
            if ui.button(tx!("Apri…", "Open…")).clicked() {
                self.open_collection();
            }
        });
        ui.add_space(10.0);
    }

    fn export_pane(&mut self, ui: &mut Ui) {
        let has = self.current().is_some();
        let mut run = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(RichText::new(tx!("Trascina le foto su un predefinito per esportarle.", "Drag photos onto a preset to export them.")).small().color(theme::TEXT_DIM()));
            ui.add_space(4.0);
            for (n, p) in self.all_export_presets().iter().enumerate() {
                let r = ui.add_sized([ui.available_width(), 28.0], egui::Button::new(format!("⇪  {}", p.name)));
                if r.clicked() && has {
                    run = Some(format!("export.run {n}"));
                }
                if r.dnd_release_payload::<super::PhotoDrag>().is_some() {
                    run = Some(format!("export.run {n}"));
                }
                if r.dnd_hover_payload::<super::PhotoDrag>().is_some() {
                    ui.painter().rect_stroke(r.rect, CornerRadius::same(4), Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Inside);
                }
                r.on_hover_text(tx!("Clic: esporta la selezione con questo predefinito", "Click: export the selection with this preset"));
            }
            if self.prefs.export_presets.is_empty() {
                ui.label(RichText::new(tx!("Salva altri predefiniti dalla finestra Esporta.", "Save more presets from the Export window.")).small().color(theme::TEXT_DIM()));
            }
            ui.add_space(6.0);
            if ui.add_enabled(has, egui::Button::new(tx!("Esporta…", "Export…"))).clicked() {
                run = Some("export".into());
            }
        });
        if let Some(r) = run {
            self.menu_run(&r);
        }
    }

    /// The selected photo, large; with several selected, up to nine side by side.
    fn preview_pane(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(4), theme::CANVAS());
        let sel: Vec<usize> = self.view.iter().copied().filter(|i| self.selection.contains(i)).take(9).collect();
        if sel.len() > 1 {
            let n = sel.len();
            let cols = (n as f32).sqrt().ceil() as usize;
            let rows = n.div_ceil(cols);
            let cw = rect.width() / cols as f32;
            let ch = rect.height() / rows as f32;
            for (k, &idx) in sel.iter().enumerate() {
                let cell = egui::Rect::from_min_size(rect.min + vec2((k % cols) as f32 * cw, (k / cols) as f32 * ch), vec2(cw, ch)).shrink(3.0);
                self.want_thumb(idx);
                if let Some(t) = self.thumbs.get(&idx) {
                    let o = super::ov(&self.metas, idx, t.orientation);
                    paint::image(&p, t.tex.id(), paint::fit_rect(cell, paint::oriented_size(t.size, o)), o, Color32::WHITE);
                }
            }
        } else if let Some(idx) = self.current() {
            let inner = rect.shrink(4.0);
            if let Some(f) = self.fulls.get(&idx) {
                let o = super::ov(&self.metas, idx, f.orientation);
                paint::image(&p, f.screen.id(), paint::fit_rect(inner, paint::oriented_size(f.size, o)), o, Color32::WHITE);
            } else if let Some(t) = self.thumbs.get(&idx) {
                let o = super::ov(&self.metas, idx, t.orientation);
                paint::image(&p, t.tex.id(), paint::fit_rect(inner, paint::oriented_size(t.size, o)), o, Color32::WHITE);
            }
        } else {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, tx!("Nessuna foto selezionata", "No photo selected"), egui::FontId::proportional(13.0), theme::TEXT_DIM());
        }
        if resp.double_clicked() || resp.clicked() && self.current().is_some() {
            self.mode = Mode::Viewer;
            self.scroll_strip = true;
        }
        self.context_menu(&resp, Self::photo_menu);
    }

    // ----- toolbar, path bar, status bar ------------------------------------------------------

    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.add_enabled(!self.nav.back.is_empty(), egui::Button::new("◀")).on_hover_text(tx!("Indietro", "Back")).clicked() {
                self.menu_run("nav.back");
            }
            if ui.add_enabled(!self.nav.forward.is_empty(), egui::Button::new("▶")).on_hover_text(tx!("Avanti", "Forward")).clicked() {
                self.menu_run("nav.forward");
            }
            let parent = self.folder.as_ref().and_then(|f| f.parent()).is_some();
            if ui.add_enabled(parent, egui::Button::new("▲")).on_hover_text(tx!("Cartella superiore", "Parent folder")).clicked() {
                self.menu_run("nav.up");
            }
            let mut pick = None;
            ui.menu_button(tx!("Recenti", "Recent"), |ui| {
                for r in &self.prefs.recent {
                    if ui.button(r.display().to_string()).clicked() {
                        pick = Some(r.clone());
                        ui.close();
                    }
                }
                if self.prefs.recent.is_empty() {
                    ui.label(tx!("Nessuna cartella recente", "No recent folders"));
                }
            })
            .response
            .on_hover_text(tx!("Cartelle recenti", "Recent folders"));
            if let Some(p) = pick {
                self.open_folder(p, None);
            }
            ui.separator();
            let has = self.current().is_some();
            if ui.add_enabled(has, egui::Button::new("↺")).on_hover_text(tx!("Ruota a sinistra", "Rotate left")).clicked() {
                self.rotate_targets(false);
            }
            if ui.add_enabled(has, egui::Button::new("↻")).on_hover_text(tx!("Ruota a destra", "Rotate right")).clicked() {
                self.rotate_targets(true);
            }
            if ui.add_enabled(has, egui::Button::new("🗑")).on_hover_text(tx!("Sposta nel cestino", "Move to trash")).clicked() {
                self.trash_targets();
            }
            ui.separator();
            // Workspaces as tabs (Browse, Viewer, Captioning …).
            let all: Vec<super::workspace::Workspace> = super::workspace::builtin().into_iter().chain(self.prefs.workspaces.clone()).collect();
            for (n, w) in all.iter().enumerate() {
                let on = self.prefs.workspace_name == w.name;
                if ui.selectable_label(on, &w.name).clicked() {
                    self.menu_run(&format!("workspace {n}"));
                }
            }
            ui.menu_button("…", |ui| {
                if ui.button(tx!("Salva spazio di lavoro…", "Save workspace…")).clicked() {
                    self.workspace.save_open = true;
                    ui.close();
                }
                if ui.button(tx!("Reimposta lo spazio corrente", "Reset the current workspace")).clicked() {
                    self.menu_run("workspace.reset");
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tx!("Apri cartella…", "Open folder…")).clicked() {
                    self.pick_folder();
                }
                let q = ui.add(egui::TextEdit::singleline(&mut self.quick).hint_text(tx!("🔍 Filtra…", "🔍 Filter…")).desired_width(170.0));
                if q.changed() {
                    self.rebuild_view();
                    self.select_only_cursor();
                    self.scroll_grid = true;
                }
            });
        });
    }

    pub(super) fn path_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let mut go: Option<PathBuf> = None;
            if let Some(edit) = self.nav.path_edit.as_mut() {
                let r = ui.add(egui::TextEdit::singleline(edit).desired_width(ui.available_width() - 260.0));
                r.request_focus();
                if r.lost_focus() {
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let p = PathBuf::from(edit.trim());
                        if p.is_dir() {
                            go = Some(p);
                        } else {
                            self.status = tf!("Cartella inesistente: {}", "No such folder: {}", p.display());
                        }
                    }
                    self.nav.path_edit = None;
                }
            } else {
                place_row(ui, Place::Computer, tx!("Computer", "Computer"), false);
                if let Some(folder) = self.folder.clone() {
                    for (n, (label, dir)) in crumbs(&folder).into_iter().enumerate() {
                        ui.menu_button(RichText::new("›").color(theme::TEXT_DIM()), |ui| {
                            ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                                for k in subfolders(&dir) {
                                    if ui.button(name_of(&k)).clicked() {
                                        go = Some(k);
                                        ui.close();
                                    }
                                }
                            });
                        });
                        let current = dir == folder;
                        let icon = if n == 0 { Place::of_volume(&dir) } else { place_of(&dir) };
                        let r = place_row(ui, icon, &label, current).on_hover_text(dir.display().to_string());
                        if r.clicked() && !current {
                            go = Some(dir.clone());
                        }
                        let d = dir.clone();
                        self.context_menu(&r, |a| a.folder_menu(&d));
                    }
                } else if let Some(c) = &self.collection {
                    ui.label(RichText::new(format!("›  {c}")).strong());
                }
                if ui.small_button("…").on_hover_text(tx!("Scrivi un percorso", "Type a path")).clicked() {
                    self.nav.path_edit = Some(self.folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default());
                }
            }
            if let Some(p) = go {
                self.open_folder(p, None);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.checkbox(&mut self.prefs.auto_advance, tx!("Avanza", "Advance")).on_hover_text(tx!("Dopo stella/etichetta passa alla foto successiva", "Go to the next photo after a rating or label"));
                if ui.checkbox(&mut self.prefs.show_dirs, tx!("Cartelle", "Folders")).on_hover_text(tx!("Mostra le sottocartelle nella griglia", "Show subfolders in the grid")).changed() {
                    self.scroll_grid = true;
                }
                let before = self.prefs.sort;
                egui::ComboBox::from_id_salt("sort").selected_text(tf!("Ordina: {}", "Sort: {}", self.prefs.sort.label())).show_ui(ui, |ui| {
                    for s in Sort::ALL {
                        ui.selectable_value(&mut self.prefs.sort, s, s.label());
                    }
                });
                if before != self.prefs.sort {
                    self.rebuild_view();
                    self.scroll_grid = true;
                }
            });
        });
    }

    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let shown = self.view.len();
            let hidden = self.items.len().saturating_sub(shown);
            let mut s = tf!("{shown} elementi", "{shown} items");
            if hidden > 0 {
                s += &tf!(", {hidden} nascosti", ", {hidden} hidden");
            }
            if !self.selection.is_empty() {
                s += &tf!(", {} selezionati", ", {} selected", self.selection.len());
            }
            if self.mode == Mode::Viewer {
                s += &format!(" · zoom {:.0}%", self.shown_scale * ui.ctx().pixels_per_point() * 100.0);
            }
            if self.pending_writes > 0 {
                s += &tf!(" · salvataggio {}", " · saving {}", self.pending_writes);
            }
            let loading = self.thumb_req.len() + self.full_req.len();
            if loading > 0 {
                s += &tf!(" · caricamento {loading}", " · loading {loading}");
            }
            ui.label(RichText::new(s).color(theme::TEXT_DIM()));
            self.output_progress_ui(ui);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (style, icon, tip) in [(GridStyle::List, Icon::List, tx!("Elenco", "List")), (GridStyle::Details, Icon::Details, tx!("Dettagli", "Details")), (GridStyle::Thumbs, Icon::Grid, tx!("Miniature", "Thumbnails"))] {
                    let on = self.mode == Mode::Grid && self.prefs.grid_style == style;
                    if icon_button(ui, icon, on, tip).clicked() {
                        self.prefs.grid_style = style;
                        self.mode = Mode::Grid;
                        self.scroll_grid = true;
                    }
                }
                if icon_button(ui, Icon::Compare, self.mode == Mode::Compare, tx!("Confronto (C)", "Compare (C)")).clicked() {
                    self.mode = Mode::Compare;
                    self.scroll_strip = true;
                }
                if icon_button(ui, Icon::Viewer, self.mode == Mode::Viewer, tx!("Visore (Invio)", "Viewer (Enter)")).clicked() {
                    self.mode = Mode::Viewer;
                    self.scroll_strip = true;
                }
                ui.separator();
                if ui.small_button("+").clicked() {
                    self.menu_run("thumbs.bigger");
                }
                ui.add(egui::Slider::new(&mut self.prefs.thumb_size, 70.0..=480.0).show_value(false)).on_hover_text(tx!("Dimensione miniature", "Thumbnail size"));
                if ui.small_button("−").clicked() {
                    self.menu_run("thumbs.smaller");
                }
                ui.separator();
                ui.add(egui::Label::new(RichText::new(&self.status).color(theme::TEXT_DIM())).truncate());
            });
        });
    }

    /// A folder cell in the grid (when "Folders" is on).
    pub(super) fn paint_folder_cell(&self, ui: &Ui, rect: egui::Rect, dir: &Path, hovered: bool) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(6), if hovered { theme::FIELD().gamma_multiply(1.4) } else { theme::CELL() });
        let s = rect.width().min(rect.height() - 34.0) * 0.55;
        let c = pos2(rect.center().x, rect.top() + (rect.height() - 34.0) / 2.0);
        let body = egui::Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s, s * 0.72));
        let tab = egui::Rect::from_min_size(body.left_top() - vec2(0.0, s * 0.1), vec2(s * 0.42, s * 0.16));
        let col = Color32::from_rgb(0x6C, 0x9B, 0xD8);
        p.rect_filled(tab, CornerRadius::same(3), col.gamma_multiply(0.8));
        p.rect_filled(body, CornerRadius::same(4), col);
        let name = name_of(dir);
        let galley = ui.painter().layout(name, egui::FontId::proportional(12.0), theme::TEXT(), rect.width() - 8.0);
        p.galley(pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() - 30.0), galley, theme::TEXT());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moving, closing and reopening panels, and the layout surviving a save/load (settings and
    /// workspaces are stored as JSON).
    #[test]
    fn layout_edits_and_round_trip() {
        let mut l = PanelLayout::default();
        l.move_to(Pane::Map, 0);
        assert_eq!(l.groups[0], [Pane::Favorites, Pane::Folders, Pane::Map]);
        assert!(!l.groups[3].contains(&Pane::Map));
        assert_eq!(l.shown(0), Some(Pane::Map));
        l.toggle(Pane::Filter);
        assert!(!l.contains(Pane::Filter));
        assert_eq!(l.focus(Pane::Filter), Pane::Filter.home());
        assert!(l.contains(Pane::Filter));
        let json = serde_json::to_string(&l).unwrap();
        let back: PanelLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, l);
        // Settings from before panel layouts load with the default.
        let old: PanelLayout = serde_json::from_str("{}").unwrap();
        assert_eq!(old, PanelLayout::default());
        // Every built-in workspace keeps its layout and grid style through JSON.
        for w in super::super::workspace::builtin() {
            let back: super::super::workspace::Workspace = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
            assert_eq!((back.layout, back.style), (w.layout.clone(), w.style), "{}", w.name);
        }
        // Every pane id parses back.
        for p in [Pane::Favorites, Pane::Folders, Pane::Filter, Pane::Collections, Pane::Sort, Pane::Export, Pane::Preview, Pane::Info, Pane::Metadata, Pane::Keywords, Pane::Map] {
            assert_eq!(Pane::from_id(p.id()), Some(p));
        }
    }
}
