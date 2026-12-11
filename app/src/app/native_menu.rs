//! The macOS menu bar, built from the same model as the in-window bar ([`super::menu`]).
//!
//! Adapted from PhotoSplice's `native_menu.rs` (MIT OR Apache-2.0): `muda` with default features
//! off is AppKit only, no GTK. The bar is rebuilt when its structure changes (labels, recent
//! folders, language) and otherwise only enabled/checked states are pushed.

use std::collections::HashMap;

use muda::accelerator::Accelerator;
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use super::menu::{Entry, Node, TopMenu};

pub struct NativeMenu {
    menu: Menu,
    events: std::sync::mpsc::Receiver<MenuEvent>,
    normal: HashMap<String, MenuItem>,
    checkable: HashMap<String, CheckMenuItem>,
    state: HashMap<String, (bool, Option<bool>)>,
    shape: u64,
}

/// Fingerprint of the structure: ids, labels, keys, checkability.
fn shape_of(model: &[TopMenu]) -> u64 {
    use std::hash::{Hash, Hasher};
    fn walk(nodes: &[Node], h: &mut std::collections::hash_map::DefaultHasher) {
        for n in nodes {
            match n {
                Node::Sep => 0u8.hash(h),
                Node::Sub(t, c) => {
                    t.hash(h);
                    walk(c, h);
                    1u8.hash(h);
                }
                Node::Item(e) => {
                    e.id.hash(h);
                    e.label.hash(h);
                    e.key.hash(h);
                    e.checked.is_some().hash(h);
                }
            }
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for m in model {
        m.title.hash(&mut h);
        walk(&m.nodes, &mut h);
    }
    h.finish()
}

/// Only keys with a modifier (or function keys) become key equivalents: a bare "1" or "L" would be
/// taken from text fields by AppKit. Those stay with egui's own key handling.
fn accelerator(key: Option<&str>) -> Option<Accelerator> {
    let k = key?;
    let has_modifier = k.contains('+') && !k.starts_with("Shift+");
    let function = k.len() >= 2 && k.starts_with('F') && k[1..].chars().all(|c| c.is_ascii_digit());
    if !(has_modifier || function) {
        return None;
    }
    let s = k.replace("Cmd", "Super").replace("Ctrl", "Control");
    s.parse::<Accelerator>().ok()
}

const APP_QUIT: &str = "quit";

#[cfg(test)]
/// For the tests: a key that should be a native key equivalent and is understood by AppKit/muda.
pub(crate) fn native_key_ok(key: &str) -> bool {
    let modified = key.contains("Cmd") || key.contains("Ctrl") || key.contains("Alt");
    !modified || accelerator(Some(key)).is_some()
}

impl NativeMenu {
    pub fn install(model: &[TopMenu], ctx: &egui::Context) -> Option<Self> {
        let (tx, events) = std::sync::mpsc::channel();
        let wake = ctx.clone();
        // egui sleeps while idle: wake it, or a mouse choice would wait for the next input event.
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = tx.send(event);
            wake.request_repaint();
        }));
        let mut this = Self { menu: Menu::new(), events, normal: HashMap::new(), checkable: HashMap::new(), state: HashMap::new(), shape: shape_of(model) };
        if this.build(model).is_err() {
            return None;
        }
        this.menu.init_for_nsapp();
        Some(this)
    }

    fn build(&mut self, model: &[TopMenu]) -> muda::Result<()> {
        self.normal.clear();
        self.checkable.clear();
        self.state.clear();
        let app_menu = Submenu::new("Lucida", true);
        let about = MenuItem::with_id("about", tx!("Informazioni su Lucida", "About Lucida"), true, None);
        app_menu.append(&about)?;
        self.normal.insert("about".into(), about);
        app_menu.append(&PredefinedMenuItem::separator())?;
        let settings = MenuItem::with_id("settings", tx!("Impostazioni…", "Settings…"), true, accelerator(Some("Cmd+Comma")));
        app_menu.append(&settings)?;
        self.normal.insert("settings".into(), settings);
        app_menu.append(&PredefinedMenuItem::separator())?;
        app_menu.append(&PredefinedMenuItem::services(None))?;
        app_menu.append(&PredefinedMenuItem::separator())?;
        app_menu.append(&PredefinedMenuItem::hide(Some(tx!("Nascondi Lucida", "Hide Lucida"))))?;
        app_menu.append(&PredefinedMenuItem::hide_others(None))?;
        app_menu.append(&PredefinedMenuItem::show_all(None))?;
        app_menu.append(&PredefinedMenuItem::separator())?;
        let quit = MenuItem::with_id(APP_QUIT, tx!("Esci da Lucida", "Quit Lucida"), true, accelerator(Some("Cmd+Q")));
        app_menu.append(&quit)?;
        self.normal.insert(APP_QUIT.into(), quit);
        self.menu.append(&app_menu)?;
        for m in model {
            let sub = Submenu::new(&m.title, true);
            self.fill(&sub, &m.nodes)?;
            self.menu.append(&sub)?;
            if m.title == tx!("Finestra", "Window") {
                sub.append(&PredefinedMenuItem::separator())?;
                sub.append(&PredefinedMenuItem::minimize(None))?;
                sub.append(&PredefinedMenuItem::maximize(None))?;
                sub.set_as_windows_menu_for_nsapp();
            }
            if m.title == tx!("Aiuto", "Help") {
                sub.set_as_help_menu_for_nsapp();
            }
        }
        Ok(())
    }

    fn fill(&mut self, parent: &Submenu, nodes: &[Node]) -> muda::Result<()> {
        for n in nodes {
            match n {
                Node::Sep => parent.append(&PredefinedMenuItem::separator())?,
                Node::Sub(title, children) => {
                    let sub = Submenu::new(title, true);
                    self.fill(&sub, children)?;
                    parent.append(&sub)?;
                }
                Node::Item(e) => self.add(parent, e)?,
            }
        }
        Ok(())
    }

    fn add(&mut self, parent: &Submenu, e: &Entry) -> muda::Result<()> {
        // The app menu owns these; an id appearing twice keeps its first place.
        if self.normal.contains_key(&e.id) || self.checkable.contains_key(&e.id) {
            return Ok(());
        }
        let label = match e.key {
            // Keys AppKit cannot show (bare letters) go after a tab, as a hint.
            Some(k) if accelerator(Some(k)).is_none() => format!("{}\t{}", e.label, super::menu::key_text(k)),
            _ => e.label.clone(),
        };
        let acc = accelerator(e.key);
        match e.checked {
            Some(on) => {
                let i = CheckMenuItem::with_id(&e.id, label, e.enabled, on, acc);
                parent.append(&i)?;
                self.checkable.insert(e.id.clone(), i);
            }
            None => {
                let i = MenuItem::with_id(&e.id, label, e.enabled, acc);
                parent.append(&i)?;
                self.normal.insert(e.id.clone(), i);
            }
        }
        self.state.insert(e.id.clone(), (e.enabled, e.checked));
        Ok(())
    }

    /// Per frame: rebuild when the structure changed, else push the states that moved.
    pub fn sync(&mut self, model: &[TopMenu]) {
        let shape = shape_of(model);
        if shape != self.shape {
            for _ in 0..self.menu.items().len() {
                let _ = self.menu.remove_at(0);
            }
            let _ = self.build(model);
            self.menu.init_for_nsapp();
            self.shape = shape;
            return;
        }
        let mut all = Vec::new();
        for m in model {
            super::menu::entries(&m.nodes, &mut all);
        }
        for e in all {
            let Some(cached) = self.state.get_mut(&e.id) else { continue };
            if cached.0 != e.enabled {
                if let Some(i) = self.normal.get(&e.id) {
                    i.set_enabled(e.enabled);
                } else if let Some(i) = self.checkable.get(&e.id) {
                    i.set_enabled(e.enabled);
                }
                cached.0 = e.enabled;
            }
            if cached.1 != e.checked
                && let (Some(i), Some(on)) = (self.checkable.get(&e.id), e.checked)
            {
                i.set_checked(on);
                cached.1 = e.checked;
            }
        }
    }

    /// Clicks since the last frame, as action ids.
    pub fn take_events(&self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            out.push(ev.id.0);
        }
        out
    }
}
