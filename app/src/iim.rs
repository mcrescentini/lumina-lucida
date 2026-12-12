//! IPTC-IIM (record 2) inside a JPEG's Photoshop APP13 segment, kept in sync with the XMP as the
//! Metadata Working Group guidelines and Photo Mechanic do. The 8BIM 0x0425 resource stores the MD5
//! of the IIM block so Adobe applications know the two agree.

use md5::{Digest, Md5};

use crate::jpegmeta;
use crate::xmp::Value;

const PS_SIG: &[u8] = b"Photoshop 3.0\0";
const RES_IIM: u16 = 0x0404;
const RES_DIGEST: u16 = 0x0425;

/// (field id, dataset number in record 2, max bytes, repeatable)
const MAP: &[(&str, u8, usize, bool)] = &[
    ("title", 5, 64, false),
    ("urgency", 10, 1, false),
    ("category", 15, 3, false),
    ("supp_categories", 20, 32, true),
    ("keywords", 25, 64, true),
    ("instructions", 40, 256, false),
    ("date_created", 55, 8, false),
    ("creator", 80, 32, true),
    ("creator_title", 85, 32, false),
    ("city", 90, 32, false),
    ("sublocation", 92, 32, false),
    ("state", 95, 32, false),
    ("country_code", 100, 3, false),
    ("country", 101, 64, false),
    ("job_id", 103, 32, false),
    ("headline", 105, 256, false),
    ("credit", 110, 32, false),
    ("source", 115, 32, false),
    ("rights", 116, 128, false),
    ("description", 120, 2000, false),
    ("caption_writer", 122, 32, false),
];

/// Cuts to at most `max` bytes on a UTF-8 character boundary.
fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn dataset(out: &mut Vec<u8>, record: u8, number: u8, data: &[u8]) {
    let len = data.len().min(0x7FFF);
    out.extend_from_slice(&[0x1C, record, number]);
    out.extend_from_slice(&(len as u16).to_be_bytes());
    out.extend_from_slice(&data[..len]);
}

/// IIM bytes for the given field values (`None` when there is nothing to write).
pub fn build(get: impl Fn(&str) -> Option<Value>) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    for &(id, num, max, repeat) in MAP {
        let Some(v) = get(id) else { continue };
        let values: Vec<String> = match v {
            Value::Bag(l) | Value::Seq(l) => l,
            Value::Text(s) | Value::LangAlt(s) => vec![s],
        };
        let values: Vec<String> = if id == "date_created" {
            // ISO 2025-06-11[T…] → CCYYMMDD.
            values.iter().filter_map(|d| d.get(..10)).map(|d| d.replace('-', "")).filter(|d| d.len() == 8).collect()
        } else {
            values
        };
        for (i, s) in values.iter().filter(|s| !s.trim().is_empty()).enumerate() {
            if i > 0 && !repeat {
                break;
            }
            dataset(&mut body, 2, num, clip(s.trim(), max).as_bytes());
        }
    }
    if body.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() + 16);
    // 1:90 = UTF-8 (ESC % G), then 2:00 record version 4.
    dataset(&mut out, 1, 90, b"\x1B%G");
    dataset(&mut out, 2, 0, &[0, 4]);
    out.extend_from_slice(&body);
    Some(out)
}

/// Datasets of an IIM block as (record, number, data).
pub fn parse(b: &[u8]) -> Vec<(u8, u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 5 <= b.len() && b[i] == 0x1C {
        let (rec, num) = (b[i + 1], b[i + 2]);
        let len = usize::from(u16::from_be_bytes([b[i + 3], b[i + 4]]));
        if len & 0x8000 != 0 || i + 5 + len > b.len() {
            break;
        }
        out.push((rec, num, b[i + 5..i + 5 + len].to_vec()));
        i += 5 + len;
    }
    out
}

/// Field values from an IIM block (for old files that carry IIM but no XMP).
pub fn fields(b: &[u8]) -> Vec<(&'static str, Value)> {
    let ds = parse(b);
    let utf8 = ds.iter().any(|(r, n, d)| *r == 1 && *n == 90 && d.as_slice() == b"\x1B%G");
    let text = |d: &[u8]| if utf8 { String::from_utf8_lossy(d).into_owned() } else { d.iter().map(|&c| c as char).collect() };
    let mut out: Vec<(&'static str, Value)> = Vec::new();
    for &(id, num, _, repeat) in MAP {
        let vals: Vec<String> = ds.iter().filter(|(r, n, _)| *r == 2 && *n == num).map(|(_, _, d)| text(d).trim().to_string()).filter(|s| !s.is_empty()).collect();
        if vals.is_empty() {
            continue;
        }
        let f = crate::iptc::field(id);
        let v = match f.map(|f| f.shape) {
            Some(crate::iptc::Shape::Seq) => Value::Seq(vals),
            Some(crate::iptc::Shape::Bag) if repeat => Value::Bag(vals),
            Some(crate::iptc::Shape::LangAlt) => Value::LangAlt(vals[0].clone()),
            _ => Value::Text(if id == "date_created" && vals[0].len() == 8 { format!("{}-{}-{}", &vals[0][..4], &vals[0][4..6], &vals[0][6..8]) } else { vals[0].clone() }),
        };
        out.push((id, v));
    }
    out
}

// ----- Photoshop image resources in APP13 ------------------------------------------------------

/// 8BIM resources of a JPEG's APP13 segment as (id, name bytes, data).
pub fn read_irb(b: &[u8]) -> Vec<(u16, Vec<u8>, Vec<u8>)> {
    let Ok((segs, _)) = jpegmeta::segments(b) else { return Vec::new() };
    let Some(s) = segs.iter().find(|s| s.marker == 0xED && b[s.payload.clone()].starts_with(PS_SIG)) else { return Vec::new() };
    parse_irb(&b[s.payload.start + PS_SIG.len()..s.payload.end])
}

fn parse_irb(mut p: &[u8]) -> Vec<(u16, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    while p.len() >= 12 && &p[..4] == b"8BIM" {
        let id = u16::from_be_bytes([p[4], p[5]]);
        let nlen = usize::from(p[6]);
        let name_total = (1 + nlen + 1) & !1;
        let Some(rest) = p.get(6 + name_total..) else { break };
        if rest.len() < 4 {
            break;
        }
        let size = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let Some(data) = rest.get(4..4 + size) else { break };
        out.push((id, p[7..7 + nlen].to_vec(), data.to_vec()));
        let adv = 6 + name_total + 4 + size + (size & 1);
        if adv > p.len() {
            break;
        }
        p = &p[adv..];
    }
    out
}

fn write_irb(res: &[(u16, Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = PS_SIG.to_vec();
    for (id, name, data) in res {
        out.extend_from_slice(b"8BIM");
        out.extend_from_slice(&id.to_be_bytes());
        out.push(name.len() as u8);
        out.extend_from_slice(name);
        if (1 + name.len()) % 2 == 1 {
            out.push(0);
        }
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
    }
    out
}

/// The JPEG with its IIM replaced (or removed with `None`) and the digest updated; other
/// Photoshop resources are kept. Image data is verified unchanged.
pub fn replace_in_jpeg(b: &[u8], iim: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let (segs, sos) = jpegmeta::segments(b)?;
    let existing = segs.iter().position(|s| s.marker == 0xED && b[s.payload.clone()].starts_with(PS_SIG));
    let mut res: Vec<(u16, Vec<u8>, Vec<u8>)> = existing.map(|i| parse_irb(&b[segs[i].payload.start + PS_SIG.len()..segs[i].payload.end])).unwrap_or_default();
    res.retain(|(id, _, _)| *id != RES_IIM && *id != RES_DIGEST);
    if let Some(d) = iim {
        res.push((RES_IIM, Vec::new(), d.to_vec()));
        res.push((RES_DIGEST, Vec::new(), Md5::digest(d).to_vec()));
    }
    if res.is_empty() && existing.is_none() {
        return Ok(b.to_vec());
    }
    let payload = write_irb(&res);
    if payload.len() > 65533 {
        return Err(tx!("IPTC-IIM troppo grande per un segmento JPEG", "IPTC-IIM too large for a JPEG segment").into());
    }
    let mut seg = vec![0xFF, 0xED];
    seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(&payload);
    let mut out = b[..2].to_vec();
    let insert_after = if existing.is_none() { segs.iter().take_while(|s| matches!(s.marker, 0xE0..=0xEC)).count() } else { usize::MAX };
    if insert_after == 0 {
        out.extend_from_slice(&seg);
    }
    for (i, s) in segs.iter().enumerate() {
        if Some(i) == existing {
            if !res.is_empty() {
                out.extend_from_slice(&seg);
            }
        } else {
            out.extend_from_slice(&b[s.range.clone()]);
        }
        if i + 1 == insert_after {
            out.extend_from_slice(&seg);
        }
    }
    let new_sos = out.len();
    out.extend_from_slice(&b[sos..]);
    if out[new_sos..] != b[sos..] {
        return Err(tx!("verifica IIM fallita", "IIM verification failed").into());
    }
    Ok(out)
}

/// IIM of a JPEG, if any.
pub fn read_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    read_irb(b).into_iter().find(|(id, _, _)| *id == RES_IIM).map(|(_, _, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_parses_and_round_trips_through_jpeg() {
        let get = |id: &str| -> Option<Value> {
            match id {
                "title" => Some(Value::LangAlt("Città di notte".into())),
                "keywords" => Some(Value::Bag(vec!["mare".into(), "estate".into()])),
                "creator" => Some(Value::Seq(vec!["Anna Rossi".into()])),
                "date_created" => Some(Value::Text("2025-06-11T16:05:00".into())),
                "description" => Some(Value::LangAlt("x".repeat(3000))),
                _ => None,
            }
        };
        let iim = build(get).unwrap();
        let f = fields(&iim);
        let find = |k: &str| f.iter().find(|(id, _)| *id == k).map(|(_, v)| v.clone());
        assert_eq!(find("title"), Some(Value::LangAlt("Città di notte".into())));
        assert_eq!(find("keywords"), Some(Value::Bag(vec!["mare".into(), "estate".into()])));
        assert_eq!(find("date_created"), Some(Value::Text("2025-06-11".into())));
        assert_eq!(crate::iptc::to_text(&find("description").unwrap()).len(), 2000, "caption clipped to IIM's limit");
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.jpg");
        image::RgbImage::from_pixel(16, 16, image::Rgb([1, 2, 3])).save(&p).unwrap();
        let j = std::fs::read(&p).unwrap();
        let with = replace_in_jpeg(&j, Some(&iim)).unwrap();
        assert_eq!(read_jpeg(&with).as_deref(), Some(iim.as_slice()));
        let digest = read_irb(&with).into_iter().find(|(id, _, _)| *id == 0x0425).unwrap().2;
        assert_eq!(digest, Md5::digest(&iim).to_vec());
        let again = replace_in_jpeg(&with, Some(&iim)).unwrap();
        assert_eq!(again.len(), with.len(), "replacing keeps one APP13");
        let removed = replace_in_jpeg(&with, None).unwrap();
        assert!(read_jpeg(&removed).is_none());
        assert_eq!(removed, j, "removing the only resource restores the file");
    }
}
