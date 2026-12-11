//! Phase E: workspaces, custom keyboard shortcuts, burst stacks, script hooks.

use std::collections::HashMap;

use egui::{Key, Modifiers, RichText, Ui};
use serde::{Deserialize, Serialize};

use super::metaui::RightTab;
use super::{App, Mode};
use crate::theme;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Workspace {
    pub name: String,
    /// 0 grid, 1 viewer, 2 compare.
    pub mode: u8,
    pub show_folders: bool,
    pub show_info: bool,
    /// 0 info, 1 metadata, 2 keywords, 3 map.
    pub tab: u8,
    pub thumb_size: f32,
}

pub fn builtin() -> Vec<Workspace> {
    let w = |name: &str, mode, show_folders, show_info, tab, thumb_size| Workspace { name: name.into(), mode, show_folders, show_info, tab, thumb_size };
    vec![
        w(tx!("Selezione", "Culling"), 0, true, true, 0, 170.0),
        w(tx!("Revisione", "Review"), 1, false, false, 0, 170.0),
        w(tx!("Metadati", "Metadata"), 1, false, true, 1, 170.0),
        w("Keyword", 0, true, true, 2, 140.0),
        w(tx!("Mappa", "Map"), 0, false, true, 3, 120.0),
        w(tx!("Provini grandi", "Large contact sheet"), 0, false, false, 0, 300.0),
    ]
}

/// A user shortcut: key combination (e.g. "Cmd+Shift+E", "Alt+1", "F3") → palette action.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: String,
    pub action: String,
}

pub fn parse_combo(s: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut key = None;
    for part in s.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "cmd" | "ctrl" | "command" => m.command = true,
            "shift" | "maiusc" => m.shift = true,
            "alt" | "option" => m.alt = true,
            "" => return None,
            other => {
                let mut c = other.chars();
                let cap: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
                key = Key::from_name(&cap).or_else(|| Key::from_name(part));
            }
        }
    }
    Some((m, key?))
}

pub fn combo_name(m: Modifiers, k: Key) -> String {
    let mut s = String::new();
    if m.command {
        s += "Cmd+";
    }
    if m.alt {
        s += "Alt+";
    }
    if m.shift {
        s += "Shift+";
    }
    s + k.name()
}

/// The built-in keys, shown in the shortcuts window.
pub const DEFAULT_KEYS: &[(&str, &str)] = &[
    ("Frecce · Home/End · PagSu/PagGiù", "Spostarsi"),
    ("Invio / Spazio · Esc", "Griglia ↔ visore · indietro"),
    ("0–5 · X / U", "Stelle · scarta / annulla scarto"),
    ("6 7 8 9 · Shift+9", "Etichette rosso, giallo, verde, blu · viola"),
    ("T", "Tag"),
    ("C · L · J · P · D", "Confronto · lente · luci/ombre · focus peaking · sviluppa RAW"),
    ("Z · F · S · R · O", "100% · schermo intero · slideshow · casuale · overlay"),
    ("Cmd+Z / Cmd+Shift+Z", "Annulla / ripeti"),
    ("Cmd+K", "Comandi"),
    ("Cmd+I · Cmd+Shift+K", "Metadati · keyword"),
    ("Cmd+Shift+C / V", "Copia / incolla metadati"),
    ("Cmd+F · Cmd+Shift+I", "Ricerca · importa da scheda"),
    ("Cmd+Shift+E · Cmd+P", "Esporta · stampa"),
    ("F2 · Cmd+Backspace · Cmd+[ ]", "Rinomina · cestino · ruota"),
    ("Alt+1…9", "Destinazioni dello smistamento"),
];

#[derive(Default)]
pub struct WorkspaceUi {
    pub shortcuts_open: bool,
    capture: bool,
    new_keys: String,
    new_action: String,
    pub save_name: String,
    pub save_open: bool,
}

impl App {
    pub(super) fn apply_workspace(&mut self, w: &Workspace) {
        self.mode = match w.mode {
            1 => Mode::Viewer,
            2 => Mode::Compare,
            _ => Mode::Grid,
        };
        self.prefs.show_folders = w.show_folders;
        self.prefs.show_info = w.show_info;
        self.metaui.tab = match w.tab {
            1 => RightTab::Metadata,
            2 => RightTab::Keywords,
            3 => RightTab::Map,
            _ => RightTab::Info,
        };
        self.prefs.thumb_size = w.thumb_size;
        self.scroll_grid = true;
        self.scroll_strip = true;
    }

    pub(super) fn current_workspace(&self, name: String) -> Workspace {
        Workspace {
            name,
            mode: match self.mode {
                Mode::Grid => 0,
                Mode::Viewer => 1,
                Mode::Compare => 2,
            },
            show_folders: self.prefs.show_folders,
            show_info: self.prefs.show_info,
            tab: match self.metaui.tab {
                RightTab::Info => 0,
                RightTab::Metadata => 1,
                RightTab::Keywords => 2,
                RightTab::Map => 3,
            },
            thumb_size: self.prefs.thumb_size,
        }
    }

    pub(super) fn workspace_menu(&mut self, ui: &mut Ui) {
        let all: Vec<Workspace> = builtin().into_iter().chain(self.prefs.workspaces.clone()).collect();
        ui.menu_button(tx!("Spazio di lavoro", "Workspace"), |ui| {
            for (i, w) in all.iter().enumerate() {
                let label = if i < 9 { format!("{}   Cmd+Alt+{}", w.name, i + 1) } else { w.name.clone() };
                if ui.button(label).clicked() {
                    self.apply_workspace(w);
                    ui.close();
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.workspace.save_name).hint_text("nome").desired_width(110.0));
                if ui.add_enabled(!self.workspace.save_name.trim().is_empty(), egui::Button::new(tx!("Salva attuale", "Save current"))).clicked() {
                    let name = self.workspace.save_name.trim().to_string();
                    self.prefs.workspaces.retain(|w| w.name != name);
                    let w = self.current_workspace(name);
                    self.prefs.workspaces.push(w);
                    self.workspace.save_name.clear();
                }
            });
            if !self.prefs.workspaces.is_empty() && ui.button(tx!("Elimina i miei spazi", "Delete my workspaces")).clicked() {
                self.prefs.workspaces.clear();
            }
        });
    }

    /// Cmd+Alt+1…9 recall workspaces; user shortcuts run their palette action. Returns whether a
    /// key was consumed.
    pub(super) fn custom_keys(&mut self, ctx: &egui::Context) -> bool {
        let all: Vec<Workspace> = builtin().into_iter().chain(self.prefs.workspaces.clone()).collect();
        let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (i, k) in digits.into_iter().enumerate() {
            if ctx.input_mut(|inp| inp.consume_key(Modifiers::COMMAND | Modifiers::ALT, k))
                && let Some(w) = all.get(i)
            {
                self.apply_workspace(&w.clone());
                return true;
            }
        }
        for s in self.prefs.shortcuts.clone() {
            if let Some((m, k)) = parse_combo(&s.keys)
                && ctx.input_mut(|inp| inp.consume_key(m, k))
            {
                if let Err(e) = self.run_action(&s.action, ctx) {
                    self.status = e;
                }
                return true;
            }
        }
        false
    }

    pub(super) fn shortcuts_window(&mut self, ctx: &egui::Context) {
        if !self.workspace.shortcuts_open {
            return;
        }
        if self.workspace.capture {
            let got = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } if !matches!(key, Key::Escape) => Some(combo_name(*modifiers, *key)),
                    _ => None,
                })
            });
            if let Some(c) = got {
                self.workspace.new_keys = c;
                self.workspace.capture = false;
            }
        }
        let mut open = true;
        egui::Window::new(tx!("Scorciatoie da tastiera", "Keyboard shortcuts")).open(&mut open).default_width(520.0).show(ctx, |ui| {
            ui.label(RichText::new(tx!("I MIEI TASTI (hanno la precedenza)", "MY KEYS (take precedence)")).small().color(theme::TEXT_DIM()));
            let mut remove = None;
            for (i, s) in self.prefs.shortcuts.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&s.keys).monospace());
                    ui.label("→");
                    ui.label(&s.action);
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.prefs.shortcuts.remove(i);
            }
            ui.horizontal(|ui| {
                let label = if self.workspace.capture { tx!("Premi i tasti…", "Press the keys…").to_string() } else if self.workspace.new_keys.is_empty() { tx!("Scegli tasti", "Choose keys").into() } else { self.workspace.new_keys.clone() };
                if ui.button(label).clicked() {
                    self.workspace.capture = true;
                }
                egui::ComboBox::from_id_salt("sc-action").width(220.0).selected_text(if self.workspace.new_action.is_empty() { tx!("azione…", "action…").to_string() } else { self.workspace.new_action.clone() }).show_ui(ui, |ui| {
                    for (id, label) in super::auto::ACTIONS {
                        ui.selectable_value(&mut self.workspace.new_action, id.to_string(), format!("{}  ({id})", crate::i18n::tr(label)));
                    }
                });
                let ok = !self.workspace.new_keys.is_empty() && !self.workspace.new_action.is_empty();
                if ui.add_enabled(ok, egui::Button::new(tx!("Aggiungi", "Add"))).clicked() {
                    let keys = std::mem::take(&mut self.workspace.new_keys);
                    self.prefs.shortcuts.retain(|s| s.keys != keys);
                    self.prefs.shortcuts.push(Shortcut { keys, action: std::mem::take(&mut self.workspace.new_action) });
                }
            });
            ui.separator();
            ui.label(RichText::new(tx!("TASTI PREDEFINITI", "DEFAULT KEYS")).small().color(theme::TEXT_DIM()));
            egui::Grid::new("default-keys").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                for (k, what) in DEFAULT_KEYS {
                    ui.label(RichText::new(crate::i18n::tr(k)).monospace());
                    ui.label(crate::i18n::tr(what));
                    ui.end_row();
                }
            });
        });
        if !open {
            self.workspace.shortcuts_open = false;
            self.workspace.capture = false;
        }
    }

    /// Bursts in the shown photos: items shot less than a second apart form a stack led by the
    /// first one. Returns leader → members (leader included).
    pub(super) fn compute_stacks(&self, view: &[usize]) -> HashMap<usize, Vec<usize>> {
        let mut timed: Vec<(i64, usize)> = view.iter().filter_map(|&i| self.dates.get(&i).and_then(|d| crate::similar::date_secs(d)).map(|t| (t, i))).collect();
        timed.sort();
        let mut stacks: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut cur: Vec<(i64, usize)> = Vec::new();
        let flush = |cur: &mut Vec<(i64, usize)>, stacks: &mut HashMap<usize, Vec<usize>>| {
            if cur.len() > 1 {
                stacks.insert(cur[0].1, cur.iter().map(|c| c.1).collect());
            }
            cur.clear();
        };
        for (t, i) in timed {
            if cur.last().is_some_and(|(lt, _)| t - lt > 1) {
                flush(&mut cur, &mut stacks);
            }
            cur.push((t, i));
        }
        flush(&mut cur, &mut stacks);
        stacks
    }

    /// Runs `<name>.rhai` from the scripts folder if it exists (automatic events).
    pub(super) fn run_hook(&mut self, name: &str) {
        let Some(path) = crate::paths::config_dir().map(|d| d.join("scripts").join(format!("{name}.rhai"))) else { return };
        if path.exists() {
            let ctx = self.ctx.clone();
            if let Err(e) = self.run_action(&format!("script {name}.rhai"), &ctx) {
                self.status = format!("Script {name}: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_combos_round_trip() {
        let (m, k) = parse_combo("Cmd+Shift+E").unwrap();
        assert!(m.command && m.shift && !m.alt && k == Key::E);
        assert_eq!(combo_name(m, k), "Cmd+Shift+E");
        assert_eq!(parse_combo("alt+1").map(|(m, k)| (m.alt, k)), Some((true, Key::Num1)));
        assert_eq!(parse_combo("F3").map(|(_, k)| k), Some(Key::F3));
        assert!(parse_combo("Cmd+").is_none());
    }
}

