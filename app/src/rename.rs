//! Batch rename as in Bridge: a list of parts (text, date, sequence number, metadata…) that make
//! the new name, a destination (same folder, move, copy), a compatibility check for Windows, macOS
//! and Unix names, and the original name kept in `xmpMM:PreservedFileName`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::Item;
use crate::vars;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
}

impl Case {
    pub const ALL: [Case; 3] = [Case::Keep, Case::Lower, Case::Upper];
    pub fn label(self) -> &'static str {
        match self {
            Case::Keep => tx!("Originale", "Original"),
            Case::Lower => tx!("Minuscolo", "Lowercase"),
            Case::Upper => tx!("Maiuscolo", "Uppercase"),
        }
    }
    pub fn apply(self, s: &str) -> String {
        match self {
            Case::Keep => s.to_string(),
            Case::Lower => s.to_lowercase(),
            Case::Upper => s.to_uppercase(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DateSource {
    #[default]
    Captured,
    Created,
    Modified,
    Today,
}

impl DateSource {
    pub const ALL: [DateSource; 4] = [DateSource::Captured, DateSource::Created, DateSource::Modified, DateSource::Today];
    pub fn label(self) -> &'static str {
        match self {
            DateSource::Captured => tx!("Data scatto", "Date taken"),
            DateSource::Created => tx!("Data creazione file", "File created"),
            DateSource::Modified => tx!("Data modifica file", "File modified"),
            DateSource::Today => tx!("Oggi", "Today"),
        }
    }
}

/// Date formats offered in the menu (strftime subset understood by `vars::format_date`).
pub const DATE_FORMATS: &[&str] = &["%Y%m%d", "%Y-%m-%d", "%Y%m%d_%H%M%S", "%Y-%m-%d_%H-%M-%S", "%d%m%Y", "%d-%m-%Y", "%m%d%Y", "%y%m%d", "%Y", "%Y-%m", "%H%M%S", "%H%M"];

/// "%Y%m%d" → "AAAAMMGG" / "YYYYMMDD", as Bridge names the formats.
pub fn date_format_label(f: &str) -> String {
    let (y, m, d, h, mi, s, yy) = if crate::i18n::en() { ("YYYY", "MM", "DD", "HH", "MM", "SS", "YY") } else { ("AAAA", "MM", "GG", "HH", "MM", "SS", "AA") };
    f.replace("%Y", y).replace("%y", yy).replace("%m", m).replace("%d", d).replace("%H", h).replace("%M", mi).replace("%S", s)
}

/// Metadata usable in names (ids of `vars::Context`).
pub const META_FIELDS: &[(&str, &str, &str)] = &[
    ("camera", "Fotocamera", "Camera"),
    ("make", "Marca", "Make"),
    ("model", "Modello", "Model"),
    ("lens", "Obiettivo", "Lens"),
    ("iso", "ISO", "ISO"),
    ("shutter", "Tempo", "Shutter"),
    ("aperture", "Diaframma", "Aperture"),
    ("focal", "Focale", "Focal length"),
    ("serial", "Numero di serie", "Serial number"),
    ("title", "Titolo", "Title"),
    ("headline", "Headline", "Headline"),
    ("event", "Evento", "Event"),
    ("creator", "Autore", "Creator"),
    ("city", "Città", "City"),
    ("state", "Regione", "State"),
    ("country", "Paese", "Country"),
    ("location", "Località", "Sublocation"),
    ("job", "Job ID", "Job ID"),
];

pub fn meta_label(id: &str) -> String {
    META_FIELDS.iter().find(|(k, _, _)| *k == id).map(|(_, it, en)| if crate::i18n::en() { (*en).to_string() } else { (*it).to_string() }).unwrap_or_else(|| id.to_string())
}

/// One part of the new name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Token {
    Text(String),
    CurrentName(Case),
    PreservedName,
    Seq { start: usize, digits: u8 },
    Letter { upper: bool },
    Date { source: DateSource, format: String },
    Meta(String),
    Folder,
    /// The current name with `find` replaced (all occurrences, optionally ignoring case).
    Replace { find: String, with: String, ignore_case: bool },
}

impl Token {
    pub fn kinds() -> [(&'static str, Token); 9] {
        [
            (tx!("Testo", "Text"), Token::Text(String::new())),
            (tx!("Nome file corrente", "Current filename"), Token::CurrentName(Case::Keep)),
            (tx!("Nome file conservato", "Preserved filename"), Token::PreservedName),
            (tx!("Numero sequenza", "Sequence number"), Token::Seq { start: 1, digits: 4 }),
            (tx!("Lettera sequenza", "Sequence letter"), Token::Letter { upper: false }),
            (tx!("Data e ora", "Date time"), Token::Date { source: DateSource::Captured, format: "%Y%m%d".into() }),
            (tx!("Metadati", "Metadata"), Token::Meta("camera".into())),
            (tx!("Nome cartella", "Folder name"), Token::Folder),
            (tx!("Sostituzione stringa", "String substitution"), Token::Replace { find: String::new(), with: String::new(), ignore_case: false }),
        ]
    }

    pub fn kind_index(&self) -> usize {
        match self {
            Token::Text(_) => 0,
            Token::CurrentName(_) => 1,
            Token::PreservedName => 2,
            Token::Seq { .. } => 3,
            Token::Letter { .. } => 4,
            Token::Date { .. } => 5,
            Token::Meta(_) => 6,
            Token::Folder => 7,
            Token::Replace { .. } => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DestMode {
    #[default]
    Same,
    Move,
    Copy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spec {
    pub tokens: Vec<Token>,
    pub dest: DestMode,
    pub folder: Option<PathBuf>,
    /// Write the current name into `xmpMM:PreservedFileName` before renaming.
    pub preserve: bool,
    pub windows: bool,
    pub mac: bool,
    pub unix: bool,
    pub ext_case: Case,
}

impl Default for Spec {
    /// Bridge's example: "Progetto_" + date YYYYMMDD + "_" + four-digit sequence.
    fn default() -> Self {
        Spec {
            tokens: vec![Token::Text(tx!("Progetto_", "Project_").into()), Token::Date { source: DateSource::Captured, format: "%Y%m%d".into() }, Token::Text("_".into()), Token::Seq { start: 1, digits: 4 }],
            dest: DestMode::Same,
            folder: None,
            preserve: false,
            windows: true,
            mac: true,
            unix: true,
            ext_case: Case::Keep,
        }
    }
}

impl Spec {
    /// The default prefix was translated before the language was known (settings are read
    /// first): put it in the current language if the user has not changed it.
    pub fn relocalize(&mut self) {
        if let Some(Token::Text(t)) = self.tokens.first_mut()
            && (t == "Progetto_" || t == "Project_")
        {
            *t = tx!("Progetto_", "Project_").into();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub spec: Spec,
}

/// Per-photo facts the parts read, gathered once.
pub struct Facts {
    pub ctx: vars::Context,
    pub created: Option<String>,
    pub modified: Option<String>,
    pub preserved: Option<String>,
}

fn exif_time(t: std::time::SystemTime) -> Option<String> {
    let secs = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let (y, m, d) = vars::civil(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    Some(format!("{y:04}:{m:02}:{d:02} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60))
}

impl Facts {
    pub fn read(item: &Item) -> Facts {
        let md = std::fs::metadata(item.display()).ok();
        let preserved = crate::iptc::read_prop(item, PRESERVED).filter(|s| !s.is_empty());
        Facts {
            ctx: vars::Context::for_item(item, 0),
            created: md.as_ref().and_then(|m| m.created().ok()).and_then(exif_time),
            modified: md.as_ref().and_then(|m| m.modified().ok()).and_then(exif_time),
            preserved,
        }
    }
}

pub const PRESERVED: crate::xmp::Prop = crate::xmp::Prop { ns: "http://ns.adobe.com/xap/1.0/mm/", prefix: "xmpMM", name: "PreservedFileName" };

/// "a", "b", … "z", "aa", "ab", …
fn letters(mut n: usize, upper: bool) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'a' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    s.reverse();
    let s = String::from_utf8(s).unwrap_or_default();
    if upper { s.to_uppercase() } else { s }
}

fn replace_text(hay: &str, find: &str, with: &str, ignore_case: bool) -> String {
    if find.is_empty() {
        return hay.to_string();
    }
    if !ignore_case {
        return hay.replace(find, with);
    }
    let lower = hay.to_lowercase();
    let needle = find.to_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while let Some(p) = lower[i..].find(&needle) {
        out += &hay[i..i + p];
        out += with;
        i += p + needle.len();
    }
    out + &hay[i..]
}

impl Spec {
    /// The new base name (no extension) of the `n`-th photo (0-based).
    pub fn stem(&self, item: &Item, n: usize, f: &Facts) -> String {
        let mut out = String::new();
        for t in &self.tokens {
            match t {
                Token::Text(s) => out += s,
                Token::CurrentName(c) => out += &c.apply(&item.stem),
                Token::PreservedName => out += f.preserved.as_deref().map(|p| p.rsplit_once('.').map_or(p, |(a, _)| a)).unwrap_or(&item.stem),
                Token::Seq { start, digits } => out += &format!("{:0w$}", start + n, w = usize::from(*digits)),
                Token::Letter { upper } => out += &letters(n, *upper),
                Token::Date { source, format } => {
                    let d = match source {
                        DateSource::Captured => f.ctx.date.clone().or_else(|| f.modified.clone()),
                        DateSource::Created => f.created.clone().or_else(|| f.modified.clone()),
                        DateSource::Modified => f.modified.clone(),
                        DateSource::Today => exif_time(std::time::SystemTime::now()),
                    };
                    if let Some(d) = d {
                        out += &vars::format_date(&d, format);
                    }
                }
                Token::Meta(id) => out += f.ctx.values.get(id).map(String::as_str).unwrap_or(""),
                Token::Folder => out += &item.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                Token::Replace { find, with, ignore_case } => out += &replace_text(&item.stem, find, with, *ignore_case),
            }
        }
        self.compatible(&out)
    }

    /// Makes the name valid on the chosen systems: forbidden characters become "_", Windows
    /// reserved names get a "_" in front, trailing dots and spaces go, at most 200 bytes.
    pub fn compatible(&self, s: &str) -> String {
        let bad = |c: char| c == '/' || c == '\0' || c.is_control() || (self.windows && matches!(c, '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*')) || (self.mac && c == ':');
        let mut out: String = s.chars().map(|c| if bad(c) { '_' } else { c }).collect();
        if self.windows {
            out = out.trim_end_matches(['.', ' ']).to_string();
            let upper = out.to_uppercase();
            let base = upper.split('.').next().unwrap_or("");
            let reserved = matches!(base, "CON" | "PRN" | "AUX" | "NUL") || (base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT")) && base.as_bytes()[3].is_ascii_digit());
            if reserved {
                out.insert(0, '_');
            }
        }
        while out.len() > 200 {
            out.pop();
        }
        out.trim().to_string()
    }

    /// Where the renamed files go.
    pub fn dest_dir(&self, item: &Item) -> PathBuf {
        match (self.dest, &self.folder) {
            (DestMode::Same, _) | (_, None) => item.dir.clone(),
            (_, Some(f)) => f.clone(),
        }
    }
}

/// One row of the preview: current name, new name (with extension), problem if any.
pub struct Planned {
    pub from: String,
    pub to: String,
    pub conflict: bool,
}

/// New names of all photos, flagging those that repeat or would overwrite an existing file
/// (the rename itself then adds "_1", "_2"…).
pub fn plan(spec: &Spec, items: &[Item], facts: &[Facts]) -> Vec<Planned> {
    let mut seen = std::collections::HashSet::new();
    items
        .iter()
        .zip(facts)
        .enumerate()
        .map(|(n, (it, f))| {
            let stem = spec.stem(it, n, f);
            let ext = spec.ext_case.apply(&it.display().extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default());
            let dest = spec.dest_dir(it);
            let to = format!("{stem}.{ext}");
            let target = dest.join(&to);
            let own = it.files().contains(&target);
            let conflict = stem.is_empty() || !seen.insert(target.to_string_lossy().to_lowercase()) || (target.exists() && !own);
            Planned { from: it.name.clone(), to, conflict }
        })
        .collect()
}

/// After a rename: writes the original file name into the XMP of the photo's new files.
pub fn write_preserved(done: &crate::fileops::Done, original: &str) {
    let moved: Vec<&PathBuf> = done.moved.iter().map(|(_, to)| to).chain(done.created.iter()).collect();
    let has_xmp = moved.iter().any(|p| crate::catalog::ext_of(p) == "xmp");
    for p in &moved {
        let ext = crate::catalog::ext_of(p);
        let target: Option<PathBuf> = if ext == "xmp" || crate::catalog::is_jpeg(p) {
            Some((*p).clone())
        } else if !has_xmp && crate::catalog::is_raw(p) {
            Some(p.with_extension("xmp"))
        } else {
            None
        };
        if let Some(t) = target {
            let _ = crate::writer::write_with(&t, &|x| crate::xmp::set(&x, PRESERVED, Some(original)));
        }
    }
}

pub fn same_dir(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(date: &str) -> Facts {
        Facts { ctx: vars::Context { values: [("camera".to_string(), "X100F".to_string())].into(), date: Some(date.into()), seq: 0 }, created: None, modified: None, preserved: Some("DSCF0001.RAF".into()) }
    }

    fn item(name: &str) -> Item {
        Item { name: name.into(), stem: name.rsplit_once('.').map_or(name, |(a, _)| a).into(), dir: PathBuf::from("/tmp/x"), jpeg: None, raw: Some(PathBuf::from("/tmp/x").join(name)), other: None, sidecar: None, modified: None }
    }

    #[test]
    fn bridge_example() {
        let spec = Spec { tokens: vec![Token::Text("Progetto_".into()), Token::Date { source: DateSource::Captured, format: "%Y%m%d".into() }, Token::Text("_".into()), Token::Seq { start: 1, digits: 4 }], ..Spec::default() };
        let f = facts("2026:10:10 12:00:00");
        assert_eq!(spec.stem(&item("IMG_1.DNG"), 0, &f), "Progetto_20261010_0001");
        assert_eq!(spec.stem(&item("IMG_2.DNG"), 41, &f), "Progetto_20261010_0042");
    }

    #[test]
    fn parts() {
        let f = facts("2026:10:10 12:34:56");
        let it = item("DSC_0042.ARW");
        let s = |tokens: Vec<Token>| Spec { tokens, ..Spec::default() }.stem(&it, 27, &f);
        assert_eq!(s(vec![Token::Letter { upper: false }]), "ab");
        assert_eq!(s(vec![Token::Letter { upper: true }]), "AB");
        assert_eq!(s(vec![Token::CurrentName(Case::Lower)]), "dsc_0042");
        assert_eq!(s(vec![Token::PreservedName]), "DSCF0001");
        assert_eq!(s(vec![Token::Meta("camera".into()), Token::Text("-".into()), Token::Date { source: DateSource::Captured, format: "%H%M%S".into() }]), "X100F-123456");
        assert_eq!(s(vec![Token::Replace { find: "dsc".into(), with: "Roma".into(), ignore_case: true }]), "Roma_0042");
        assert_eq!(s(vec![Token::Folder]), "x");
    }

    #[test]
    fn compatibility() {
        let spec = Spec::default();
        assert_eq!(spec.compatible("a:b/c?.  "), "a_b_c_");
        assert_eq!(spec.compatible("CON"), "_CON");
        assert_eq!(spec.compatible("com1"), "_com1");
        let unix = Spec { windows: false, mac: false, ..Spec::default() };
        assert_eq!(unix.compatible("a:b?c"), "a:b?c");
        assert_eq!(letters(0, false), "a");
        assert_eq!(letters(25, false), "z");
        assert_eq!(letters(26, false), "aa");
        assert_eq!(date_format_label("%Y%m%d").len(), 8);
    }
}
