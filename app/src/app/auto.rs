//! Phase 11: one action registry behind the command palette, remote control and scripts;
//! hot folder (tethered shooting) by polling the shown folder.

use std::collections::HashSet;
use std::path::PathBuf;

use egui::{Key, RichText};

use super::{App, Mode, Zoom};
use crate::meta::Label;
use crate::{script, theme};

/// Every action, with the text shown in the palette. Arguments follow the id after a space.
pub const ACTIONS: &[(&str, &str)] = &[
    ("next", "Foto successiva"),
    ("prev", "Foto precedente"),
    ("first", "Prima foto"),
    ("last", "Ultima foto"),
    ("view.grid", "Vista griglia"),
    ("view.viewer", "Vista visore"),
    ("view.compare", "Vista confronto"),
    ("zoom.fit", "Adatta alla finestra"),
    ("zoom.100", "Zoom 100%"),
    ("fullscreen", "Schermo intero"),
    ("select.all", "Seleziona tutto"),
    ("select.none", "Deseleziona"),
    ("rating.set 0", "Nessuna stella"),
    ("rating.set 1", "1 stella"),
    ("rating.set 2", "2 stelle"),
    ("rating.set 3", "3 stelle"),
    ("rating.set 4", "4 stelle"),
    ("rating.set 5", "5 stelle"),
    ("reject", "Scarta"),
    ("label.set red", "Etichetta rossa"),
    ("label.set yellow", "Etichetta gialla"),
    ("label.set green", "Etichetta verde"),
    ("label.set blue", "Etichetta blu"),
    ("label.set purple", "Etichetta viola"),
    ("label.set none", "Togli etichetta"),
    ("tag.toggle", "Tag sì/no"),
    ("rotate.cw", "Ruota a destra"),
    ("rotate.ccw", "Ruota a sinistra"),
    ("trash", "Sposta nel cestino"),
    ("undo", "Annulla"),
    ("redo", "Ripeti"),
    ("loupe", "Lente 100%"),
    ("clipping", "Luci/ombre bruciate"),
    ("peaking", "Focus peaking"),
    ("slideshow", "Slideshow"),
    ("random", "Foto casuale"),
    ("develop", "Sviluppa RAW (100% reale)"),
    ("export", "Esporta…"),
    ("print", "Stampa…"),
    ("sheet", "Contact sheet PDF…"),
    ("gallery", "Galleria web…"),
    ("search", "Ricerca…"),
    ("dupes", "Duplicati e raffiche…"),
    ("ingest", "Importa da scheda…"),
    ("rename", "Rinomina…"),
    ("templates", "Modelli metadati…"),
    ("iptc.set", "Scrivi un campo IPTC: iptc.set <campo> <testo>"),
    ("iptc.get", "Leggi un campo IPTC della foto corrente: iptc.get <campo>"),
    ("hotfolder", "Cartella attiva (tethering) sì/no"),
    ("open", "Apri cartella o file: open <percorso>"),
    ("tab.info", "Pannello Info"),
    ("tab.metadata", "Pannello Metadati"),
    ("tab.keywords", "Pannello Keyword"),
    ("tab.map", "Pannello Mappa"),
    ("current", "Percorso della foto corrente"),
    ("list", "Elenco delle foto mostrate"),
    ("facet", "Filtro: facet <campo> <valore> (camera, lens, iso, keywords, kind, created…)"),
    ("facet.clear", "Azzera il filtro"),
];

pub struct HotFolder {
    known: HashSet<PathBuf>,
    last: f64,
    pub follow: bool,
}

#[derive(Default)]
pub struct AutoUi {
    pub palette: bool,
    query: String,
    pub hot: Option<HotFolder>,
    script_log: Vec<String>,
    pub scripts_open: bool,
}

fn scripts_dir() -> Option<PathBuf> {
    crate::paths::config_dir().map(|d| d.join("scripts"))
}

/// The `.rhai` files in the scripts folder, by name.
pub fn script_names() -> Vec<String> {
    let Some(dir) = scripts_dir() else { return Vec::new() };
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rhai")).filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    v.sort();
    v
}

impl App {
    /// Runs an action by id; the reply is what the remote client prints.
    pub(crate) fn run_action(&mut self, line: &str, ctx: &egui::Context) -> Result<String, String> {
        let line = line.trim();
        let (id, arg) = line.split_once(' ').map_or((line, ""), |(a, b)| (a, b.trim()));
        let c = self.cursor as isize;
        match id {
            "next" => self.move_cursor(c + 1, false),
            "prev" => self.move_cursor(c - 1, false),
            "first" => self.move_cursor(0, false),
            "last" => self.move_cursor(self.view.len() as isize - 1, false),
            "view.grid" => self.mode = Mode::Grid,
            "view.viewer" => self.mode = Mode::Viewer,
            "view.compare" => self.mode = Mode::Compare,
            "zoom.fit" => self.zoom = Zoom::Fit,
            "zoom.100" => self.zoom = Zoom::Scale(1.0 / ctx.pixels_per_point()),
            "fullscreen" => {
                let f = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!f));
            }
            "select.all" => self.selection = self.view.iter().copied().collect(),
            "select.none" => self.select_only_cursor(),
            "select" => {
                let p = PathBuf::from(arg);
                let Some(pos) = self.view.iter().position(|&i| self.items[i].files().contains(&p)) else { return Err(tf!("non trovata: {arg}", "not found: {arg}")) };
                let idx = self.view[pos];
                // The first `select` of a script replaces the selection, the next ones extend it.
                if !self.script_selecting {
                    self.selection.clear();
                    self.cursor = pos;
                    self.script_selecting = true;
                }
                self.selection.insert(idx);
            }
            "rating.set" => self.set_rating(arg.parse::<i8>().map_err(|_| tx!("stelle 0–5", "stars 0–5").to_string())?.clamp(-1, 5)),
            "reject" => self.set_rating(-1),
            "label.set" => {
                let l = if arg == "none" { None } else { Some(Label::parse(arg).ok_or(tx!("colore sconosciuto", "unknown colour"))?) };
                self.apply_change(crate::writer::Change { label: Some(l), ..Default::default() });
            }
            "tag.toggle" => self.toggle_tag(),
            "rotate.cw" => self.rotate_targets(true),
            "rotate.ccw" => self.rotate_targets(false),
            "trash" => self.trash_targets(),
            "undo" => self.undo_redo(true),
            "redo" => self.undo_redo(false),
            "loupe" => self.loupe = !self.loupe,
            "clipping" => self.show_clip = !self.show_clip,
            "peaking" => self.show_peak = !self.show_peak,
            "slideshow" => self.toggle_slideshow(ctx),
            "random" => self.random_photo(ctx),
            "develop" => {
                if let Some(idx) = self.current()
                    && let Some(raw) = self.items[idx].raw.clone()
                {
                    self.full_req.insert(idx);
                    self.loader.want(self.epoch, idx, raw, crate::loader::Kind::Develop);
                }
            }
            "export" => self.output.open = Some(super::outputui::Task::Export),
            "print" => self.print(ctx),
            "sheet" => self.output.open = Some(super::outputui::Task::Sheet),
            "gallery" => self.output.open = Some(super::outputui::Task::Gallery),
            "search" => self.search.open = true,
            "dupes" => self.dupes.open = true,
            "ingest" => self.open_ingest(),
            "rename" => self.open_rename(),
            "templates" => self.metaui.show_templates = true,
            "meta.import_xmp" => self.import_xmp(),
            "meta.import_xmp.file" => self.metaui.xmp_import = Some(self.load_xmp_preview(std::path::Path::new(arg))?),
            "template.export_xmp" => {
                let (n, path) = arg.split_once(' ').ok_or("template.export_xmp N FILE")?;
                let t = self.metaui.templates.get(n.parse::<usize>().map_err(|_| "template.export_xmp N FILE")?).cloned().ok_or(tx!("modello inesistente", "no such template"))?;
                if let Some(m) = self.export_template_xmp(&t, Some(std::path::Path::new(path)))? {
                    self.status = m;
                }
            }
            "meta.import_xmp.apply" => {
                let p = self.metaui.xmp_import.take().ok_or(tx!("nessun XMP da applicare", "no XMP to apply"))?;
                self.apply_iptc(p.edits());
            }
            "screenshot" => {
                self.screenshot_to = Some(PathBuf::from(arg));
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            "window.size" => {
                let (w, h) = arg.split_once('x').ok_or(tx!("usa LARGHEZZAxALTEZZA", "use WIDTHxHEIGHT"))?;
                let size = egui::vec2(w.trim().parse().map_err(|_| tx!("larghezza", "width"))?, h.trim().parse().map_err(|_| tx!("altezza", "height"))?);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            }
            t if t.starts_with("tab.") && super::layout::Pane::from_id(&t[4..]).is_some() => {
                let p = super::layout::Pane::from_id(&t[4..]).ok_or("tab")?;
                self.focus_pane(p);
            }
            "pane" => {
                let p = super::layout::Pane::from_id(arg).ok_or_else(|| tf!("pannello sconosciuto: {arg}", "unknown panel: {arg}"))?;
                self.prefs.layout.toggle(p);
                if self.prefs.layout.contains(p) {
                    self.focus_pane(p);
                }
            }
            "nav.back" | "nav.forward" => {
                let (from, to) = if id == "nav.back" { (&mut self.nav.back, &mut self.nav.forward) } else { (&mut self.nav.forward, &mut self.nav.back) };
                if let Some(d) = from.pop() {
                    if let Some(cur) = self.folder.clone() {
                        to.push(cur);
                    }
                    self.nav.navigating = true;
                    self.open_folder(d, None);
                    self.nav.navigating = false;
                }
            }
            "nav.up" => {
                if let Some(p) = self.folder.as_ref().and_then(|f| f.parent()).map(std::path::Path::to_path_buf) {
                    let from = self.folder.clone();
                    self.open_folder(p, from);
                }
            }
            "workspace.reset" => {
                let all: Vec<_> = super::workspace::builtin().into_iter().chain(self.prefs.workspaces.clone()).collect();
                if let Some(w) = all.iter().find(|w| w.name == self.prefs.workspace_name).cloned() {
                    self.apply_workspace(&w);
                } else {
                    self.prefs.layout = super::layout::PanelLayout::default();
                }
            }
            "export.run" => {
                // Quick export: the selection, in the background, with the n-th preset.
                let n: usize = arg.parse().map_err(|_| "export.run <n>")?;
                let p = self.all_export_presets().get(n).cloned().ok_or("preset")?;
                let items = self.target_items();
                let ctx = self.ctx.clone();
                self.start_export(&ctx, items, p.opts);
            }
            "iptc.set" => {
                let (field, text) = arg.split_once(' ').unwrap_or((arg, ""));
                if crate::iptc::field(field).is_none() {
                    return Err(tf!("campo sconosciuto: {field}", "unknown field: {field}"));
                }
                let mode = if text.is_empty() { crate::iptc::Mode::Clear } else { crate::iptc::Mode::Replace };
                self.apply_iptc(vec![crate::iptc::Edit { field: field.into(), mode, text: text.into() }]);
            }
            "iptc.get" => {
                let idx = self.current().ok_or(tx!("nessuna foto", "no photo"))?;
                let all = crate::iptc::read_all(&self.items[idx]);
                return Ok(all.get(arg).map(crate::iptc::to_text).unwrap_or_default());
            }
            "hotfolder" => self.toggle_hot_folder(),
            "open" => {
                if arg.is_empty() {
                    self.pick_folder();
                } else {
                    let p = PathBuf::from(arg);
                    if !p.exists() {
                        return Err(tf!("non esiste: {arg}", "does not exist: {arg}"));
                    }
                    self.open_path(&p);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
            "current" => return Ok(self.current().map(|i| self.items[i].display().display().to_string()).unwrap_or_default()),
            "list" => return Ok(self.view.iter().map(|&i| self.items[i].display().display().to_string()).collect::<Vec<_>>().join("\n")),
            "script" => {
                let path = scripts_dir().ok_or(tx!("cartella script non disponibile", "scripts folder not available"))?.join(arg);
                return self.run_script_file(&path, ctx);
            }
            "about" => self.about_open = true,
            "settings" => self.settings_open = true,
            "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            "window.new" => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut c = std::process::Command::new(exe);
                    c.arg("--new");
                    if let Some(f) = &self.folder {
                        c.arg(f);
                    }
                    let _ = c.spawn();
                }
            }
            "folder.new" => self.files.new_folder_open = true,
            "reveal" => {
                if let Some(i) = self.current() {
                    super::files::reveal_in_os(self.items[i].display());
                }
            }
            "copy.path" => {
                let paths: Vec<String> = self.edit_targets().iter().map(|&i| self.items[i].display().display().to_string()).collect();
                ctx.copy_text(paths.join("\n"));
            }
            "copy.to" | "move.to" => {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.transfer_targets(&d, id == "copy.to");
                }
            }
            "transfer" => {
                // "transfer copy|move <folder>": the right-click destinations.
                let (how, dest) = arg.split_once(' ').ok_or(tx!("transfer copy|move <cartella>", "transfer copy|move <folder>"))?;
                self.transfer_targets(std::path::Path::new(dest), how == "copy");
            }
            "open.with" => self.open_with(None),
            "editor" => {
                let n: usize = arg.parse().map_err(|_| "editor <n>")?;
                let e = self.prefs.editors.get(n).cloned().ok_or("editor")?;
                self.open_with(Some((e.program, e.args)));
            }
            "editors" => self.files.editors_open = true,
            "collection.save" => self.save_collection(),
            "collection.open" => self.open_collection(),
            "archive.open" => {
                if let Some(p) = rfd::FileDialog::new().add_filter(tx!("Archivi", "Archives"), &["zip", "cbz"]).pick_file() {
                    self.open_archive(&p);
                }
            }
            "select.invert" => {
                let all: std::collections::BTreeSet<usize> = self.view.iter().copied().collect();
                self.selection = all.difference(&self.selection).copied().collect();
            }
            "meta.copy" => self.copy_metadata(),
            "meta.paste" => self.paste_metadata(),
            "rating.up" | "rating.down" => {
                if let Some(i) = self.current() {
                    let r = self.metas.get(&i).map_or(0, |m| m.rating).max(0);
                    self.set_rating(if id == "rating.up" { (r + 1).min(5) } else { (r - 1).max(0) });
                }
            }
            "thumbs.bigger" => self.prefs.thumb_size = (self.prefs.thumb_size * 1.2).min(480.0),
            "thumbs.smaller" => self.prefs.thumb_size = (self.prefs.thumb_size / 1.2).max(70.0),
            "sort" => {
                let s = super::Sort::ALL.into_iter().find(|s| s.id() == arg).ok_or("sort name|captured|modified|rating|label")?;
                self.prefs.sort = s;
                self.rebuild_view();
                self.scroll_grid = true;
            }
            "osd" => self.prefs.osd_level = arg.parse::<u8>().map_err(|_| "osd 0|1|2")?.min(2),
            "stereo" => {
                let n: u8 = arg.parse().map_err(|_| "stereo 0|1|2")?;
                crate::decode::STEREO.store(n.min(2), std::sync::atomic::Ordering::Relaxed);
                self.fulls.clear();
                self.full_req.clear();
            }
            "theme.light" => {
                self.prefs.light_theme = !self.prefs.light_theme;
                theme::apply_theme(ctx, self.prefs.light_theme);
            }
            "monitor.color" => self.prefs.monitor_color = !self.prefs.monitor_color,
            "lang" => {
                if !matches!(arg, "auto" | "it" | "en") {
                    return Err("lang auto|it|en".into());
                }
                self.prefs.language = arg.into();
                crate::i18n::set_english(match arg {
                    "en" => true,
                    "it" => false,
                    _ => !crate::i18n::system_is_italian(),
                });
            }
            "stacks" => {
                self.stacks = !self.stacks;
                self.rebuild_view();
                self.select_only_cursor();
            }
            "stacks.expand" => {
                self.stacks = false;
                self.rebuild_view();
            }
            "timeshift" => self.map.time_open = true,
            "gpx" => self.map.gpx_open = true,
            "index" => self.search.open = true,
            "cache.clear" => {
                if let Some(d) = crate::cache::default_dir() {
                    let _ = crate::cache::clear(&d);
                    self.status = tx!("Cache miniature svuotata", "Thumbnail cache cleared").into();
                }
            }
            "palette" => self.auto.palette = true,
            "scripts" => self.auto.scripts_open = true,
            "shortcuts" => self.workspace.shortcuts_open = true,
            "workspace" => {
                let n: usize = arg.parse().map_err(|_| "workspace <n>")?;
                let all: Vec<_> = super::workspace::builtin().into_iter().chain(self.prefs.workspaces.clone()).collect();
                let w = all.get(n).cloned().ok_or("workspace")?;
                self.apply_workspace(&w);
            }
            "workspace.save" => self.workspace.save_open = true,
            "panel.folders" => self.prefs.show_folders = !self.prefs.show_folders,
            "panel.info" => self.prefs.show_info = !self.prefs.show_info,
            "panels.toggle" => {
                let show = !(self.prefs.show_info || self.prefs.show_folders);
                self.prefs.show_info = show;
                self.prefs.show_folders = show;
            }
            "help" => self.workspace.shortcuts_open = true,
            "report" => {
                ctx.copy_text(self.diagnostics());
                self.status = tx!("Rapporto diagnostico copiato negli appunti: incollalo nella segnalazione", "Diagnostic report copied to the clipboard: paste it into your report").into();
            }
            "recent.none" => {}
            "facet" => self.facet_toggle(arg)?,
            "facet.clear" => {
                self.facets.clear();
                self.rebuild_view();
            }
            "style" => {
                self.prefs.grid_style = match arg {
                    "details" => super::layout::GridStyle::Details,
                    "list" => super::layout::GridStyle::List,
                    _ => super::layout::GridStyle::Thumbs,
                };
                self.mode = Mode::Grid;
                self.scroll_grid = true;
            }
            "dirs" => self.prefs.show_dirs = !self.prefs.show_dirs,
            "dialogs.close" => {
                self.renameui.open = false;
                self.output.open = None;
                self.settings_open = false;
                self.about_open = false;
                self.metaui.xmp_import = None;
                self.upload.servers_open = false;
                self.upload.queue_open = false;
            }
            "export.preset" => {
                let n: usize = arg.parse().map_err(|_| "export.preset <n>")?;
                let p = self.all_export_presets().get(n).cloned().ok_or("preset")?;
                self.exportui.preset_name = p.name;
                self.prefs.export = p.opts;
                self.output.open = Some(super::outputui::Task::Export);
            }
            "template.apply" => {
                let n: usize = arg.parse().map_err(|_| "template.apply <n>")?;
                let t = self.metaui.templates.get(n).cloned().ok_or("template")?;
                self.apply_iptc(t.edits);
            }
            "reload" => {
                self.nav.forget_children();
                self.reload_folder(None);
            }
            "reveal.folder" => {
                if let Some(f) = self.folder.clone() {
                    super::metaui::open_in_os(&f);
                }
            }
            "reveal.path" => super::files::reveal_in_os(std::path::Path::new(arg)),
            "copy.text" => ctx.copy_text(arg.to_string()),
            "window.open" => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--new").arg(arg).spawn();
                }
            }
            "fav.add" => {
                let p = PathBuf::from(arg);
                if !self.prefs.favorites.contains(&p) {
                    self.prefs.favorites.push(p);
                }
            }
            "fav.remove" => self.prefs.favorites.retain(|f| f != std::path::Path::new(arg)),
            "sortdest.add" => {
                let p = PathBuf::from(arg);
                if !self.prefs.sort_dests.contains(&p) {
                    self.prefs.sort_dests.push(p);
                }
            }
            "library.add" => {
                let p = PathBuf::from(arg);
                if !self.prefs.libraries.contains(&p) {
                    self.prefs.libraries.push(p);
                }
                self.search.open = true;
            }
            id if id.starts_with("upload.") => self.upload_action(id, arg)?,
            _ => return Err(tf!("azione sconosciuta: {id}", "unknown action: {id}")),
        }
        Ok("OK".into())
    }

    pub(super) fn poll_remote(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.remote_rx.clone() else { return };
        while let Ok(req) = rx.try_recv() {
            let answer = match self.run_action(&req.command, ctx) {
                Ok(a) => a,
                Err(e) => format!("ERR {e}"),
            };
            let _ = req.reply.send(answer);
        }
    }

    fn run_script_file(&mut self, path: &std::path::Path, ctx: &egui::Context) -> Result<String, String> {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let photos: Vec<script::Photo> = self
            .view
            .iter()
            .map(|&i| {
                let m = self.metas.get(&i).copied().unwrap_or_default();
                script::Photo {
                    path: self.items[i].display().display().to_string(),
                    name: self.items[i].name.clone(),
                    rating: i64::from(m.rating),
                    label: m.label.map(|l| l.xmp_name().to_lowercase()).unwrap_or_default(),
                    tagged: m.tagged,
                    date: self.dates.get(&i).cloned().unwrap_or_default(),
                }
            })
            .collect();
        let selection = self.view.iter().filter(|i| self.selection.contains(i)).map(|&i| self.items[i].display().display().to_string()).collect();
        let out = script::run(&src, photos, Some(self.cursor), selection)?;
        self.script_selecting = false;
        let mut errors = Vec::new();
        for a in &out.actions {
            if let Err(e) = self.run_action(a, ctx) {
                errors.push(e);
            }
        }
        self.script_selecting = false;
        self.auto.script_log = out.log.clone();
        if let Some(e) = errors.first() {
            return Err(tf!("{} azioni non riuscite, la prima: {e}", "{} actions failed, the first: {e}", errors.len()));
        }
        Ok(out.log.join("\n"))
    }

    pub(super) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.auto.palette {
            return;
        }
        let mut run: Option<String> = None;
        let q = self.auto.query.to_lowercase();
        let matches: Vec<(&str, &str)> = ACTIONS.iter().copied().filter(|(id, l)| q.is_empty() || id.contains(&q) || l.to_lowercase().contains(&q) || crate::i18n::tr(l).to_lowercase().contains(&q)).collect();
        egui::Window::new(tx!("Comandi", "Commands")).title_bar(false).anchor(egui::Align2::CENTER_TOP, [0.0, 80.0]).fixed_size([460.0, 380.0]).show(ctx, |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.auto.query).hint_text(tx!("Cerca un comando…  (Esc per chiudere)", "Search a command…  (Esc to close)")).desired_width(f32::INFINITY));
            r.request_focus();
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                // A typed command with arguments ("open /path") runs as written.
                run = Some(if self.auto.query.contains(' ') { self.auto.query.clone() } else { matches.first().map(|m| m.0.to_string()).unwrap_or_default() });
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (id, label) in matches.iter().take(40) {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(false, crate::i18n::tr(label)).clicked() {
                            run = Some(id.to_string());
                        }
                        ui.label(RichText::new(*id).small().color(theme::TEXT_DIM()));
                    });
                }
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.auto.palette = false;
        }
        if let Some(cmd) = run.filter(|c| !c.is_empty()) {
            self.auto.palette = false;
            self.auto.query.clear();
            if let Err(e) = self.run_action(&cmd, ctx) {
                self.status = e;
            }
        }
    }

    pub(super) fn scripts_window(&mut self, ctx: &egui::Context) {
        if !self.auto.scripts_open {
            return;
        }
        let mut open = true;
        let mut run = None;
        let dir = scripts_dir();
        egui::Window::new("Script").open(&mut open).default_width(420.0).show(ctx, |ui| {
            let Some(dir) = &dir else { return };
            let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rhai")).collect();
            files.sort();
            if files.is_empty() {
                ui.label(RichText::new(tx!("Nessuno script. \"Crea esempio\" ne prepara uno da modificare.", "No scripts. \"Create example\" makes one to edit.")).color(theme::TEXT_DIM()));
            }
            for f in &files {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ui.horizontal(|ui| {
                    if ui.button(tx!("Esegui", "Run")).clicked() {
                        run = Some(name.clone());
                    }
                    ui.label(&name);
                });
            }
            ui.horizontal(|ui| {
                if ui.button(tx!("Crea esempio", "Create example")).clicked() {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = std::fs::write(dir.join("etichetta-migliori.rhai"), script::EXAMPLE);
                }
                if ui.button(tx!("Apri cartella", "Open folder")).clicked() {
                    let _ = std::fs::create_dir_all(dir);
                    super::metaui::open_in_os(dir);
                }
            });
            ui.label(RichText::new(tx!("API: items(), current(), selection(), action(\"…\"), select(path), log(testo). Le azioni sono quelle della palette (Cmd/Ctrl+K).", "API: items(), current(), selection(), action(\"…\"), select(path), log(text). Actions are those of the palette (Cmd/Ctrl+K).")).small().color(theme::TEXT_DIM()));
            for l in &self.auto.script_log {
                ui.label(l);
            }
        });
        if let Some(name) = run {
            match self.run_action(&format!("script {name}"), ctx) {
                Ok(msg) => self.status = if msg.is_empty() { tf!("Script {name} eseguito", "Script {name} done") } else { msg },
                Err(e) => self.status = format!("Script: {e}"),
            }
        }
        if !open {
            self.auto.scripts_open = false;
        }
    }

    fn folder_files(&self) -> HashSet<PathBuf> {
        self.folder.as_ref().and_then(|d| std::fs::read_dir(d).ok()).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| crate::catalog::is_image_or_sidecar(p)).collect()).unwrap_or_default()
    }

    pub(super) fn toggle_hot_folder(&mut self) {
        if self.auto.hot.take().is_some() {
            self.status = tx!("Cartella attiva disattivata", "Hot folder off").into();
        } else if self.folder.is_some() {
            self.auto.hot = Some(HotFolder { known: self.folder_files(), last: 0.0, follow: true });
            self.status = tx!("Cartella attiva: i nuovi scatti compaiono da soli", "Hot folder: new shots appear by themselves").into();
        }
    }

    /// Tethered shooting: the camera software saves into the shown folder; new files show up and
    /// the viewer jumps to the latest one.
    pub(super) fn hot_folder_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(h) = &self.auto.hot else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        if now - h.last < 1.0 {
            return;
        }
        let files = self.folder_files();
        let Some(h) = self.auto.hot.as_mut() else { return };
        h.last = now;
        let new: Vec<PathBuf> = files.difference(&h.known).cloned().collect();
        if new.is_empty() {
            return;
        }
        // Wait until the newest file has stopped growing (the camera may still be writing it).
        let stable = new.iter().all(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_millis() > 600));
        if !stable {
            return;
        }
        h.known = files;
        let follow = h.follow;
        let newest = new.iter().filter(|p| !crate::catalog::ext_of(p).eq("xmp")).max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).cloned();
        let mode = self.mode;
        self.reload_folder(if follow { newest } else { None });
        self.mode = if follow { Mode::Viewer } else { mode };
        self.status = tf!("{} nuovi file", "{} new files", new.len());
    }
}
