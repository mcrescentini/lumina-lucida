//! IPTC Photo Metadata (Core + the most used Extension fields) as XMP properties, plus
//! metadata templates ("stationery pads").

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog::{self, Item};
use crate::xmp::{self, Prop, Value};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const PS: &str = "http://ns.adobe.com/photoshop/1.0/";
const CORE: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
const EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
const RIGHTS: &str = "http://ns.adobe.com/xap/1.0/rights/";
const LR: &str = "http://ns.adobe.com/lightroom/1.0/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Text,
    LangAlt,
    Bag,
    Seq,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// Stable id used in templates and settings.
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub prop: Prop,
    pub shape: Shape,
    pub multiline: bool,
}

#[allow(clippy::too_many_arguments)]
const fn f(id: &'static str, label: &'static str, group: &'static str, ns: &'static str, prefix: &'static str, name: &'static str, shape: Shape, multiline: bool) -> Field {
    Field { id, label, group, prop: Prop { ns, prefix, name }, shape, multiline }
}

pub const FIELDS: &[Field] = &[
    f("title", "Titolo", "Contenuto", DC, "dc", "title", Shape::LangAlt, false),
    f("headline", "Headline", "Contenuto", PS, "photoshop", "Headline", Shape::Text, false),
    f("description", "Didascalia", "Contenuto", DC, "dc", "description", Shape::LangAlt, true),
    f("event", "Evento", "Contenuto", EXT, "Iptc4xmpExt", "Event", Shape::LangAlt, false),
    f("persons", "Persone ritratte", "Contenuto", EXT, "Iptc4xmpExt", "PersonInImage", Shape::Bag, false),
    f("category", "Categoria", "Contenuto", PS, "photoshop", "Category", Shape::Text, false),
    f("supp_categories", "Categorie supplementari", "Contenuto", PS, "photoshop", "SupplementalCategories", Shape::Bag, false),
    f("urgency", "Urgenza (1–8)", "Contenuto", PS, "photoshop", "Urgency", Shape::Text, false),
    f("creator", "Autore", "Autore", DC, "dc", "creator", Shape::Seq, false),
    f("creator_title", "Ruolo autore", "Autore", PS, "photoshop", "AuthorsPosition", Shape::Text, false),
    f("credit", "Crediti", "Autore", PS, "photoshop", "Credit", Shape::Text, false),
    f("source", "Fonte", "Autore", PS, "photoshop", "Source", Shape::Text, false),
    f("rights", "Copyright", "Diritti", DC, "dc", "rights", Shape::LangAlt, false),
    f("usage_terms", "Condizioni d'uso", "Diritti", RIGHTS, "xmpRights", "UsageTerms", Shape::LangAlt, true),
    f("web_statement", "URL copyright", "Diritti", RIGHTS, "xmpRights", "WebStatement", Shape::Text, false),
    f("instructions", "Istruzioni", "Diritti", PS, "photoshop", "Instructions", Shape::Text, true),
    f("job_id", "ID lavoro", "Diritti", PS, "photoshop", "TransmissionReference", Shape::Text, false),
    f("sublocation", "Luogo", "Luogo", CORE, "Iptc4xmpCore", "Location", Shape::Text, false),
    f("city", "Città", "Luogo", PS, "photoshop", "City", Shape::Text, false),
    f("state", "Provincia/Regione", "Luogo", PS, "photoshop", "State", Shape::Text, false),
    f("country", "Paese", "Luogo", PS, "photoshop", "Country", Shape::Text, false),
    f("country_code", "Codice paese (ISO)", "Luogo", CORE, "Iptc4xmpCore", "CountryCode", Shape::Text, false),
    f("date_created", "Data creazione", "Luogo", PS, "photoshop", "DateCreated", Shape::Text, false),
];

pub const KEYWORDS: Field = f("keywords", "Keyword", "Keyword", DC, "dc", "subject", Shape::Bag, false);
pub const HIER_KEYWORDS: Field = f("hier_keywords", "Keyword gerarchiche", "Keyword", LR, "lr", "hierarchicalSubject", Shape::Bag, false);

/// Field label and group in the interface language.
pub fn label(f: &Field) -> &'static str {
    if !crate::i18n::en() {
        return f.label;
    }
    match f.id {
        "title" => "Title",
        "headline" => "Headline",
        "description" => "Caption",
        "event" => "Event",
        "persons" => "Persons shown",
        "category" => "Category",
        "supp_categories" => "Supplemental categories",
        "urgency" => "Urgency (1–8)",
        "creator" => "Creator",
        "creator_title" => "Creator's job title",
        "credit" => "Credit line",
        "source" => "Source",
        "rights" => "Copyright",
        "usage_terms" => "Rights usage terms",
        "web_statement" => "Copyright URL",
        "instructions" => "Instructions",
        "job_id" => "Job ID",
        "sublocation" => "Sublocation",
        "city" => "City",
        "state" => "State/Province",
        "country" => "Country",
        "country_code" => "Country code (ISO)",
        "date_created" => "Date created",
        "keywords" => "Keywords",
        _ => f.label,
    }
}

pub fn group(f: &Field) -> &'static str {
    if !crate::i18n::en() {
        return f.group;
    }
    match f.group {
        "Contenuto" => "Content",
        "Autore" => "Creator",
        "Diritti" => "Rights",
        "Luogo" => "Location",
        other => other,
    }
}

pub fn field(id: &str) -> Option<Field> {
    FIELDS.iter().chain([&KEYWORDS, &HIER_KEYWORDS]).find(|f| f.id == id).copied()
}

/// Text shown in an editor box: lists joined with ", ".
pub fn to_text(v: &Value) -> String {
    match v {
        Value::Text(s) | Value::LangAlt(s) => s.clone(),
        Value::Bag(l) | Value::Seq(l) => l.join(", "),
    }
}

/// Editor text back to a value of the field's shape (lists split on commas and semicolons).
pub fn from_text(f: &Field, text: &str) -> Value {
    let list = || text.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    match f.shape {
        Shape::Text => Value::Text(text.trim().to_string()),
        Shape::LangAlt => Value::LangAlt(text.trim().to_string()),
        Shape::Bag => Value::Bag(list()),
        Shape::Seq => Value::Seq(list()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Replace the value.
    Replace,
    /// Append: lists are merged, text is added after a space.
    Append,
    /// Remove the field.
    Clear,
    /// Remove the given entries from a list (keywords, people…).
    Remove,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Replace, Mode::Append, Mode::Clear, Mode::Remove];
    pub fn label(self) -> &'static str {
        match self {
            Mode::Replace => tx!("Sostituisci", "Replace"),
            Mode::Append => tx!("Aggiungi", "Append"),
            Mode::Clear => tx!("Svuota", "Clear"),
            Mode::Remove => tx!("Rimuovi voci", "Remove entries"),
        }
    }
}

/// One field operation, with variables (`{date}`…) still unexpanded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub field: String,
    pub mode: Mode,
    pub text: String,
}

/// Applies an operation to the current value of a field.
pub fn combine(f: &Field, current: Option<Value>, mode: Mode, new_text: &str) -> Option<Value> {
    match mode {
        Mode::Clear => None,
        Mode::Remove => {
            let drop: Vec<String> = match from_text(f, new_text) {
                Value::Bag(l) | Value::Seq(l) => l,
                Value::Text(t) | Value::LangAlt(t) => vec![t],
            };
            let keep = |l: Vec<String>| -> Vec<String> {
                l.into_iter().filter(|x| !drop.iter().any(|d| d == x || x.rsplit('|').next() == Some(d.as_str()))).collect()
            };
            match current {
                Some(Value::Bag(l)) => Some(Value::Bag(keep(l))),
                Some(Value::Seq(l)) => Some(Value::Seq(keep(l))),
                other => other,
            }
            .filter(|v| !v.is_empty())
        }
        Mode::Replace => Some(from_text(f, new_text)).filter(|v| !v.is_empty()),
        Mode::Append => {
            let add = from_text(f, new_text);
            Some(match (current, add) {
                (Some(Value::Bag(mut a)), Value::Bag(b)) | (Some(Value::Seq(mut a)), Value::Bag(b)) => {
                    for x in b {
                        if !a.contains(&x) {
                            a.push(x);
                        }
                    }
                    if f.shape == Shape::Seq { Value::Seq(a) } else { Value::Bag(a) }
                }
                (Some(Value::Seq(mut a)), Value::Seq(b)) => {
                    for x in b {
                        if !a.contains(&x) {
                            a.push(x);
                        }
                    }
                    Value::Seq(a)
                }
                (Some(Value::Text(a)), Value::Text(b)) if !a.is_empty() => Value::Text(format!("{a} {b}")),
                (Some(Value::LangAlt(a)), Value::LangAlt(b)) if !a.is_empty() => Value::LangAlt(format!("{a} {b}")),
                (_, add) => add,
            })
            .filter(|v| !v.is_empty())
        }
    }
}

/// Applies edits (variables already expanded) to an `x:xmpmeta` element. Keywords given as
/// `A|B|C` also fill `lr:hierarchicalSubject`, with the leaf `C` in `dc:subject`.
pub fn apply_edits(mut x: String, edits: &[Edit]) -> Result<String, String> {
    for e in edits {
        let Some(f) = field(&e.field) else { continue };
        if f.id == KEYWORDS.id {
            let (flat, hier) = split_keywords(&e.text);
            let cur = xmp::get(&x, f.prop);
            let new_flat = combine(&f, cur, e.mode, &flat.join(", "));
            x = xmp::set_value(&x, f.prop, new_flat.as_ref())?;
            if e.mode == Mode::Remove {
                let h = HIER_KEYWORDS;
                let cur = xmp::get(&x, h.prop);
                let new_h = combine(&h, cur, Mode::Remove, &flat.join(", "));
                x = xmp::set_value(&x, h.prop, new_h.as_ref())?;
            } else if !hier.is_empty() || e.mode != Mode::Append {
                let h = HIER_KEYWORDS;
                let cur = xmp::get(&x, h.prop);
                let new_h = combine(&h, cur, e.mode, &hier.join(", "));
                x = xmp::set_value(&x, h.prop, new_h.as_ref())?;
            }
            continue;
        }
        let cur = xmp::get(&x, f.prop);
        let new = combine(&f, cur, e.mode, &e.text);
        x = xmp::set_value(&x, f.prop, new.as_ref())?;
    }
    Ok(x)
}

/// "a, Luoghi|Italia|Roma" → flat ["a", "Roma"], hierarchical ["Luoghi|Italia|Roma"].
pub fn split_keywords(text: &str) -> (Vec<String>, Vec<String>) {
    let mut flat = Vec::new();
    let mut hier = Vec::new();
    for k in text.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        if k.contains('|') {
            let parts: Vec<&str> = k.split('|').map(str::trim).filter(|s| !s.is_empty()).collect();
            if let Some(leaf) = parts.last() {
                flat.push(leaf.to_string());
                hier.push(parts.join("|"));
            }
        } else {
            flat.push(k.to_string());
        }
    }
    (flat, hier)
}

/// Every IPTC field (and keywords) present on an item: sidecar first, then embedded XMP.
pub fn read_all(item: &Item) -> BTreeMap<&'static str, Value> {
    let mut out = BTreeMap::new();
    let mut sources: Vec<String> = Vec::new();
    if let Some(s) = &item.current_sidecar()
        && let Ok(t) = std::fs::read_to_string(s)
        && let Some(x) = crate::meta::find_xmp(t.as_bytes())
    {
        sources.push(x.to_string());
    }
    for p in [&item.jpeg, &item.other, &item.raw].into_iter().flatten() {
        if let Some(x) = embedded_xmp(p) {
            sources.push(x);
        }
    }
    for f in FIELDS.iter().chain([&KEYWORDS, &HIER_KEYWORDS]) {
        if let Some(v) = sources.iter().find_map(|x| xmp::get(x, f.prop)) {
            out.insert(f.id, v);
        }
    }
    // Older JPEGs carry IPTC-IIM only: use it for fields the XMP does not have.
    if let Some(j) = &item.jpeg
        && let Some(iim) = jpeg_head(j).and_then(|b| crate::iim::read_jpeg(&b))
    {
        for (id, v) in crate::iim::fields(&iim) {
            out.entry(id).or_insert(v);
        }
    }
    out
}

/// A single XMP property of an item as text (sidecar first, then embedded XMP).
pub fn read_prop(item: &Item, prop: xmp::Prop) -> Option<String> {
    let mut sources: Vec<String> = Vec::new();
    if let Some(s) = &item.current_sidecar()
        && let Ok(t) = std::fs::read_to_string(s)
        && let Some(x) = crate::meta::find_xmp(t.as_bytes())
    {
        sources.push(x.to_string());
    }
    for p in [&item.jpeg, &item.other, &item.raw].into_iter().flatten() {
        if let Some(x) = embedded_xmp(p) {
            sources.push(x);
        }
    }
    sources.iter().find_map(|x| xmp::get(x, prop)).map(|v| to_text(&v))
}

fn jpeg_head(p: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(p).ok()?.take(1 << 20).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn embedded_xmp(p: &Path) -> Option<String> {
    if crate::decode::is_heif(p) {
        return crate::decode::heif_xmp(&std::fs::read(p).ok()?);
    }
    use std::io::Read;
    let max = if catalog::is_raw(p) { 4 << 20 } else { 1 << 20 };
    let mut buf = Vec::new();
    std::fs::File::open(p).ok()?.take(max).read_to_end(&mut buf).ok()?;
    crate::meta::find_xmp(&buf).map(str::to_string)
}

/// A saved set of field operations ("stationery pad").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub edits: Vec<Edit>,
}

pub fn load_templates(path: &Path) -> Vec<Template> {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_templates(path: &Path, t: &[Template]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let s = serde_json::to_string_pretty(t).map_err(|e| e.to_string())?;
    crate::writer::atomic_write(path, s.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_keywords() {
        let x = xmp::empty_xmpmeta();
        let x = apply_edits(
            x,
            &[
                Edit { field: "title".into(), mode: Mode::Replace, text: "Concerto".into() },
                Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna Rossi".into() },
                Edit { field: "keywords".into(), mode: Mode::Replace, text: "musica, Luoghi|Italia|Roma".into() },
            ],
        )
        .unwrap();
        let x = apply_edits(
            x,
            &[
                Edit { field: "keywords".into(), mode: Mode::Append, text: "live, musica".into() },
                Edit { field: "title".into(), mode: Mode::Append, text: "2026".into() },
            ],
        )
        .unwrap();
        assert_eq!(xmp::get(&x, field("title").unwrap().prop), Some(Value::LangAlt("Concerto 2026".into())));
        assert_eq!(xmp::get(&x, KEYWORDS.prop), Some(Value::Bag(vec!["musica".into(), "Roma".into(), "live".into()])));
        assert_eq!(xmp::get(&x, HIER_KEYWORDS.prop), Some(Value::Bag(vec!["Luoghi|Italia|Roma".into()])));
        assert_eq!(xmp::get(&x, field("creator").unwrap().prop), Some(Value::Seq(vec!["Anna Rossi".into()])));
        let x = apply_edits(x, &[Edit { field: "keywords".into(), mode: Mode::Remove, text: "Roma, live".into() }]).unwrap();
        assert_eq!(xmp::get(&x, KEYWORDS.prop), Some(Value::Bag(vec!["musica".into()])));
        assert_eq!(xmp::get(&x, HIER_KEYWORDS.prop), None);
        let x = apply_edits(x, &[Edit { field: "title".into(), mode: Mode::Clear, text: String::new() }]).unwrap();
        assert_eq!(xmp::get(&x, field("title").unwrap().prop), None);
    }
}
