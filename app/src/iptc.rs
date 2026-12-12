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
    f("organisations", "Organizzazioni ritratte", "Contenuto", EXT, "Iptc4xmpExt", "OrganisationInImageName", Shape::Bag, false),
    f("category", "Categoria", "Contenuto", PS, "photoshop", "Category", Shape::Text, false),
    f("supp_categories", "Categorie supplementari", "Contenuto", PS, "photoshop", "SupplementalCategories", Shape::Bag, false),
    f("urgency", "Urgenza (1–8)", "Contenuto", PS, "photoshop", "Urgency", Shape::Text, false),
    f("creator", "Autore", "Autore", DC, "dc", "creator", Shape::Seq, false),
    f("creator_title", "Ruolo autore", "Autore", PS, "photoshop", "AuthorsPosition", Shape::Text, false),
    f("caption_writer", "Autore didascalia", "Autore", PS, "photoshop", "CaptionWriter", Shape::Text, false),
    f("credit", "Crediti", "Autore", PS, "photoshop", "Credit", Shape::Text, false),
    f("source", "Fonte", "Autore", PS, "photoshop", "Source", Shape::Text, false),
    f("rights", "Copyright", "Diritti", DC, "dc", "rights", Shape::LangAlt, false),
    f("usage_terms", "Condizioni d'uso", "Diritti", RIGHTS, "xmpRights", "UsageTerms", Shape::LangAlt, true),
    f("web_statement", "URL copyright", "Diritti", RIGHTS, "xmpRights", "WebStatement", Shape::Text, false),
    f("marked", "Stato copyright (True/False)", "Diritti", RIGHTS, "xmpRights", "Marked", Shape::Text, false),
    f("digital_source", "Tipo di sorgente digitale", "Diritti", EXT, "Iptc4xmpExt", "DigitalSourceType", Shape::Text, false),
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
        "caption_writer" => "Caption writer",
        "organisations" => "Organisations shown",
        "marked" => "Copyright status (True/False)",
        "digital_source" => "Digital source type",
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
    /// Write the value only where the field is empty.
    FillEmpty,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Replace, Mode::Append, Mode::FillEmpty, Mode::Clear, Mode::Remove];
    pub fn label(self) -> &'static str {
        match self {
            Mode::Replace => tx!("Sostituisci", "Replace"),
            Mode::Append => tx!("Aggiungi", "Append"),
            Mode::Clear => tx!("Svuota", "Clear"),
            Mode::Remove => tx!("Rimuovi voci", "Remove entries"),
            Mode::FillEmpty => tx!("Solo se vuoto", "Only if empty"),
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
        Mode::FillEmpty => match current {
            Some(v) if !v.is_empty() => Some(v),
            _ => Some(from_text(f, new_text)).filter(|v| !v.is_empty()),
        },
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

/// A template read from an external `.xmp` file, with what could not be taken from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XmpImport {
    pub template: Template,
    /// Metadata properties present in the file that Lucida does not edit (`prefix:Name`).
    pub skipped: Vec<String>,
}

/// Namespaces whose properties are metadata a user would expect to import; anything else in the
/// file (develop settings, ratings, camera data, other programs' private data) is ignored silently.
const IMPORTABLE_NS: &[&str] = &[DC, PS, CORE, EXT, RIGHTS, LR];

/// Reads the IPTC fields of an `.xmp` file (a caption template or another photo's sidecar) as
/// template edits: text fields replace, unordered lists (keywords, people) are added to. Empty
/// fields in the file are left out, so they don't clear anything.
pub fn template_from_xmp(text: &str, name: &str) -> Result<XmpImport, String> {
    let wrapped;
    let x = match crate::meta::find_xmp(text.as_bytes()) {
        Some(x) => x,
        None if text.contains("<rdf:RDF") => {
            let start = text.find("<rdf:RDF").unwrap_or(0);
            let end = text.rfind("</rdf:RDF>").map(|e| e + "</rdf:RDF>".len()).ok_or(tx!("XMP incompleto: manca </rdf:RDF>", "incomplete XMP: </rdf:RDF> missing"))?;
            wrapped = format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">{}</x:xmpmeta>", &text[start..end]);
            &wrapped
        }
        None => return Err(tx!("il file non contiene metadati XMP", "the file holds no XMP metadata").into()),
    };
    let doc = roxmltree::Document::parse(x).map_err(|e| tf!("XMP non valido: {e}", "invalid XMP: {e}"))?;
    let mut edits = Vec::new();
    // Empty list entries (`<rdf:li/>`) are left out: they'd only add blanks.
    let get = |prop: Prop| {
        xmp::get(x, prop)
            .map(|v| match v {
                Value::Bag(l) => Value::Bag(l.into_iter().filter(|s| !s.trim().is_empty()).collect()),
                Value::Seq(l) => Value::Seq(l.into_iter().filter(|s| !s.trim().is_empty()).collect()),
                v => v,
            })
            .filter(|v| !v.is_empty())
    };
    for f in FIELDS {
        let Some(v) = get(f.prop) else { continue };
        let mode = if f.shape == Shape::Bag { Mode::Append } else { Mode::Replace };
        edits.push(Edit { field: f.id.into(), mode, text: to_text(&v) });
    }
    // Keywords: hierarchical ones (lr:hierarchicalSubject) keep their path, `A|B|C`.
    if let Some(flat) = get(KEYWORDS.prop) {
        let text = match get(HIER_KEYWORDS.prop) {
            Some(Value::Bag(h) | Value::Seq(h)) if !h.is_empty() => {
                let (Value::Bag(f) | Value::Seq(f)) = &flat else { unreachable!("keywords are a list") };
                let mut out: Vec<String> = f.iter().map(|k| h.iter().find(|p| p.rsplit('|').next() == Some(k.as_str())).cloned().unwrap_or_else(|| k.clone())).collect();
                let rest: Vec<String> = h.iter().filter(|p| !out.contains(p)).cloned().collect();
                out.extend(rest);
                out.join(", ")
            }
            _ => to_text(&flat),
        };
        edits.push(Edit { field: KEYWORDS.id.into(), mode: Mode::Append, text });
    }
    let known = |ns: &str, name: &str| FIELDS.iter().chain([&KEYWORDS, &HIER_KEYWORDS]).any(|f| f.prop.ns == ns && f.prop.name == name);
    let mut skipped = Vec::new();
    let mut note = |prefix: Option<&str>, ns: &str, name: &str| {
        if IMPORTABLE_NS.contains(&ns) && !known(ns, name) {
            let q = format!("{}:{name}", prefix.unwrap_or("?"));
            if !skipped.contains(&q) {
                skipped.push(q);
            }
        }
    };
    for d in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "Description" && n.tag_name().namespace() == Some(xmp::NS_RDF)) {
        for a in d.attributes() {
            if let Some(ns) = a.namespace() {
                note(d.lookup_prefix(ns), ns, a.name());
            }
        }
        for c in d.children().filter(|c| c.is_element()) {
            if let Some(ns) = c.tag_name().namespace() {
                note(c.lookup_prefix(ns), ns, c.tag_name().name());
            }
        }
    }
    if edits.is_empty() && skipped.is_empty() {
        return Err(tx!("nel file non ci sono campi IPTC compilati", "the file has no filled-in IPTC fields").into());
    }
    Ok(XmpImport { template: Template { name: name.to_string(), edits }, skipped })
}

/// A template as an `.xmp` file (the "stationery pad" other programs read). Only values can be
/// written: "Clear" and "Remove entries" have no XMP form and are returned as left out (field
/// ids). Variables stay as written, `{date}` and the like.
pub fn template_to_xmp(t: &Template) -> Result<(String, Vec<String>), String> {
    let mut left_out = Vec::new();
    let mut edits = Vec::new();
    for e in &t.edits {
        match e.mode {
            Mode::Clear | Mode::Remove => left_out.push(e.field.clone()),
            _ if e.text.trim().is_empty() => {}
            _ => edits.push(Edit { mode: Mode::Replace, ..e.clone() }),
        }
    }
    let x = apply_edits(xmp::empty_xmpmeta(), &edits)?;
    Ok((xmp::wrap_packet(&x, 0), left_out))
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

    /// A caption template as another program saves it: properties as attributes, a private
    /// namespace, a variable Lucida doesn't know, no `<x:xmpmeta>` around the RDF.
    const ATTR_FORM: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about=""
   xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"
   xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"
   xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/"
   photoshop:City="Roma"
   photoshop:Credit="Agenzia X"
   photoshop:Headline=""
   Iptc4xmpCore:CountryCode="IT"
   photomechanic:ColorClass="2"/>
 <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:description><rdf:Alt><rdf:li xml:lang="x-default">Concerto {iptc_city} {date:%Y}</rdf:li></rdf:Alt></dc:description>
 </rdf:Description>
</rdf:RDF>
<?xpacket end="w"?>"#;

    /// A sidecar of another photo: elements, lists, hierarchical keywords, contact info that
    /// Lucida doesn't edit, develop settings.
    const ELEMENT_FORM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:lr="http://ns.adobe.com/lightroom/1.0/"
   xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/" crs:Exposure2012="+0.50">
  <dc:creator><rdf:Seq><rdf:li>Anna Rossi</rdf:li></rdf:Seq></dc:creator>
  <dc:subject><rdf:Bag><rdf:li>musica</rdf:li><rdf:li>Roma</rdf:li></rdf:Bag></dc:subject>
  <lr:hierarchicalSubject><rdf:Bag><rdf:li>Luoghi|Italia|Roma</rdf:li></rdf:Bag></lr:hierarchicalSubject>
  <dc:rights><rdf:Alt><rdf:li xml:lang="x-default">© Anna Rossi</rdf:li></rdf:Alt></dc:rights>
  <Iptc4xmpCore:CreatorContactInfo rdf:parseType="Resource"><Iptc4xmpCore:CiEmailWork>a@example.org</Iptc4xmpCore:CiEmailWork></Iptc4xmpCore:CreatorContactInfo>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

    fn edit<'a>(t: &'a Template, id: &str) -> Option<&'a Edit> {
        t.edits.iter().find(|e| e.field == id)
    }

    #[test]
    fn xmp_template_attribute_form() {
        let r = template_from_xmp(ATTR_FORM, "didascalia").unwrap();
        let t = &r.template;
        assert_eq!(t.name, "didascalia");
        assert_eq!(edit(t, "city").map(|e| (e.mode, e.text.as_str())), Some((Mode::Replace, "Roma")));
        assert_eq!(edit(t, "credit").map(|e| e.text.as_str()), Some("Agenzia X"));
        assert_eq!(edit(t, "country_code").map(|e| e.text.as_str()), Some("IT"));
        assert_eq!(edit(t, "description").map(|e| e.text.as_str()), Some("Concerto {iptc_city} {date:%Y}"));
        // Empty in the file: not an edit, so it can't clear the photos' headline.
        assert!(edit(t, "headline").is_none());
        // Private namespaces are not reported as missing IPTC fields.
        assert!(r.skipped.is_empty(), "{:?}", r.skipped);
        assert_eq!(crate::vars::unknown(&edit(t, "description").unwrap().text), vec!["{iptc_city}".to_string()]);
    }

    #[test]
    fn xmp_template_element_form() {
        let r = template_from_xmp(ELEMENT_FORM, "sidecar").unwrap();
        let t = &r.template;
        assert_eq!(edit(t, "creator").map(|e| (e.mode, e.text.as_str())), Some((Mode::Replace, "Anna Rossi")));
        assert_eq!(edit(t, "rights").map(|e| e.text.as_str()), Some("© Anna Rossi"));
        // Keywords keep their hierarchy and are added to what the photos have.
        assert_eq!(edit(t, "keywords").map(|e| (e.mode, e.text.as_str())), Some((Mode::Append, "musica, Luoghi|Italia|Roma")));
        assert_eq!(r.skipped, vec!["Iptc4xmpCore:CreatorContactInfo".to_string()]);
        // Applied to a photo with keywords already: merged, hierarchy written too.
        let x = apply_edits(xmp::empty_xmpmeta(), &[Edit { field: "keywords".into(), mode: Mode::Replace, text: "live".into() }]).unwrap();
        let x = apply_edits(x, &t.edits).unwrap();
        assert_eq!(xmp::get(&x, KEYWORDS.prop), Some(Value::Bag(vec!["live".into(), "musica".into(), "Roma".into()])));
        assert_eq!(xmp::get(&x, HIER_KEYWORDS.prop), Some(Value::Bag(vec!["Luoghi|Italia|Roma".into()])));
    }

    #[test]
    fn xmp_template_errors() {
        assert!(template_from_xmp("not xml at all", "x").is_err());
        assert!(template_from_xmp("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF", "x").is_err());
        let empty = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="3"/></rdf:RDF></x:xmpmeta>"#;
        assert!(template_from_xmp(empty, "x").is_err());
    }

    #[test]
    fn template_to_xmp_round_trip() {
        let t = Template {
            name: "t".into(),
            edits: vec![
                Edit { field: "description".into(), mode: Mode::Replace, text: "Riga 1\nRiga 2 {date}".into() },
                Edit { field: "city".into(), mode: Mode::FillEmpty, text: "Bologna".into() },
                Edit { field: "keywords".into(), mode: Mode::Append, text: "BOLOGNA, Luoghi|Italia|Roma".into() },
                Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna Rossi".into() },
                Edit { field: "marked".into(), mode: Mode::Replace, text: "True".into() },
                Edit { field: "headline".into(), mode: Mode::Clear, text: String::new() },
                Edit { field: "title".into(), mode: Mode::Replace, text: "  ".into() },
            ],
        };
        let (x, left_out) = template_to_xmp(&t).unwrap();
        assert_eq!(left_out, vec!["headline".to_string()]);
        assert!(x.starts_with("<?xpacket begin="));
        let back = template_from_xmp(&x, "t").unwrap();
        assert!(back.skipped.is_empty());
        let text = |id: &str| back.template.edits.iter().find(|e| e.field == id).map(|e| e.text.clone());
        assert_eq!(text("description").as_deref(), Some("Riga 1\nRiga 2 {date}"));
        assert_eq!(text("city").as_deref(), Some("Bologna"));
        assert_eq!(text("keywords").as_deref(), Some("BOLOGNA, Luoghi|Italia|Roma"));
        assert_eq!(text("creator").as_deref(), Some("Anna Rossi"));
        assert_eq!(text("marked").as_deref(), Some("True"));
        assert_eq!(text("title"), None);
        assert_eq!(text("headline"), None);
    }

    #[test]
    fn fill_empty_mode() {
        let f = field("city").unwrap();
        assert_eq!(combine(&f, Some(Value::Text("Milano".into())), Mode::FillEmpty, "Roma"), Some(Value::Text("Milano".into())));
        assert_eq!(combine(&f, Some(Value::Text(" ".into())), Mode::FillEmpty, "Roma"), Some(Value::Text("Roma".into())));
        assert_eq!(combine(&f, None, Mode::FillEmpty, "Roma"), Some(Value::Text("Roma".into())));
        let k = KEYWORDS;
        assert_eq!(combine(&k, Some(Value::Bag(vec!["a".into()])), Mode::FillEmpty, "b, c"), Some(Value::Bag(vec!["a".into()])));
        assert_eq!(combine(&k, Some(Value::Bag(vec![])), Mode::FillEmpty, "b, c"), Some(Value::Bag(vec!["b".into(), "c".into()])));
        // Saved templates without the new mode still load; the new mode round-trips.
        let t = Template { name: "t".into(), edits: vec![Edit { field: "city".into(), mode: Mode::FillEmpty, text: "Roma".into() }] };
        let back: Template = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }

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
