//! Variables in metadata text, file names and folder names: `{filename}`, `{date:%Y-%m-%d}`,
//! `{camera}`, `{seq:4}`, `{city}`… Unknown variables are left as written.

use std::collections::HashMap;
use std::io::Read;

use crate::catalog::Item;

pub fn help() -> &'static str {
    if crate::i18n::en() { HELP_EN } else { HELP }
}

const HELP_EN: &str = "Variables: {filename} {name} {ext} {folder} {date} {date:%Y-%m-%d %H:%M} {year} {month} {day} \
{time} {today} {camera} {make} {model} {lens} {iso} {shutter} {aperture} {focal} {seq} {seq:4} {city} {country} \
{creator} {title} and any IPTC field by id.";

const HELP: &str = "Variabili: {filename} {name} {ext} {folder} {date} {date:%Y-%m-%d %H:%M} {year} {month} {day} \
{time} {today} {camera} {make} {model} {lens} {iso} {shutter} {aperture} {focal} {seq} {seq:4} {city} {country} \
{creator} {title} e qualsiasi campo IPTC per id.";

const MONTHS: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];

#[derive(Default, Clone, Debug)]
pub struct Context {
    pub values: HashMap<String, String>,
    /// Capture time as `YYYY:MM:DD HH:MM:SS`.
    pub date: Option<String>,
    pub seq: usize,
}

impl Context {
    /// Reads names, EXIF and IPTC of an item (from the first bytes of its files only).
    pub fn for_item(item: &Item, seq: usize) -> Self {
        let mut v = HashMap::new();
        let disp = item.display();
        v.insert("filename".into(), item.name.clone());
        v.insert("name".into(), item.stem.clone());
        v.insert("ext".into(), crate::catalog::ext_of(disp));
        v.insert("folder".into(), item.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let mut head = Vec::new();
        if let Ok(f) = std::fs::File::open(disp) {
            let _ = f.take(4 << 20).read_to_end(&mut head);
        }
        let date = crate::meta::capture_date(&head);
        if let Some(e) = exif_of(&head) {
            let get = |t: exif::Tag| e.get_field(t, exif::In::PRIMARY).map(|f| crate::decode::exif_text(f, &e));
            let make = get(exif::Tag::Make).unwrap_or_default();
            let model = get(exif::Tag::Model).unwrap_or_default();
            let camera = if model.to_lowercase().starts_with(&make.to_lowercase()) { model.clone() } else { format!("{make} {model}").trim().to_string() };
            v.insert("make".into(), make);
            v.insert("model".into(), model);
            v.insert("camera".into(), camera);
            for (k, t) in [
                ("lens", exif::Tag::LensModel),
                ("iso", exif::Tag::PhotographicSensitivity),
                ("shutter", exif::Tag::ExposureTime),
                ("aperture", exif::Tag::FNumber),
                ("focal", exif::Tag::FocalLength),
                ("serial", exif::Tag::BodySerialNumber),
            ] {
                v.insert(k.into(), get(t).unwrap_or_default());
            }
        }
        for (id, val) in crate::iptc::read_all(item) {
            v.insert(id.to_string(), crate::iptc::to_text(&val));
        }
        Context { values: v, date, seq }
    }
}

fn exif_of(head: &[u8]) -> Option<exif::Exif> {
    let r = exif::Reader::new();
    r.read_from_container(&mut std::io::Cursor::new(head)).ok().or_else(|| {
        let pos = memchr::memmem::find(head, b"Exif\0\0")?;
        r.read_raw(head[pos + 6..].to_vec()).ok()
    })
}

/// strftime subset over an EXIF date: %Y %y %m %d %H %M %S %B (Italian month name) %j is not supported.
pub fn format_date(exif_date: &str, fmt: &str) -> String {
    let parts: Vec<&str> = exif_date.split([':', ' ', '-', 'T']).collect();
    let p = |i: usize| parts.get(i).copied().unwrap_or("00");
    let mut out = String::new();
    let mut chars = fmt.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(p(0)),
            Some('y') => out.push_str(&p(0)[p(0).len().saturating_sub(2)..]),
            Some('m') => out.push_str(p(1)),
            Some('d') => out.push_str(p(2)),
            Some('H') => out.push_str(p(3)),
            Some('M') => out.push_str(p(4)),
            Some('S') => out.push_str(p(5)),
            Some('B') => out.push_str(p(1).parse::<usize>().ok().and_then(|m| MONTHS.get(m.wrapping_sub(1))).copied().unwrap_or("")),
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

fn today() -> String {
    // Days since 1970 → civil date (no time zone database needed: UTC).
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let (y, m, d) = civil(days);
    format!("{y:04}:{m:02}:{d:02} 00:00:00")
}

/// Howard Hinnant's algorithm.
pub fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Expands every `{name}` / `{name:arg}` in `text`.
pub fn expand(text: &str, ctx: &Context) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inner = &after[..close];
        let (name, arg) = inner.split_once(':').map_or((inner, None), |(n, a)| (n, Some(a)));
        let date = ctx.date.clone().unwrap_or_else(today);
        let value = match name {
            "date" => Some(format_date(&date, arg.unwrap_or("%Y-%m-%d"))),
            "time" => Some(format_date(&date, arg.unwrap_or("%H:%M:%S"))),
            "year" => Some(format_date(&date, "%Y")),
            "month" => Some(format_date(&date, "%m")),
            "day" => Some(format_date(&date, "%d")),
            "today" => Some(format_date(&today(), arg.unwrap_or("%Y-%m-%d"))),
            "seq" => {
                let w = arg.and_then(|a| a.parse::<usize>().ok()).unwrap_or(1);
                Some(format!("{:0w$}", ctx.seq))
            }
            n => ctx.values.get(n).map(|v| match arg.and_then(parse_range) {
                Some((a, b)) => v.chars().skip(a.saturating_sub(1)).take(b.saturating_sub(a) + 1).collect(),
                None => v.clone(),
            }),
        };
        match value {
            Some(v) => out.push_str(&v),
            None => {
                out.push('{');
                out.push_str(inner);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// Variables `expand` always knows (besides the IPTC field ids).
const BUILTIN: &[&str] = &[
    "date", "time", "year", "month", "day", "today", "seq", "filename", "name", "ext", "folder", "make", "model", "camera", "lens", "iso", "shutter", "aperture", "focal", "serial",
];

/// `{codes}` in `text` that are not Lucida variables (e.g. another program's), as written.
pub fn unknown(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let inner = &after[..close];
        let name = inner.split_once(':').map_or(inner, |(n, _)| n);
        let ok = BUILTIN.contains(&name) || crate::iptc::field(name).is_some();
        let code = format!("{{{inner}}}");
        if !ok && !inner.is_empty() && !out.contains(&code) {
            out.push(code);
        }
        rest = &after[close + 1..];
    }
    out
}

/// "1-8" → (1, 8): a 1-based character range for substrings.
fn parse_range(a: &str) -> Option<(usize, usize)> {
    let (x, y) = a.split_once('-')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_variables() {
        let mut ctx = Context { date: Some("2025:06:11 16:05:00".into()), seq: 7, ..Default::default() };
        ctx.values.insert("camera".into(), "FUJIFILM X-E5".into());
        ctx.values.insert("filename".into(), "DSCF0204.RAF".into());
        assert_eq!(expand("{date} {time:%H.%M} {camera}", &ctx), "2025-06-11 16.05 FUJIFILM X-E5");
        assert_eq!(expand("{date:%d %B %Y}", &ctx), "11 giugno 2025");
        assert_eq!(expand("img_{seq:4}_{filename:1-8}", &ctx), "img_0007_DSCF0204");
        assert_eq!(expand("{unknown} {", &ctx), "{unknown} {");
        assert_eq!(unknown("{date:%Y} {city} {seq:4} {iptc_city} {Caption} {"), vec!["{iptc_city}".to_string(), "{Caption}".to_string()]);
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_432), (2025, 12, 10));
    }
}
