//! Rhai scripts (pure Rust; replaces Geeqie's Lua). A script reads a snapshot of the shown photos
//! and queues actions, which the app runs afterwards on the UI thread.
//!
//! API: `items()` → array of maps {path, name, rating, label, tagged, date}; `current()` → map or ();
//! `selection()` → array of paths; `action("rating.set 3")`; `select(path)`; `log(text)`.

use std::sync::{Arc, Mutex};

use rhai::{Array, Dynamic, Engine, Map};

#[derive(Clone, Debug, Default)]
pub struct Photo {
    pub path: String,
    pub name: String,
    pub rating: i64,
    pub label: String,
    pub tagged: bool,
    pub date: String,
}

#[derive(Default)]
pub struct Outcome {
    pub actions: Vec<String>,
    pub log: Vec<String>,
}

fn to_map(p: &Photo) -> Dynamic {
    let mut m = Map::new();
    m.insert("path".into(), p.path.clone().into());
    m.insert("name".into(), p.name.clone().into());
    m.insert("rating".into(), p.rating.into());
    m.insert("label".into(), p.label.clone().into());
    m.insert("tagged".into(), p.tagged.into());
    m.insert("date".into(), p.date.clone().into());
    m.into()
}

pub fn run(source: &str, photos: Vec<Photo>, current: Option<usize>, selection: Vec<String>) -> Result<Outcome, String> {
    let out = Arc::new(Mutex::new(Outcome::default()));
    let mut engine = Engine::new();
    engine.set_max_operations(5_000_000);
    engine.set_max_expr_depths(64, 64);
    let items: Array = photos.iter().map(to_map).collect();
    let cur = current.and_then(|c| photos.get(c)).map(to_map).unwrap_or(Dynamic::UNIT);
    let sel: Array = selection.into_iter().map(Dynamic::from).collect();
    engine.register_fn("items", move || items.clone());
    engine.register_fn("current", move || cur.clone());
    engine.register_fn("selection", move || sel.clone());
    let o = out.clone();
    engine.register_fn("action", move |a: &str| o.lock().map(|mut g| g.actions.push(a.to_string())).unwrap_or(()));
    let o = out.clone();
    engine.register_fn("select", move |p: &str| o.lock().map(|mut g| g.actions.push(format!("select {p}"))).unwrap_or(()));
    let o = out.clone();
    engine.register_fn("log", move |s: &str| o.lock().map(|mut g| g.log.push(s.to_string())).unwrap_or(()));
    let o = out.clone();
    engine.on_print(move |s| {
        if let Ok(mut g) = o.lock() {
            g.log.push(s.to_string());
        }
    });
    engine.run(source).map_err(|e| e.to_string())?;
    drop(engine);
    let mut g = out.lock().map_err(|_| tx!("script interrotto", "script stopped").to_string())?;
    Ok(std::mem::take(&mut *g))
}

pub const EXAMPLE: &str = r#"// Esempio: seleziona le foto con almeno 4 stelle e mettile in verde.
let n = 0;
for p in items() {
    if p.rating >= 4 {
        select(p.path);
        n += 1;
    }
}
action("label.set green");
log(`${n} foto con 4+ stelle etichettate in verde`);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_reads_snapshot_and_queues_actions() {
        let photos = vec![
            Photo { path: "/a.jpg".into(), name: "a.jpg".into(), rating: 5, ..Default::default() },
            Photo { path: "/b.jpg".into(), name: "b.jpg".into(), rating: 1, ..Default::default() },
        ];
        let o = run(EXAMPLE, photos, Some(0), vec![]).unwrap();
        assert_eq!(o.actions, vec!["select /a.jpg".to_string(), "label.set green".into()]);
        assert_eq!(o.log, vec!["1 foto con 4+ stelle etichettate in verde".to_string()]);
        assert!(run("loop {}", vec![], None, vec![]).is_err(), "runaway scripts stop");
    }
}
