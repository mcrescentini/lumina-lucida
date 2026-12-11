//! Reading rating and colour label from XMP (sidecar first, then embedded packet).

use std::io::Read;
use std::path::Path;

use egui::Color32;

use crate::catalog::{self, Item};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl Label {
    pub const ALL: [Label; 5] = [Label::Red, Label::Yellow, Label::Green, Label::Blue, Label::Purple];

    /// The value Lightroom, Bridge and Photo Mechanic write to `xmp:Label`.
    pub fn xmp_name(self) -> &'static str {
        match self {
            Label::Red => "Red",
            Label::Yellow => "Yellow",
            Label::Green => "Green",
            Label::Blue => "Blue",
            Label::Purple => "Purple",
        }
    }

    /// Name in the interface language.
    pub fn name(self) -> &'static str {
        if crate::i18n::en() { self.xmp_name() } else { self.italian() }
    }

    pub fn italian(self) -> &'static str {
        match self {
            Label::Red => "Rosso",
            Label::Yellow => "Giallo",
            Label::Green => "Verde",
            Label::Blue => "Blu",
            Label::Purple => "Viola",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Label::Red => Color32::from_rgb(0xE5, 0x48, 0x4D),
            Label::Yellow => Color32::from_rgb(0xF2, 0xC9, 0x4C),
            Label::Green => Color32::from_rgb(0x4C, 0xC3, 0x6B),
            Label::Blue => Color32::from_rgb(0x4C, 0x8D, 0xF2),
            Label::Purple => Color32::from_rgb(0xA8, 0x6C, 0xE8),
        }
    }

    pub fn parse(s: &str) -> Option<Label> {
        let s = s.trim().to_ascii_lowercase();
        Label::ALL.into_iter().find(|l| l.xmp_name().to_ascii_lowercase() == s || l.italian().to_ascii_lowercase() == s)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// 0..=5, -1 = rejected.
    pub rating: i8,
    pub label: Option<Label>,
    /// Photo Mechanic style binary tag (`photomechanic:Tagged`).
    pub tagged: bool,
    /// Orientation set by the user (`tiff:Orientation` in XMP), overriding the file's own.
    pub orientation: Option<u8>,
}

/// Locates an XMP packet inside arbitrary bytes.
pub fn find_xmp(bytes: &[u8]) -> Option<&str> {
    let start = memchr::memmem::find(bytes, b"<x:xmpmeta")?;
    let end_tag = b"</x:xmpmeta>";
    let end = memchr::memmem::find(&bytes[start..], end_tag)? + start + end_tag.len();
    std::str::from_utf8(&bytes[start..end]).ok()
}

/// Value of an XMP property written either as attribute (`xmp:Rating="3"`) or element (`<xmp:Rating>3</xmp:Rating>`).
pub fn xmp_value(xmp: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(pos) = xmp[from..].find(name) {
        let at = from + pos;
        let rest = &xmp[at + name.len()..];
        from = at + name.len();
        // Must be a whole name: the previous char is whitespace, '<' or '/'.
        let prev = xmp[..at].chars().next_back();
        if !matches!(prev, Some(c) if c.is_whitespace() || c == '<') {
            continue;
        }
        let rest_trim = rest.trim_start();
        if let Some(r) = rest_trim.strip_prefix('=') {
            let r = r.trim_start();
            let q = r.chars().next()?;
            if q == '"' || q == '\'' {
                let body = &r[1..];
                let end = body.find(q)?;
                return Some(body[..end].to_string());
            }
        } else if let Some(r) = rest.strip_prefix('>') {
            let end = r.find('<')?;
            return Some(r[..end].trim().to_string());
        }
    }
    None
}

pub fn parse_xmp(xmp: &str) -> Option<Meta> {
    let rating = xmp_value(xmp, "xmp:Rating").and_then(|v| v.parse::<f32>().ok()).map(|r| r.round().clamp(-1.0, 5.0) as i8);
    let label = xmp_value(xmp, "xmp:Label").and_then(|v| Label::parse(&v));
    let tagged = xmp_value(xmp, "photomechanic:Tagged").map(|v| v.eq_ignore_ascii_case("true"));
    let orientation = xmp_value(xmp, "tiff:Orientation").and_then(|v| v.parse::<u8>().ok()).filter(|o| (1..=8).contains(o));
    if rating.is_none() && label.is_none() && tagged.is_none() && orientation.is_none() {
        return None;
    }
    Some(Meta { rating: rating.unwrap_or(0), label, tagged: tagged.unwrap_or(false), orientation })
}

fn read_head(path: &Path, max: usize) -> Option<Vec<u8>> {
    let f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(max.min(1 << 20));
    f.take(max as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Rating and label for an item: sidecar XMP, then the JPEG's embedded XMP, then the RAW's.
pub fn read_item(item: &Item) -> Meta {
    read_item_full(item).0
}

/// Rating/label plus the EXIF capture time (`YYYY:MM:DD HH:MM:SS`, sorts as text), read from the
/// sidecar and the first bytes of the files only.
pub fn read_item_full(item: &Item) -> (Meta, Option<String>) {
    let s = read_scan(item);
    (s.meta, s.date)
}

/// What the folder scan learns about an item without decoding it.
#[derive(Clone, Debug, Default)]
pub struct Scanned {
    pub meta: Meta,
    pub date: Option<String>,
    pub gps: Option<crate::geo::Gps>,
}

/// XMP dates are ISO 8601 (`2025-06-11T16:05:00+02:00`); EXIF style is `2025:06:11 16:05:00`.
pub fn iso_to_exif_date(s: &str) -> Option<String> {
    let s = s.trim();
    let (d, t) = s.split_once('T').unwrap_or((s, "00:00:00"));
    let t: String = t.chars().take(8).collect();
    let d = d.replace('-', ":");
    (d.len() == 10).then(|| format!("{d} {}", if t.len() == 8 { t } else { format!("{t:0<8}") }))
}

pub fn read_scan(item: &Item) -> Scanned {
    let mut meta = None;
    let mut date = None;
    let mut gps = None;
    if let Some(s) = &item.current_sidecar()
        && let Ok(text) = std::fs::read_to_string(s)
    {
        meta = parse_xmp(&text);
        // Corrections made in Lucida (or Lightroom) live in the sidecar and win.
        date = xmp_value(&text, "exif:DateTimeOriginal").and_then(|v| iso_to_exif_date(&v));
        gps = crate::geo::from_xmp(&text);
    }
    for p in [&item.jpeg, &item.other, &item.raw].into_iter().flatten() {
        // XMP sits in the first APP1 segments of a JPEG, and near the start of TIFF-based raws.
        let max = if catalog::is_raw(p) { 4 << 20 } else { 512 << 10 };
        // HEIC: the XMP item may be anywhere, so the file is read whole (iPhone files are small).
        let heif = crate::decode::is_heif(p);
        let Some(head) = read_head(p, if heif { 64 << 20 } else { max }) else { continue };
        let heif_xmp = if heif { crate::decode::heif_xmp(&head) } else { None };
        let xmp = heif_xmp.as_deref().or_else(|| find_xmp(&head));
        if meta.is_none() {
            meta = xmp.and_then(parse_xmp);
        }
        if date.is_none() {
            date = xmp.and_then(|x| xmp_value(x, "exif:DateTimeOriginal")).and_then(|v| iso_to_exif_date(&v)).or_else(|| capture_date(&head));
        }
        if gps.is_none() {
            gps = xmp.and_then(crate::geo::from_xmp).or_else(|| exif_of(&head).as_ref().and_then(crate::geo::from_exif));
        }
        if meta.is_some() && date.is_some() && gps.is_some() {
            break;
        }
    }
    Scanned { meta: meta.unwrap_or_default(), date, gps }
}

fn exif_of(head: &[u8]) -> Option<exif::Exif> {
    let r = exif::Reader::new();
    r.read_from_container(&mut std::io::Cursor::new(head)).ok().or_else(|| {
        let pos = memchr::memmem::find(head, b"Exif\0\0")?;
        r.read_raw(head[pos + 6..].to_vec()).ok()
    })
}

/// EXIF DateTimeOriginal from the start of a file (JPEG, TIFF-based RAW, or any file carrying an
/// `Exif\0\0` block such as RAF and CR3 previews).
pub fn capture_date(head: &[u8]) -> Option<String> {
    let reader = exif::Reader::new();
    let parsed = reader.read_from_container(&mut std::io::Cursor::new(head)).ok().or_else(|| {
        let pos = memchr::memmem::find(head, b"Exif\0\0")?;
        reader.read_raw(head[pos + 6..].to_vec()).ok()
    })?;
    let f = parsed.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY).or_else(|| parsed.get_field(exif::Tag::DateTime, exif::In::PRIMARY))?;
    match &f.value {
        exif::Value::Ascii(v) => v.first().and_then(|s| std::str::from_utf8(s).ok()).map(|s| s.trim().to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_and_element_forms() {
        let a = r#"<x:xmpmeta><rdf:Description xmp:Rating="4" xmp:Label="Green"/></x:xmpmeta>"#;
        assert_eq!(parse_xmp(a), Some(Meta { rating: 4, label: Some(Label::Green), tagged: false, orientation: None }));
        let b = "<x:xmpmeta><xmp:Rating>2</xmp:Rating><xmp:Label>Rosso</xmp:Label></x:xmpmeta>";
        assert_eq!(parse_xmp(b), Some(Meta { rating: 2, label: Some(Label::Red), tagged: false, orientation: None }));
        let c = r#"<x:xmpmeta><rdf:Description MicrosoftPhoto:Rating="80" xmp:Rating='-1'/></x:xmpmeta>"#;
        assert_eq!(parse_xmp(c).unwrap().rating, -1);
        assert_eq!(parse_xmp("<x:xmpmeta></x:xmpmeta>"), None);
    }

    #[test]
    fn finds_packet_in_bytes() {
        let mut b = vec![0u8; 100];
        b.extend_from_slice(b"<x:xmpmeta xmp:Rating=\"5\"></x:xmpmeta>");
        b.extend_from_slice(&[0xFF; 10]);
        assert_eq!(parse_xmp(find_xmp(&b).unwrap()).unwrap().rating, 5);
    }
}
