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
    let doc = Document::parse(xmpmeta).map_err(|e| format!("XMP non valido: {e}"))?;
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
    Document::parse(&out).map_err(|e| format!("modifica XMP non valida: {e}"))?;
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
    fn rejects_broken_input() {
        assert!(set("<x:xmpmeta>", RATING, Some("1")).is_err());
    }
}
