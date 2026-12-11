//! Folder scanning and file grouping: a JPEG, a RAW and an XMP sidecar with the same name are one item.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub const RAW_EXT: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw", "nef", "nrw", "orf", "pef", "raf", "raw", "rw2",
    "sr2", "srf", "srw", "x3f",
];
pub const JPEG_EXT: &[&str] = &["jpg", "jpeg", "jpe"];
pub const OTHER_EXT: &[&str] = &[
    "png", "tif", "tiff", "webp", "gif", "bmp", "heic", "heif", "hif", "exr", "hdr", "fits", "fit", "fts", "dds", "pnm", "pbm", "pgm", "ppm",
    "pam", "pfm", "pcx", "xpm", "qoi", "dpx", "cin", "tga", "ico", "cur", "psd", "psb", "pdf", "svg", "svgz", "jxl", "avif", "jp2", "j2k", "mpo", "jps",
    // Video: poster frame from the system thumbnailer, played by the default app.
    "mov", "mp4", "m4v", "avi", "mts", "m2ts", "mkv",
];

pub fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn is_raw(p: &Path) -> bool {
    RAW_EXT.contains(&ext_of(p).as_str())
}

pub const VIDEO_EXT: &[&str] = &["mov", "mp4", "m4v", "avi", "mts", "m2ts", "mkv"];

pub fn is_video(p: &Path) -> bool {
    VIDEO_EXT.contains(&ext_of(p).as_str())
}

pub fn is_jpeg(p: &Path) -> bool {
    JPEG_EXT.contains(&ext_of(p).as_str())
}

#[derive(Clone, Debug)]
pub struct Item {
    /// Name shown in the UI (file name of the displayed file).
    pub name: String,
    pub stem: String,
    pub dir: PathBuf,
    pub jpeg: Option<PathBuf>,
    pub raw: Option<PathBuf>,
    pub other: Option<PathBuf>,
    /// Existing XMP sidecar, if any.
    pub sidecar: Option<PathBuf>,
    /// Modification time of the displayed file.
    pub modified: Option<std::time::SystemTime>,
}

impl Item {
    /// The file that is decoded for display: the camera JPEG when there is one (fast), else the RAW's
    /// embedded preview, else the other image.
    pub fn display(&self) -> &Path {
        self.jpeg.as_deref().or(self.raw.as_deref()).or(self.other.as_deref()).expect("item has at least one image")
    }

    /// Lightroom / Photo Mechanic convention: `IMG_0001.CR2` → `IMG_0001.xmp`.
    pub fn sidecar_path(&self) -> PathBuf {
        self.sidecar.clone().unwrap_or_else(|| self.dir.join(format!("{}.xmp", self.stem)))
    }

    /// Files that metadata edits are written to: the sidecar for a RAW, the file itself otherwise.
    pub fn write_targets(&self) -> Vec<PathBuf> {
        let mut v = Vec::new();
        // RAW and formats we cannot write into yet (PNG, TIFF, WebP…) get a sidecar.
        if self.raw.is_some() || self.other.is_some() {
            v.push(self.sidecar_path());
        }
        v.extend(self.jpeg.iter().cloned());
        v
    }

    /// Short description of the grouped files, e.g. "JPG + CR2 + XMP".
    pub fn kinds(&self) -> String {
        let mut parts = Vec::new();
        for p in [&self.jpeg, &self.raw, &self.other].into_iter().flatten() {
            parts.push(ext_of(p).to_ascii_uppercase());
        }
        if self.sidecar.is_some() {
            parts.push("XMP".into());
        }
        parts.join(" + ")
    }
}

pub struct Scan {
    pub subdirs: Vec<PathBuf>,
    pub items: Vec<Item>,
}

/// Natural sort key: digits compare by value, so IMG_2 comes before IMG_10.
pub fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut n = 0u64;
            while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                n = n.saturating_mul(10).saturating_add(u64::from(d as u8 - b'0'));
                chars.next();
            }
            out.push((0, n, String::new()));
        } else {
            let mut t = String::new();
            while let Some(&d) = chars.peek().filter(|d| !d.is_ascii_digit()) {
                t.extend(d.to_lowercase());
                chars.next();
            }
            out.push((1, 0, t));
        }
    }
    out
}

pub fn is_image_or_sidecar(p: &Path) -> bool {
    let e = ext_of(p);
    e == "xmp" || RAW_EXT.contains(&e.as_str()) || JPEG_EXT.contains(&e.as_str()) || OTHER_EXT.contains(&e.as_str())
}

/// Groups files that share folder and base name into items (RAW + JPEG + XMP → one item).
pub fn group(paths: impl IntoIterator<Item = PathBuf>) -> Vec<Item> {
    let mut groups: BTreeMap<(PathBuf, String), Item> = BTreeMap::new();
    for path in paths {
        if !is_image_or_sidecar(&path) {
            continue;
        }
        let ext = ext_of(&path);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let item = groups.entry((dir.clone(), stem.to_lowercase())).or_insert_with(|| Item {
            name: String::new(),
            stem: stem.clone(),
            dir,
            jpeg: None,
            raw: None,
            other: None,
            sidecar: None,
            modified: None,
        });
        if ext == "xmp" {
            item.sidecar = Some(path);
        } else if JPEG_EXT.contains(&ext.as_str()) {
            item.jpeg.get_or_insert(path);
        } else if RAW_EXT.contains(&ext.as_str()) {
            item.raw.get_or_insert(path);
        } else {
            item.other.get_or_insert(path);
        }
    }
    let mut items: Vec<Item> = groups
        .into_values()
        .filter(|i| i.jpeg.is_some() || i.raw.is_some() || i.other.is_some())
        .map(|mut i| {
            i.name = i.display().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            i.modified = std::fs::metadata(i.display()).and_then(|m| m.modified()).ok();
            i
        })
        .collect();
    items.sort_by_cached_key(|i| natural_key(&i.name));
    items
}

pub fn scan(dir: &Path) -> io::Result<Scan> {
    let mut subdirs = Vec::new();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() || (ft.is_symlink() && path.is_dir()) {
            subdirs.push(path);
        } else {
            files.push(path);
        }
    }
    let items = group(files);
    subdirs.sort_by_cached_key(|p| natural_key(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    Ok(Scan { subdirs, items })
}

impl Item {
    /// Every file of the group, sidecar included (also one created after the folder was scanned).
    pub fn files(&self) -> Vec<PathBuf> {
        let side = self.current_sidecar();
        [&self.jpeg, &self.raw, &self.other, &side].into_iter().flatten().cloned().collect()
    }

    /// The sidecar as it is on disk now: Lucida creates one at the first edit of a RAW.
    pub fn current_sidecar(&self) -> Option<PathBuf> {
        self.sidecar.clone().or_else(|| {
            let p = self.sidecar_path();
            p.exists().then_some(p)
        })
    }
}
