//! Minimal-change XMP editing: a property is changed in place, inserted, or removed, and every other
//! byte of the packet (other schemas, Lightroom develop settings, formatting) is kept as it was.
//! The result is re-parsed before it is accepted.

use std::ops::Range;

use roxmltree::{Document, Node};

pub const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
/// Photo Mechanic's namespace, used for its "Tagged" flag so that a tag set in Lucida shows up there.
pub const NS_PM: &str = "http://ns.camerabits.com/photomechanic/1.0/";

#[derive(Clone, Copy, Debug)]
pub struct Prop {
    pub ns: &'static str,
    /// Prefix used when the namespace has to be declared.
    pub prefix: &'static str,
    pub name: &'static str,
}

pub const RATING: Prop = Prop { ns: NS_XMP, prefix: "xmp", name: "Rating" };
pub const LABEL: Prop = Prop { ns: NS_XMP, prefix: "xmp", name: "Label" };
pub const ORIENTATION: Prop = Prop { ns: "http://ns.adobe.com/tiff/1.0/", prefix: "tiff", name: "Orientation" };
pub const NS_EXIF: &str = "http://ns.adobe.com/exif/1.0/";
pub const DATE_ORIGINAL: Prop = Prop { ns: NS_EXIF, prefix: "exif", name: "DateTimeOriginal" };
pub const CREATE_DATE: Prop = Prop { ns: NS_XMP, prefix: "xmp", name: "CreateDate" };
pub const PS_DATE_CREATED: Prop = Prop { ns: "http://ns.adobe.com/photoshop/1.0/", prefix: "photoshop", name: "DateCreated" };
pub const GPS_LAT: Prop = Prop { ns: NS_EXIF, prefix: "exif", name: "GPSLatitude" };
pub const GPS_LON: Prop = Prop { ns: NS_EXIF, prefix: "exif", name: "GPSLongitude" };
pub const GPS_VERSION: Prop = Prop { ns: NS_EXIF, prefix: "exif", name: "GPSVersionID" };
pub const TAGGED: Prop = Prop { ns: NS_PM, prefix: "photomechanic", name: "Tagged" };

/// A new, empty `x:xmpmeta` element with one `rdf:Description`.
pub fn empty_xmpmeta() -> String {
    "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Lucida\">\n \
     <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  \
     <rdf:Description rdf:about=\"\"/>\n \
     </rdf:RDF>\n</x:xmpmeta>"
        .to_string()
}

/// Wraps an `x:xmpmeta` element in an XMP packet (`<?xpacket … ?>`), with optional padding.
pub fn wrap_packet(xmpmeta: &str, padding: usize) -> String {
    let mut s = String::with_capacity(xmpmeta.len() + padding + 120);
    s.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    s.push_str(xmpmeta);
    s.push('\n');
    for i in 0..padding / 100 {
        s.push_str(&" ".repeat(99));
        s.push(if i % 20 == 19 { '\n' } else { ' ' });
    }
    s.push_str("<?xpacket end=\"w\"?>");
    s
}

pub fn escape(v: &str) -> String {
    let mut s = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' => s.push_str("&quot;"),
            '\'' => s.push_str("&apos;"),
            c => s.push(c),
        }
    }
    s
}

/// The qualified name of the element whose `<` is at `lt`.
fn qname_at(s: &str, lt: usize) -> &str {
    let rest = &s[lt + 1..];
    let end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(rest.len());
    &rest[..end]
}

/// Extends a removal range to swallow the whitespace before it.
fn with_leading_ws(s: &str, r: Range<usize>) -> Range<usize> {
    let b = s.as_bytes();
    let mut start = r.start;
    while start > 0 && b[start - 1].is_ascii_whitespace() {
        start -= 1;
    }
    start..r.end
}

fn is_description(n: &Node) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(NS_RDF) && n.tag_name().name() == "Description"
}

/// Sets (`Some`) or removes (`None`) a simple property in an `x:xmpmeta` element.
pub fn set(xmpmeta: &str, prop: Prop, value: Option<&str>) -> Result<String, String> {
    let doc = Document::parse(xmpmeta).map_err(|e| tf!("XMP non valido: {e}", "invalid XMP: {e}"))?;
    let descs: Vec<Node> = doc.descendants().filter(is_description).collect();
    let Some(first) = descs.first() else {
        return Err("XMP senza rdf:Description".into());
    };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut found = false;
    for d in &descs {
        for a in d.attributes() {
            if a.namespace() == Some(prop.ns) && a.name() == prop.name {
                found = true;
                match value {
                    Some(v) => edits.push((a.range_value(), escape(v))),
                    None => edits.push((with_leading_ws(xmpmeta, a.range()), String::new())),
                }
            }
        }
        for c in d.children().filter(|c| c.is_element() && c.tag_name().namespace() == Some(prop.ns) && c.tag_name().name() == prop.name) {
            found = true;
            match value {
                Some(v) => {
                    let q = qname_at(xmpmeta, c.range().start);
                    edits.push((c.range(), format!("<{q}>{}</{q}>", escape(v))));
                }
                None => edits.push((with_leading_ws(xmpmeta, c.range()), String::new())),
            }
        }
    }
    if !found {
        let Some(v) = value else { return Ok(xmpmeta.to_string()) };
        let start = first.range().start;
        let at = start + 1 + qname_at(xmpmeta, start).len();
        let (prefix, decl) = match first.lookup_prefix(prop.ns) {
            Some(p) if !p.is_empty() => (p.to_string(), String::new()),
            _ => {
                let mut p = prop.prefix.to_string();
                let mut i = 1;
                while first.lookup_namespace_uri(Some(&p)).is_some() {
                    p = format!("{}{i}", prop.prefix);
                    i += 1;
                }
                let decl = format!(" xmlns:{p}=\"{}\"", prop.ns);
                (p, decl)
            }
        };
        edits.push((at..at, format!("{decl} {prefix}:{}=\"{}\"", prop.name, escape(v))));
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = xmpmeta.to_string();
    for (r, text) in edits {
        out.replace_range(r, &text);
    }
    Document::parse(&out).map_err(|e| tf!("modifica XMP non valida: {e}", "the XMP edit is not valid XML: {e}"))?;
    Ok(out)
}

/// Value of a property, in the XMP shapes IPTC fields use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// `rdf:Alt` with an `x-default` entry (titles, captions, copyright).
    LangAlt(String),
    /// Unordered list (`rdf:Bag`): keywords, people.
    Bag(Vec<String>),
    /// Ordered list (`rdf:Seq`): creators.
    Seq(Vec<String>),
}

impl Value {
    pub fn is_empty(&self) -> bool {
        match self {
            Value::Text(s) | Value::LangAlt(s) => s.trim().is_empty(),
            Value::Bag(v) | Value::Seq(v) => v.is_empty(),
        }
    }
}

/// Reads a property in any of its serialisations (attribute, simple element, Alt/Bag/Seq).
pub fn get(xmpmeta: &str, prop: Prop) -> Option<Value> {
    let doc = Document::parse(xmpmeta).ok()?;
    for d in doc.descendants().filter(is_description) {
        if let Some(a) = d.attributes().find(|a| a.namespace() == Some(prop.ns) && a.name() == prop.name) {
            return Some(Value::Text(a.value().to_string()));
        }
        let Some(el) = d.children().find(|c| c.is_element() && c.tag_name().namespace() == Some(prop.ns) && c.tag_name().name() == prop.name) else {
            continue;
        };
        let container = el.children().find(|c| c.is_element() && c.tag_name().namespace() == Some(NS_RDF));
        let Some(container) = container else {
            return Some(Value::Text(el.text().unwrap_or("").trim().to_string()));
        };
        let items: Vec<(Option<&str>, String)> = container
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "li")
            .map(|li| (li.attribute((roxmltree::NS_XML_URI, "lang")), li.text().unwrap_or("").trim().to_string()))
            .collect();
        return Some(match container.tag_name().name() {
            "Alt" => {
                let pick = items.iter().find(|(l, _)| *l == Some("x-default")).or(items.first());
                Value::LangAlt(pick.map(|(_, t)| t.clone()).unwrap_or_default())
            }
            "Seq" => Value::Seq(items.into_iter().map(|(_, t)| t).collect()),
            _ => Value::Bag(items.into_iter().map(|(_, t)| t).collect()),
        });
    }
    None
}

fn serialize(qname: &str, v: &Value, indent: &str) -> String {
    let lis = |kind: &str, list: &[String]| {
        let mut s = format!("{indent}<{qname}>\n{indent} <rdf:{kind}>\n");
        for x in list {
            s.push_str(&format!("{indent}  <rdf:li>{}</rdf:li>\n", escape(x)));
        }
        s.push_str(&format!("{indent} </rdf:{kind}>\n{indent}</{qname}>"));
        s
    };
    match v {
        Value::Text(t) => format!("{indent}<{qname}>{}</{qname}>", escape(t)),
        Value::LangAlt(t) => format!("{indent}<{qname}>\n{indent} <rdf:Alt>\n{indent}  <rdf:li xml:lang=\"x-default\">{}</rdf:li>\n{indent} </rdf:Alt>\n{indent}</{qname}>", escape(t)),
        Value::Bag(l) => lis("Bag", l),
        Value::Seq(l) => lis("Seq", l),
    }
}

/// Sets (`Some`) or removes (`None`) a property of any shape. Existing occurrences are removed and
/// the new value is written as a child element of the first `rdf:Description`.
pub fn set_value(xmpmeta: &str, prop: Prop, value: Option<&Value>) -> Result<String, String> {
    if let Some(Value::Text(t)) = value {
        return set(xmpmeta, prop, Some(t));
    }
    // Remove every occurrence first (attribute or element form).
    let cleared = set(xmpmeta, prop, None)?;
    let Some(v) = value.filter(|v| !v.is_empty()) else { return Ok(cleared) };
    let doc = Document::parse(&cleared).map_err(|e| tf!("XMP non valido: {e}", "invalid XMP: {e}"))?;
    let first = doc.descendants().find(is_description).ok_or("XMP senza rdf:Description")?;
    let range = first.range();
    let desc_q = qname_at(&cleared, range.start).to_string();
    let (prefix, decl) = match first.lookup_prefix(prop.ns) {
        Some(p) if !p.is_empty() => (p.to_string(), String::new()),
        _ => {
            let mut p = prop.prefix.to_string();
            let mut i = 1;
            while first.lookup_namespace_uri(Some(&p)).is_some() {
                p = format!("{}{i}", prop.prefix);
                i += 1;
            }
            let decl = format!(" xmlns:{p}=\"{}\"", prop.ns);
            (p, decl)
        }
    };
    let body = serialize(&format!("{prefix}:{}", prop.name), v, "   ");
    let mut out = cleared.clone();
    let self_closing = cleared[..range.end].ends_with("/>");
    if self_closing {
        out.replace_range(range.end - 2..range.end, &format!(">\n{body}\n  </{desc_q}>"));
    } else {
        let close = format!("</{desc_q}>");
        let at = cleared[..range.end].rfind(&close).ok_or(tx!("tag di chiusura non trovato", "closing tag not found"))?;
        out.insert_str(at, &format!("{body}\n  "));
    }
    if !decl.is_empty() {
        let at = range.start + 1 + desc_q.len();
        out.insert_str(at, &decl);
    }
    Document::parse(&out).map_err(|e| tf!("modifica XMP non valida: {e}", "the XMP edit is not valid XML: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta;

    #[test]
    fn inserts_into_empty_packet() {
        let x = set(&empty_xmpmeta(), RATING, Some("3")).unwrap();
        let x = set(&x, LABEL, Some("Red")).unwrap();
        let x = set(&x, TAGGED, Some("True")).unwrap();
        let m = meta::parse_xmp(&x).unwrap();
        assert_eq!((m.rating, m.label, m.tagged), (3, Some(meta::Label::Red), true));
        assert!(x.contains("xmlns:photomechanic"));
    }

    #[test]
    fn edits_attribute_and_element_forms_keeping_the_rest() {
        let src = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
     xmp:Rating="1" crs:Exposure2012="+0.35">
   <xmp:Label>Green</xmp:Label>
  </rdf:Description></rdf:RDF></x:xmpmeta>"#;
        let x = set(src, RATING, Some("5")).unwrap();
        let x = set(&x, LABEL, Some("Blue")).unwrap();
        assert!(x.contains(r#"xmp:Rating="5""#) && x.contains("<xmp:Label>Blue</xmp:Label>"));
        assert!(x.contains(r#"crs:Exposure2012="+0.35""#), "other properties are untouched");
        let x = set(&x, LABEL, None).unwrap();
        let x = set(&x, RATING, None).unwrap();
        assert!(!x.contains("Label") && !x.contains("xmp:Rating"));
        assert!(x.contains("crs:Exposure2012"));
    }

    #[test]
    fn uses_existing_prefix_and_escapes() {
        let src = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:ap="http://ns.adobe.com/xap/1.0/"/></rdf:RDF></x:xmpmeta>"#;
        let x = set(src, LABEL, Some("A&B \"x\"")).unwrap();
        assert!(x.contains(r#"ap:Label="A&amp;B &quot;x&quot;""#), "{x}");
    }

    #[test]
    fn arrays_and_lang_alt_round_trip() {
        let title = Prop { ns: "http://purl.org/dc/elements/1.1/", prefix: "dc", name: "title" };
        let subject = Prop { ns: "http://purl.org/dc/elements/1.1/", prefix: "dc", name: "subject" };
        let x = set(&empty_xmpmeta(), RATING, Some("2")).unwrap();
        let x = set_value(&x, title, Some(&Value::LangAlt("Tramonto & mare".into()))).unwrap();
        let x = set_value(&x, subject, Some(&Value::Bag(vec!["mare".into(), "estate".into()]))).unwrap();
        assert_eq!(get(&x, title), Some(Value::LangAlt("Tramonto & mare".into())));
        assert_eq!(get(&x, subject), Some(Value::Bag(vec!["mare".into(), "estate".into()])));
        let x = set_value(&x, subject, Some(&Value::Bag(vec!["neve".into()]))).unwrap();
        assert_eq!(get(&x, subject), Some(Value::Bag(vec!["neve".into()])));
        let x = set_value(&x, title, None).unwrap();
        assert_eq!(get(&x, title), None);
        assert_eq!(get(&x, RATING), Some(Value::Text("2".into())));
    }

    #[test]
    fn rejects_broken_input() {
        assert!(set("<x:xmpmeta>", RATING, Some("1")).is_err());
    }
}
