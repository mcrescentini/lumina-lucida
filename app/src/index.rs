//! Search index (redb, pure Rust): one entry per photo with the metadata people search on.
//! The files stay the source of truth; the index can be deleted and rebuilt at any time.

use std::path::{Path, PathBuf};

use redb::{Database, ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::catalog::Item;
use crate::xmp::Value;

const FILES: TableDefinition<&str, &[u8]> = TableDefinition::new("files");

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Changes whenever any file of the group (sidecar included) changes.
    pub stamp: u64,
    pub name: String,
    pub rating: i8,
    pub label: Option<String>,
    pub tagged: bool,
    pub date: Option<String>,
    pub camera: String,
    pub lens: String,
    pub iso: String,
    pub keywords: Vec<String>,
    pub title: String,
    pub description: String,
    pub creator: String,
    pub city: String,
    pub country: String,
    pub kinds: String,
    #[serde(default)]
    pub gps: Option<(f64, f64)>,
    #[serde(default)]
    pub shutter: String,
    #[serde(default)]
    pub aperture: String,
    #[serde(default)]
    pub focal: String,
}

impl Entry {
    /// Lower-case text matched by the quick filter and free-text search.
    pub fn haystack(&self) -> String {
        format!("{} {} {} {} {} {} {} {} {}", self.name, self.keywords.join(" "), self.title, self.description, self.creator, self.city, self.country, self.camera, self.lens).to_lowercase()
    }
}

pub fn stamp(item: &Item) -> u64 {
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    // Bumped when Entry gains fields, so old entries are read again.
    h.update(b"entry-v2");
    for f in item.files() {
        h.update(f.to_string_lossy().as_bytes());
        if let Ok(m) = std::fs::metadata(&f) {
            h.update(&m.len().to_le_bytes());
            if let Ok(t) = m.modified().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other)) {
                h.update(&t.as_nanos().to_le_bytes());
            }
        }
    }
    h.digest()
}

/// Reads everything the index stores for an item (first bytes of the files only).
pub fn entry_for(item: &Item) -> Entry {
    let crate::meta::Scanned { meta, date, gps } = crate::meta::read_scan(item);
    let ctx = crate::vars::Context::for_item(item, 0);
    let v = |k: &str| ctx.values.get(k).cloned().unwrap_or_default();
    let iptc = crate::iptc::read_all(item);
    let text = |k: &str| iptc.get(k).map(crate::iptc::to_text).unwrap_or_default();
    let keywords = match iptc.get("keywords") {
        Some(Value::Bag(l)) | Some(Value::Seq(l)) => l.clone(),
        _ => Vec::new(),
    };
    Entry {
        stamp: stamp(item),
        name: item.name.clone(),
        rating: meta.rating,
        label: meta.label.map(|l| l.xmp_name().to_string()),
        tagged: meta.tagged,
        date,
        camera: v("camera"),
        lens: v("lens"),
        iso: v("iso"),
        keywords,
        title: text("title"),
        description: text("description"),
        creator: text("creator"),
        city: text("city"),
        country: text("country"),
        kinds: item.kinds(),
        gps: gps.map(|g| (g.lat, g.lon)),
        shutter: v("shutter"),
        aperture: v("aperture"),
        focal: v("focal"),
    }
}

pub struct Index {
    db: Database,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Index {
    pub fn default_path() -> Option<PathBuf> {
        crate::paths::data_dir().map(|d| d.join("index.redb"))
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(err)?;
        }
        let db = Database::create(path).map_err(err)?;
        let w = db.begin_write().map_err(err)?;
        w.open_table(FILES).map_err(err)?;
        w.commit().map_err(err)?;
        Ok(Self { db })
    }

    fn key(item_path: &Path) -> String {
        item_path.to_string_lossy().into_owned()
    }

    pub fn get(&self, path: &Path) -> Option<Entry> {
        let r = self.db.begin_read().ok()?;
        let t = r.open_table(FILES).ok()?;
        let v = t.get(Self::key(path).as_str()).ok()??;
        serde_json::from_slice(v.value()).ok()
    }

    pub fn put_many(&self, entries: &[(PathBuf, Entry)]) -> Result<(), String> {
        let w = self.db.begin_write().map_err(err)?;
        {
            let mut t = w.open_table(FILES).map_err(err)?;
            for (p, e) in entries {
                let bytes = serde_json::to_vec(e).map_err(err)?;
                t.insert(Self::key(p).as_str(), bytes.as_slice()).map_err(err)?;
            }
        }
        w.commit().map_err(err)
    }

    pub fn remove(&self, paths: &[PathBuf]) -> Result<(), String> {
        let w = self.db.begin_write().map_err(err)?;
        {
            let mut t = w.open_table(FILES).map_err(err)?;
            for p in paths {
                t.remove(Self::key(p).as_str()).map_err(err)?;
            }
        }
        w.commit().map_err(err)
    }

    pub fn all(&self) -> Vec<(PathBuf, Entry)> {
        let Ok(r) = self.db.begin_read() else { return Vec::new() };
        let Ok(t) = r.open_table(FILES) else { return Vec::new() };
        let Ok(it) = t.iter() else { return Vec::new() };
        it.flatten().filter_map(|(k, v)| Some((PathBuf::from(k.value()), serde_json::from_slice(v.value()).ok()?))).collect()
    }

    pub fn len(&self) -> usize {
        self.db.begin_read().ok().and_then(|r| r.open_table(FILES).ok()).and_then(|t| t.len().ok()).unwrap_or(0) as usize
    }

    /// Brings the entries of `items` up to date; returns the fresh entries in order.
    pub fn refresh(&self, items: &[Item]) -> Vec<Entry> {
        let mut out = Vec::with_capacity(items.len());
        let mut dirty = Vec::new();
        for it in items {
            let p = it.display().to_path_buf();
            let st = stamp(it);
            match self.get(&p) {
                Some(e) if e.stamp == st => out.push(e),
                _ => {
                    let e = entry_for(it);
                    dirty.push((p, e.clone()));
                    out.push(e);
                }
            }
            if dirty.len() >= 64 {
                let _ = self.put_many(&std::mem::take(&mut dirty));
            }
        }
        let _ = self.put_many(&dirty);
        out
    }

    /// Indexes a whole folder tree (a "library"), and drops entries of files that are gone.
    pub fn index_tree(&self, root: &Path, mut progress: impl FnMut(usize)) -> usize {
        let mut stack = vec![root.to_path_buf()];
        let mut n = 0;
        while let Some(d) = stack.pop() {
            let Ok(scan) = crate::catalog::scan(&d) else { continue };
            stack.extend(scan.subdirs);
            n += self.refresh(&scan.items).len();
            progress(n);
        }
        let gone: Vec<PathBuf> = self.all().into_iter().map(|(p, _)| p).filter(|p| p.starts_with(root) && !p.exists()).collect();
        let _ = self.remove(&gone);
        n
    }
}

/// Advanced search criteria; empty fields match everything.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub name: String,
    pub text: String,
    pub keyword: String,
    pub camera: String,
    pub lens: String,
    pub min_rating: i8,
    pub label: Option<String>,
    pub tagged_only: bool,
    /// `YYYY-MM-DD`, inclusive.
    pub date_from: String,
    pub date_to: String,
    pub under: String,
    /// `lat, lon` of the centre for a radius search.
    #[serde(default)]
    pub near: String,
    #[serde(default)]
    pub radius_km: f64,
}

impl Query {
    pub fn matches(&self, path: &Path, e: &Entry) -> bool {
        let has = |hay: &str, needle: &str| needle.trim().is_empty() || hay.to_lowercase().contains(&needle.trim().to_lowercase());
        let day = e.date.as_deref().and_then(|d| d.get(..10)).map(|d| d.replace(':', "-")).unwrap_or_default();
        has(&e.name, &self.name)
            && (self.text.trim().is_empty() || self.text.to_lowercase().split_whitespace().all(|w| e.haystack().contains(w)))
            && (self.keyword.trim().is_empty() || e.keywords.iter().any(|k| k.eq_ignore_ascii_case(self.keyword.trim())))
            && has(&e.camera, &self.camera)
            && has(&e.lens, &self.lens)
            && (if self.min_rating < 0 { e.rating < 0 } else { e.rating >= self.min_rating })
            && self.label.as_ref().is_none_or(|l| e.label.as_ref() == Some(l))
            && (!self.tagged_only || e.tagged)
            && (self.date_from.is_empty() || (!day.is_empty() && day.as_str() >= self.date_from.as_str()))
            && (self.date_to.is_empty() || (!day.is_empty() && day.as_str() <= self.date_to.as_str()))
            && (self.under.trim().is_empty() || path.starts_with(self.under.trim()))
            && self.near_ok(e)
    }

    fn near_ok(&self, e: &Entry) -> bool {
        let Some((a, b)) = self.near.split_once(',') else { return true };
        let (Ok(lat), Ok(lon)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) else { return true };
        e.gps.is_some_and(|g| crate::geo::distance_km((lat, lon), g) <= self.radius_km.max(0.01))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedSearch {
    pub name: String,
    pub query: Query,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_and_searches() {
        let photos = tempfile::tempdir().unwrap();
        let db = tempfile::tempdir().unwrap();
        let sub = photos.path().join("2025/matrimonio");
        std::fs::create_dir_all(&sub).unwrap();
        for (n, r) in [("a", 5), ("b", 2), ("c", 0)] {
            image::RgbImage::from_pixel(64, 64, image::Rgb([9, 9, 9])).save(sub.join(format!("{n}.jpg"))).unwrap();
            if r > 0 {
                std::fs::write(sub.join(format!("{n}.xmp")), format!(r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmp:Rating="{r}"><dc:subject><rdf:Bag><rdf:li>sposi</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:RDF></x:xmpmeta>"#)).unwrap();
            }
        }
        let idx = Index::open(&db.path().join("i.redb")).unwrap();
        assert_eq!(idx.index_tree(photos.path(), |_| {}), 3);
        assert_eq!(idx.len(), 3);
        let all = idx.all();
        let q = |q: Query| all.iter().filter(|(p, e)| q.matches(p, e)).count();
        assert_eq!(q(Query { min_rating: 3, ..Default::default() }), 1);
        assert_eq!(q(Query { keyword: "Sposi".into(), ..Default::default() }), 2);
        assert_eq!(q(Query { text: "sposi a.jpg".into(), ..Default::default() }), 1);
        // A removed file disappears on the next indexing pass.
        std::fs::remove_file(sub.join("c.jpg")).unwrap();
        idx.index_tree(photos.path(), |_| {});
        assert_eq!(idx.len(), 2);
    }
}
