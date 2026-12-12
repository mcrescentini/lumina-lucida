//! One menu model for every place a command is offered: the macOS menu bar (`native_menu`), the
//! in-window bar on Windows and Linux, the right-click menus and the command palette. Items name
//! the same action ids as [`App::run_action`], so a command cannot behave differently depending on
//! where it was chosen.

use egui::{RichText, Ui};

use super::{App, Mode, Sort};
use crate::theme;

/// A clickable entry. `key` is the shortcut in our notation ("Cmd+Shift+E", "F2"); on macOS it
/// becomes the native key equivalent when it has a modifier.
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub key: Option<&'static str>,
    pub enabled: bool,
    pub checked: Option<bool>,
}

#[derive(Clone, PartialEq)]
pub enum Node {
    Item(Entry),
    Sep,
    Sub(String, Vec<Node>),
}

pub struct TopMenu {
    pub title: String,
    pub nodes: Vec<Node>,
}

pub fn item(id: impl Into<String>, label: impl Into<String>, key: Option<&'static str>, enabled: bool) -> Node {
    Node::Item(Entry { id: id.into(), label: label.into(), key, enabled, checked: None })
}

pub fn check(id: impl Into<String>, label: impl Into<String>, key: Option<&'static str>, enabled: bool, on: bool) -> Node {
    Node::Item(Entry { id: id.into(), label: label.into(), key, enabled, checked: Some(on) })
}

/// The shortcut as shown: macOS symbols (⌘⇧E) or Windows/Linux words (Ctrl+Shift+E).
pub fn key_text(key: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let mut out = String::new();
    for part in key.split('+') {
        let p = match part {
            "Cmd" => if mac { "⌘" } else { "Ctrl+" },
            "Shift" => if mac { "⇧" } else { "Shift+" },
            "Alt" => if mac { "⌥" } else { "Alt+" },
            "Ctrl" => if mac { "⌃" } else { "Ctrl+" },
            "BracketLeft" => "[",
            "BracketRight" => "]",
            "Backspace" => if mac { "⌫" } else { "Backspace" },
            "Comma" => ",",
            "Equal" => "+",
            "Minus" => "−",
            "Enter" => if mac { "↩" } else { "Enter" },
            "Space" => if mac { "␣" } else { "Space" },
            "Escape" => "Esc",
            other => other,
        };
        out += p;
    }
    out
}

/// Our key notation as an egui shortcut ("Cmd+Shift+E", "Cmd+BracketLeft", "F2").
pub fn shortcut(key: &str) -> Option<egui::KeyboardShortcut> {
    let mut m = egui::Modifiers::NONE;
    let mut k = None;
    for part in key.split('+') {
        match part {
            "Cmd" => m.command = true,
            "Ctrl" => m.ctrl = true,
            "Shift" => m.shift = true,
            "Alt" => m.alt = true,
            other => {
                let name = match other {
                    "BracketLeft" => "OpenBracket",
                    "BracketRight" => "CloseBracket",
                    "Equal" => "Equals",
                    o => o,
                };
                k = egui::Key::from_name(name);
            }
        }
    }
    if cfg!(target_os = "macos") && m.command {
        m.mac_cmd = true;
    }
    Some(egui::KeyboardShortcut::new(m, k?))
}

/// Ids whose key, inside a text field, belongs to the field (select all, undo/redo of typing).
#[cfg(target_os = "macos")]
pub const TEXT_KEYS: &[&str] = &["select.all", "undo", "redo"];

impl App {
    /// The whole bar. Rebuilt on demand: cheap, and it always reflects the current state.
    pub(crate) fn menu_model(&self) -> Vec<TopMenu> {
        let has = self.current().is_some();
        let folder = self.folder.is_some();
        let raw = self.current().is_some_and(|i| self.items[i].raw.is_some());
        let mac = cfg!(target_os = "macos");
        let lang = self.prefs.language.as_str();

        let mut recent: Vec<Node> = self
            .prefs
            .recent
            .iter()
            .take(12)
            .map(|p| item(format!("open {}", p.display()), p.display().to_string(), None, true))
            .collect();
        if recent.is_empty() {
            recent.push(item("recent.none", tx!("Nessuna cartella recente", "No recent folders"), None, false));
        }
        let mut open_with = vec![item("open.with", tx!("App predefinita", "Default app"), None, has)];
        for (n, e) in self.prefs.editors.iter().enumerate() {
            open_with.push(item(format!("editor {n}"), e.name.clone(), None, has));
        }
        open_with.push(Node::Sep);
        open_with.push(item("editors", tx!("Editor esterni…", "External editors…"), None, true));

        let mut file = vec![
            item("window.new", tx!("Nuova finestra", "New window"), Some("Cmd+N"), true),
            item("folder.new", tx!("Nuova cartella…", "New folder…"), Some("Cmd+Shift+N"), folder),
            item("open", tx!("Apri cartella…", "Open folder…"), Some("Cmd+O"), true),
            Node::Sub(tx!("Apri recenti", "Open recent").into(), recent),
            Node::Sub(tx!("Apri con", "Open with").into(), open_with),
            item("reveal", if mac { tx!("Mostra nel Finder", "Reveal in Finder") } else { tx!("Mostra nella cartella", "Show in folder") }, Some("Cmd+R"), has),
            Node::Sep,
            item("ingest", tx!("Importa da scheda…", "Import from card…"), Some("Cmd+Shift+I"), true),
            item("archive.open", tx!("Apri archivio ZIP/CBZ…", "Open ZIP/CBZ archive…"), None, true),
            item("collection.open", tx!("Apri collezione…", "Open collection…"), None, true),
            item("collection.save", tx!("Salva selezione come collezione…", "Save selection as collection…"), None, !self.selection.is_empty()),
            Node::Sep,
            item("export", tx!("Esporta…", "Export…"), Some("Cmd+Shift+E"), has),
            item("sheet", tx!("Contact sheet PDF…", "PDF contact sheet…"), None, has),
            item("gallery", tx!("Galleria web…", "Web gallery…"), None, has),
            item("print", tx!("Stampa…", "Print…"), Some("Cmd+P"), has),
            Node::Sep,
            Node::Sub(tx!("Invia a", "Send to").into(), self.upload_menu(has)),
            item("upload.last", tx!("Invia all'ultimo server usato", "Send to the last server used"), Some("Cmd+Shift+U"), has && self.upload.last.is_some()),
            item("upload.queue", tx!("Coda di invio…", "Upload queue…"), None, true),
            Node::Sep,
            item("copy.to", tx!("Copia in…", "Copy to…"), None, has),
            item("move.to", tx!("Sposta in…", "Move to…"), None, has),
            item("trash", tx!("Sposta nel cestino", "Move to trash"), Some("Cmd+Backspace"), has),
        ];
        if !mac {
            file.push(Node::Sep);
            file.push(item("quit", tx!("Esci", "Exit"), Some("Cmd+Q"), true));
        }

        let mut edit = vec![
            item("undo", tx!("Annulla", "Undo"), Some("Cmd+Z"), !self.undo.is_empty()),
            item("redo", tx!("Ripeti", "Redo"), Some("Cmd+Shift+Z"), !self.redo.is_empty()),
            Node::Sep,
            item("select.all", tx!("Seleziona tutto", "Select all"), Some("Cmd+A"), !self.view.is_empty()),
            item("select.none", tx!("Deseleziona", "Deselect"), Some("Cmd+D"), has),
            item("select.invert", tx!("Inverti selezione", "Invert selection"), Some("Cmd+Shift+A"), !self.view.is_empty()),
            Node::Sep,
            item("meta.copy", tx!("Copia metadati", "Copy metadata"), Some("Cmd+Shift+C"), has),
            item("meta.paste", tx!("Incolla metadati", "Paste metadata"), Some("Cmd+Shift+V"), has && self.clip_meta_ready()),
            item("templates", tx!("Modelli metadati…", "Metadata templates…"), Some("Cmd+Alt+T"), true),
            item("meta.import_xmp", tx!("Importa metadati da XMP…", "Import metadata from XMP…"), None, has),
            Node::Sep,
            item("rotate.ccw", tx!("Ruota a sinistra", "Rotate left"), Some("Cmd+BracketLeft"), has),
            item("rotate.cw", tx!("Ruota a destra", "Rotate right"), Some("Cmd+BracketRight"), has),
            Node::Sep,
            item("search", tx!("Trova…", "Find…"), Some("Cmd+F"), true),
        ];
        if !mac {
            edit.push(Node::Sep);
            edit.push(item("settings", tx!("Impostazioni…", "Settings…"), Some("Cmd+Comma"), true));
        }

        let sorts: Vec<Node> = Sort::ALL.iter().map(|&s| check(format!("sort {}", s.id()), s.label(), None, true, self.prefs.sort == s)).collect();
        let fullscreen = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let style = self.prefs.grid_style;
        let view = vec![
            item("nav.back", tx!("Indietro", "Back"), Some("Cmd+Alt+Left"), !self.nav.back.is_empty()),
            item("nav.forward", tx!("Avanti", "Forward"), Some("Cmd+Alt+Right"), !self.nav.forward.is_empty()),
            item("nav.up", tx!("Cartella superiore", "Enclosing folder"), Some("Cmd+Up"), self.folder.as_ref().and_then(|f| f.parent()).is_some()),
            Node::Sep,
            check("view.grid", tx!("Griglia", "Grid"), Some("Cmd+1"), true, self.mode == Mode::Grid),
            check("view.viewer", tx!("Visore", "Viewer"), Some("Cmd+2"), true, self.mode == Mode::Viewer),
            check("view.compare", tx!("Confronto", "Compare"), Some("Cmd+3"), true, self.mode == Mode::Compare),
            check("fullscreen", tx!("Schermo intero", "Full screen"), Some(if mac { "Cmd+Ctrl+F" } else { "F11" }), true, fullscreen),
            Node::Sep,
            item("zoom.fit", tx!("Adatta alla finestra", "Fit in window"), Some("Cmd+0"), has),
            item("zoom.100", tx!("Zoom 100%", "Zoom 100%"), Some("Cmd+Alt+0"), has),
            item("thumbs.bigger", tx!("Miniature più grandi", "Larger thumbnails"), Some("Cmd+Equal"), true),
            item("thumbs.smaller", tx!("Miniature più piccole", "Smaller thumbnails"), Some("Cmd+Minus"), true),
            Node::Sub(tx!("Ordina per", "Sort by").into(), sorts),
            Node::Sub(
                tx!("Stile griglia", "Grid style").into(),
                vec![
                    check("style thumbs", tx!("Miniature", "Thumbnails"), Some("Cmd+Alt+Shift+1"), true, style == super::layout::GridStyle::Thumbs),
                    check("style details", tx!("Dettagli", "Details"), Some("Cmd+Alt+Shift+2"), true, style == super::layout::GridStyle::Details),
                    check("style list", tx!("Elenco", "List"), Some("Cmd+Alt+Shift+3"), true, style == super::layout::GridStyle::List),
                ],
            ),
            check("dirs", tx!("Mostra cartelle nella griglia", "Show folders in the grid"), None, true, self.prefs.show_dirs),
            Node::Sep,
            check("loupe", tx!("Lente 100%", "100% loupe"), Some("L"), true, self.loupe),
            check("clipping", tx!("Luci/ombre bruciate", "Clipped highlights/shadows"), Some("J"), true, self.show_clip),
            check("peaking", "Focus peaking", Some("P"), true, self.show_peak),
            Node::Sub(
                "Overlay".into(),
                vec![
                    check("osd 0", tx!("Nessuno", "None"), None, true, self.prefs.osd_level == 0),
                    check("osd 1", tx!("Nome e posizione", "Name and position"), None, true, self.prefs.osd_level == 1),
                    check("osd 2", tx!("Modello (Impostazioni)", "Template (Settings)"), None, true, self.prefs.osd_level == 2),
                ],
            ),
            Node::Sub(
                tx!("Foto 3D (MPO/JPS)", "3D photos (MPO/JPS)").into(),
                {
                    let st = crate::decode::STEREO.load(std::sync::atomic::Ordering::Relaxed);
                    vec![
                        check("stereo 0", tx!("Solo occhio sinistro", "Left eye only"), None, true, st == 0),
                        check("stereo 1", tx!("Anaglifo rosso/ciano", "Red/cyan anaglyph"), None, true, st == 1),
                        check("stereo 2", tx!("Affiancate", "Side by side"), None, true, st == 2),
                    ]
                },
            ),
            Node::Sep,
            check("slideshow", tx!("Slideshow", "Slideshow"), Some("S"), has, self.slideshow.is_some()),
            item("random", tx!("Foto casuale", "Random photo"), Some("R"), !self.view.is_empty()),
            Node::Sep,
            check("theme.light", tx!("Tema chiaro", "Light theme"), None, true, self.prefs.light_theme),
            check("monitor.color", tx!("Colori del monitor (ICC)", "Monitor colours (ICC)"), None, true, self.prefs.monitor_color),
            Node::Sub(
                tx!("Lingua", "Language").into(),
                vec![
                    check("lang auto", tx!("Automatica (sistema)", "Automatic (system)"), None, true, lang == "auto"),
                    check("lang it", "Italiano", None, true, lang == "it"),
                    check("lang en", "English", None, true, lang == "en"),
                ],
            ),
        ];

        let stacks = vec![
            check("stacks", tx!("Raggruppa raffiche in pile", "Group bursts into stacks"), Some("Cmd+G"), folder, self.stacks),
            item("stacks.expand", tx!("Mostra tutte le foto", "Show all photos"), Some("Cmd+Shift+G"), self.stacks),
            Node::Sep,
            item("dupes", tx!("Duplicati, simili e raffiche…", "Duplicates, similar and bursts…"), None, folder),
        ];

        let m = self.current().and_then(|i| self.metas.get(&i)).copied().unwrap_or_default();
        let mut label = Vec::new();
        for (r, txt) in [(0i8, tx!("Nessuna valutazione", "No rating")), (1, "★"), (2, "★★"), (3, "★★★"), (4, "★★★★"), (5, "★★★★★")] {
            const KEYS: [&str; 6] = ["0", "1", "2", "3", "4", "5"];
            label.push(check(format!("rating.set {r}"), txt, Some(KEYS[r as usize]), has, has && m.rating == r));
        }
        label.push(check("reject", tx!("Scarta", "Reject"), Some("X"), has, has && m.rating < 0));
        label.push(item("rating.up", tx!("Aumenta valutazione", "Increase rating"), Some("BracketRight"), has));
        label.push(item("rating.down", tx!("Diminuisci valutazione", "Decrease rating"), Some("BracketLeft"), has));
        label.push(Node::Sep);
        for (l, key) in crate::meta::Label::ALL.into_iter().zip(["6", "7", "8", "9", "Shift+9"]) {
            label.push(check(format!("label.set {}", l.xmp_name().to_lowercase()), l.name(), Some(key), has, has && m.label == Some(l)));
        }
        label.push(item("label.set none", tx!("Nessuna etichetta", "No label"), None, has));
        label.push(Node::Sep);
        label.push(check("tag.toggle", "Tag", Some("T"), has, has && m.tagged));

        let scripts: Vec<Node> = {
            let mut v: Vec<Node> = super::auto::script_names().into_iter().map(|n| item(format!("script {n}"), n, None, true)).collect();
            if !v.is_empty() {
                v.push(Node::Sep);
            }
            v.push(item("scripts", tx!("Gestisci script…", "Manage scripts…"), None, true));
            v
        };
        let tools = vec![
            item("rename", tx!("Rinomina in batch…", "Batch rename…"), Some("Cmd+Shift+R"), has),
            item("develop", tx!("Sviluppa RAW (100% reale)", "Develop RAW (true 100%)"), Some("D"), raw),
            item("timeshift", tx!("Correggi data/ora…", "Adjust date/time…"), None, has),
            item("gpx", tx!("Geotagga da traccia GPX…", "Geotag from GPX track…"), None, folder),
            Node::Sep,
            check("hotfolder", tx!("Cartella attiva (tethering)", "Hot folder (tethering)"), None, folder, self.auto.hot.is_some()),
            Node::Sub("Script".into(), scripts),
            item("index", tx!("Librerie e indice…", "Libraries and index…"), None, true),
            item("cache.clear", tx!("Svuota cache miniature", "Clear thumbnail cache"), None, true),
            Node::Sep,
            item("palette", tx!("Comandi…", "Commands…"), Some("Cmd+K"), true),
            item("shortcuts", tx!("Scorciatoie da tastiera…", "Keyboard shortcuts…"), None, true),
        ];

        let mut spaces: Vec<Node> = super::workspace::builtin()
            .into_iter()
            .chain(self.prefs.workspaces.clone())
            .enumerate()
            .map(|(n, w)| {
                const KEYS: [&str; 9] = ["Cmd+Alt+1", "Cmd+Alt+2", "Cmd+Alt+3", "Cmd+Alt+4", "Cmd+Alt+5", "Cmd+Alt+6", "Cmd+Alt+7", "Cmd+Alt+8", "Cmd+Alt+9"];
                item(format!("workspace {n}"), w.name, KEYS.get(n).copied(), true)
            })
            .collect();
        spaces.push(Node::Sep);
        spaces.push(item("workspace.save", tx!("Salva spazio di lavoro…", "Save workspace…"), None, true));
        let mut window = vec![
            Node::Sub(tx!("Spazi di lavoro", "Workspaces").into(), spaces),
            item("workspace.reset", tx!("Reimposta spazio di lavoro", "Reset workspace"), None, true),
            Node::Sep,
            check("panel.folders", tx!("Colonna sinistra", "Left column"), None, true, self.prefs.show_folders),
            check("panel.info", tx!("Colonna destra", "Right column"), Some("I"), true, self.prefs.show_info),
            item("panels.toggle", tx!("Mostra/nascondi pannelli", "Show/hide panels"), Some("Tab"), true),
            Node::Sep,
        ];
        for p in super::layout::Pane::ALL {
            let key = match p {
                super::layout::Pane::Metadata => Some("Cmd+I"),
                super::layout::Pane::Keywords => Some("Cmd+Shift+K"),
                super::layout::Pane::Map => Some("Cmd+Alt+M"),
                _ => None,
            };
            window.push(check(format!("pane {}", p.id()), p.title(), key, true, self.prefs.layout.contains(p)));
        }

        let mut help = vec![
            item("help", tx!("Guida di Lucida", "Lucida help"), Some("F1"), true),
            item("shortcuts", tx!("Scorciatoie da tastiera", "Keyboard shortcuts"), None, true),
            item("report", tx!("Segnala un problema…", "Report an issue…"), None, true),
        ];
        if !mac {
            help.push(Node::Sep);
            help.push(item("about", tx!("Informazioni su Lucida", "About Lucida"), None, true));
        }

        vec![
            TopMenu { title: "File".into(), nodes: file },
            TopMenu { title: tx!("Modifica", "Edit").into(), nodes: edit },
            TopMenu { title: tx!("Vista", "View").into(), nodes: view },
            TopMenu { title: tx!("Pile", "Stacks").into(), nodes: stacks },
            TopMenu { title: tx!("Etichetta", "Label").into(), nodes: label },
            TopMenu { title: tx!("Strumenti", "Tools").into(), nodes: tools },
            TopMenu { title: tx!("Finestra", "Window").into(), nodes: window },
            TopMenu { title: tx!("Aiuto", "Help").into(), nodes: help },
        ]
    }

    /// Right-click on a photo (grid, filmstrip, viewer): acts on the selection.
    pub(crate) fn photo_menu(&self) -> Vec<Node> {
        let has = self.current().is_some();
        let raw = self.current().is_some_and(|i| self.items[i].raw.is_some());
        let mac = cfg!(target_os = "macos");
        let m = self.current().and_then(|i| self.metas.get(&i)).copied().unwrap_or_default();
        let dest = |how: &str, other: &'static str, other_label: &str| {
            let mut v: Vec<Node> = self.prefs.sort_dests.iter().map(|d| item(format!("transfer {how} {}", d.display()), d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string()), None, has)).collect();
            if !v.is_empty() {
                v.push(Node::Sep);
            }
            v.push(item(other, other_label, None, has));
            v
        };
        let mut open_with = vec![item("open.with", tx!("App predefinita", "Default app"), None, has)];
        for (n, e) in self.prefs.editors.iter().enumerate() {
            open_with.push(item(format!("editor {n}"), e.name.clone(), None, has));
        }
        let mut rating: Vec<Node> = (0..=5i8).map(|r| check(format!("rating.set {r}"), if r == 0 { tx!("Nessuna", "None").to_string() } else { "★".repeat(r as usize) }, None, has, m.rating == r)).collect();
        rating.push(check("reject", tx!("Scarta", "Reject"), None, has, m.rating < 0));
        let mut label: Vec<Node> = crate::meta::Label::ALL.into_iter().map(|l| check(format!("label.set {}", l.xmp_name().to_lowercase()), l.name(), None, has, m.label == Some(l))).collect();
        label.push(item("label.set none", tx!("Nessuna", "None"), None, has));
        let mut templates: Vec<Node> = self.metaui.templates.iter().enumerate().map(|(n, t)| item(format!("template.apply {n}"), t.name.clone(), None, has)).collect();
        if templates.is_empty() {
            templates.push(item("templates", tx!("Crea un modello…", "Create a template…"), None, true));
        }
        // Presets export straight away in the background (quick export).
        let mut export: Vec<Node> = self.all_export_presets().into_iter().enumerate().map(|(n, p)| item(format!("export.run {n}"), p.name, None, has)).collect();
        if !export.is_empty() {
            export.push(Node::Sep);
        }
        export.push(item("export", tx!("Esporta…", "Export…"), None, has));
        vec![
            item("view.viewer", tx!("Apri", "Open"), None, has),
            Node::Sub(tx!("Apri con", "Open with").into(), open_with),
            item("reveal", if mac { tx!("Mostra nel Finder", "Reveal in Finder") } else { tx!("Mostra nella cartella", "Show in folder") }, None, has),
            item("copy.path", tx!("Copia percorso", "Copy path"), None, has),
            Node::Sep,
            item("rename", tx!("Rinomina…", "Rename…"), None, has),
            Node::Sub(tx!("Sposta in", "Move to").into(), dest("move", "move.to", tx!("Altra cartella…", "Other folder…"))),
            Node::Sub(tx!("Copia in", "Copy to").into(), dest("copy", "copy.to", tx!("Altra cartella…", "Other folder…"))),
            item("trash", tx!("Sposta nel cestino", "Move to trash"), None, has),
            Node::Sep,
            Node::Sub(tx!("Valutazione", "Rating").into(), rating),
            Node::Sub(tx!("Etichetta", "Label").into(), label),
            check("tag.toggle", "Tag", None, has, m.tagged),
            Node::Sub(
                tx!("Ruota", "Rotate").into(),
                vec![item("rotate.ccw", tx!("A sinistra", "Left"), None, has), item("rotate.cw", tx!("A destra", "Right"), None, has)],
            ),
            Node::Sep,
            item("meta.copy", tx!("Copia metadati", "Copy metadata"), None, has),
            item("meta.paste", tx!("Incolla metadati", "Paste metadata"), None, has && self.clip_meta_ready()),
            Node::Sub(tx!("Applica modello", "Apply template").into(), templates),
            Node::Sub(tx!("Esporta con", "Export with").into(), export),
            Node::Sub(tx!("Invia a", "Send to").into(), self.upload_menu(has)),
            Node::Sep,
            item("stacks", if self.stacks { tx!("Mostra tutte le foto", "Show all photos") } else { tx!("Raggruppa raffiche", "Group bursts") }, None, true),
            item("develop", tx!("Sviluppa RAW", "Develop RAW"), None, raw),
        ]
    }

    /// Right-click on the empty part of the grid.
    pub(crate) fn grid_menu(&self) -> Vec<Node> {
        let folder = self.folder.is_some();
        let sorts: Vec<Node> = Sort::ALL.iter().map(|&s| check(format!("sort {}", s.id()), s.label(), None, true, self.prefs.sort == s)).collect();
        vec![
            item("folder.new", tx!("Nuova cartella…", "New folder…"), None, folder),
            item("select.all", tx!("Seleziona tutto", "Select all"), None, !self.view.is_empty()),
            Node::Sub(tx!("Ordina per", "Sort by").into(), sorts),
            item("thumbs.bigger", tx!("Miniature più grandi", "Larger thumbnails"), None, true),
            item("thumbs.smaller", tx!("Miniature più piccole", "Smaller thumbnails"), None, true),
            Node::Sep,
            item("reload", tx!("Aggiorna", "Refresh"), None, folder),
            item("reveal.folder", if cfg!(target_os = "macos") { tx!("Mostra cartella nel Finder", "Reveal folder in Finder") } else { tx!("Apri cartella nel sistema", "Open folder in the system") }, None, folder),
        ]
    }

    /// Right-click on a folder (tree, favourites, recent).
    pub(crate) fn folder_menu(&self, dir: &std::path::Path) -> Vec<Node> {
        let p = dir.display().to_string();
        let has = !self.selection.is_empty();
        let fav = self.prefs.favorites.iter().any(|f| f == dir);
        vec![
            item(format!("open {p}"), tx!("Apri", "Open"), None, true),
            item(format!("window.open {p}"), tx!("Apri in una nuova finestra", "Open in a new window"), None, true),
            item(format!("reveal.path {p}"), if cfg!(target_os = "macos") { tx!("Mostra nel Finder", "Reveal in Finder") } else { tx!("Mostra nella cartella", "Show in folder") }, None, true),
            item(format!("copy.text {p}"), tx!("Copia percorso", "Copy path"), None, true),
            Node::Sep,
            item(format!("transfer move {p}"), tx!("Sposta qui le foto selezionate", "Move selected photos here"), None, has),
            item(format!("transfer copy {p}"), tx!("Copia qui le foto selezionate", "Copy selected photos here"), None, has),
            Node::Sep,
            item(format!("{} {p}", if fav { "fav.remove" } else { "fav.add" }), if fav { tx!("Rimuovi dai preferiti", "Remove from favourites") } else { tx!("Aggiungi ai preferiti", "Add to favourites") }, None, true),
            item(format!("sortdest.add {p}"), tx!("Aggiungi allo smistamento", "Add to sort destinations"), None, !self.prefs.sort_dests.iter().any(|d| d == dir)),
            item(format!("library.add {p}"), tx!("Aggiungi alle librerie indicizzate", "Add to indexed libraries"), None, !self.prefs.libraries.iter().any(|d| d == dir)),
        ]
    }

    /// Shows `nodes` as the right-click menu of `resp` and runs the choice.
    pub(super) fn context_menu(&mut self, resp: &egui::Response, nodes: impl FnOnce(&Self) -> Vec<Node>) {
        let mut run = None;
        let mut nodes = Some(nodes);
        resp.context_menu(|ui| {
            if let Some(f) = nodes.take() {
                let n = f(self);
                draw_nodes(ui, &n, &mut run);
            }
        });
        if let Some(id) = run {
            self.menu_run(&id);
        }
    }

    /// The in-window bar (Windows, Linux, and macOS when the native bar is not available).
    pub(super) fn menu_bar(&mut self, ui: &mut Ui) {
        let model = self.menu_model();
        let mut run = None;
        egui::MenuBar::new().ui(ui, |ui| {
            for m in &model {
                ui.menu_button(&m.title, |ui| draw_nodes(ui, &m.nodes, &mut run));
            }
        });
        if let Some(id) = run {
            self.menu_run(&id);
        }
    }

    /// Keys with a modifier (or function keys) of every menu entry, so the in-window bar and the
    /// keyboard always agree. Bare keys stay with `handle_keys`, which knows their context.
    /// Returns true when a key was used.
    pub(super) fn menu_keys(&mut self, ctx: &egui::Context) -> bool {
        let mut all = Vec::new();
        for m in self.menu_model() {
            entries(&m.nodes, &mut all);
        }
        let mut keyed: Vec<(egui::KeyboardShortcut, Entry)> = all
            .into_iter()
            .filter_map(|e| {
                let k = e.key?;
                let modified = k.contains("Cmd") || k.contains("Ctrl") || k.contains("Alt");
                let function = k.len() >= 2 && k.starts_with('F') && k[1..].chars().all(|c| c.is_ascii_digit());
                if !(modified || function) {
                    return None;
                }
                Some((shortcut(k)?, e))
            })
            .collect();
        // Most modifiers first: Cmd+Shift+Z must win over Cmd+Z.
        keyed.sort_by_key(|(s, _)| std::cmp::Reverse(u8::from(s.modifiers.shift) + u8::from(s.modifiers.alt) + u8::from(s.modifiers.ctrl) + u8::from(s.modifiers.command)));
        for (s, e) in keyed {
            if ctx.input_mut(|i| i.consume_shortcut(&s)) {
                if e.enabled {
                    self.menu_run(&e.id);
                }
                return true;
            }
        }
        false
    }

    /// Runs a menu choice; errors go to the status bar.
    pub(super) fn menu_run(&mut self, id: &str) {
        let ctx = self.ctx.clone();
        if let Err(e) = self.run_action(id, &ctx) {
            self.status = e;
        }
    }
}

/// Draws menu nodes into an open egui menu, collecting the chosen action.
pub fn draw_nodes(ui: &mut Ui, nodes: &[Node], run: &mut Option<String>) {
    ui.set_min_width(230.0);
    for n in nodes {
        match n {
            Node::Sep => {
                ui.separator();
            }
            Node::Sub(title, children) => {
                ui.menu_button(title, |ui| draw_nodes(ui, children, run));
            }
            Node::Item(e) => {
                let text = match e.checked {
                    Some(true) => format!("✓  {}", e.label),
                    Some(false) => format!("    {}", e.label),
                    None => e.label.clone(),
                };
                let mut b = egui::Button::new(text);
                if let Some(k) = e.key {
                    b = b.shortcut_text(RichText::new(key_text(k)).color(theme::TEXT_DIM()));
                }
                if ui.add_enabled(e.enabled, b).clicked() {
                    *run = Some(e.id.clone());
                    ui.close();
                }
            }
        }
    }
}

/// Every entry of a model, flattened (for the native bar state and the tests).
pub fn entries(nodes: &[Node], out: &mut Vec<Entry>) {
    for n in nodes {
        match n {
            Node::Item(e) => out.push(e.clone()),
            Node::Sub(_, c) => entries(c, out),
            Node::Sep => {}
        }
    }
}
