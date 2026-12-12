//! Thumbnail cache on disk: one small JPEG per photo, keyed by path, size and modification time,
//! so a changed file never shows a stale thumbnail.

use std::path::{Path, PathBuf};

use crate::decode::{self, Rgb, ThumbData};

/// File layout: `LTH2`, orientation byte, then a baseline JPEG. (`LTH1` files were written before
/// the RAF orientation was read: theirs can be wrong, so they are decoded again.)
const MAGIC: &[u8; 4] = b"LTH2";

pub fn default_dir() -> Option<PathBuf> {
    crate::paths::cache_dir().map(|d| d.join("thumbs"))
}

pub fn key(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    h.update(path.to_string_lossy().as_bytes());
    h.update(&m.len().to_le_bytes());
    h.update(&mtime.to_le_bytes());
    h.update(&decode::THUMB_PX.to_le_bytes());
    Some(format!("{:016x}", h.digest()))
}

fn file_for(dir: &Path, key: &str) -> PathBuf {
    dir.join(&key[..2]).join(format!("{key}.lth"))
}

pub fn get(dir: &Path, path: &Path) -> Option<ThumbData> {
    let k = key(path)?;
    let bytes = std::fs::read(file_for(dir, &k)).ok()?;
    if bytes.len() < 6 || &bytes[..4] != MAGIC {
        return None;
    }
    let orientation = bytes[4];
    let mut rgb = decode::decode_jpeg(&bytes[5..]).ok()?;
    decode::to_display(&mut rgb);
    Some(ThumbData { image: egui::ColorImage::from_rgb([rgb.w, rgb.h], &rgb.px), orientation })
}

pub fn put(dir: &Path, path: &Path, rgb: &Rgb, orientation: u8) {
    let Some(k) = key(path) else { return };
    let f = file_for(dir, &k);
    if let Some(parent) = f.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return;
    }
    let mut out = Vec::with_capacity(rgb.px.len() / 8);
    out.extend_from_slice(MAGIC);
    out.push(orientation);
    let enc = jpeg_encoder::Encoder::new(&mut out, 85);
    if enc.encode(&rgb.px, rgb.w as u16, rgb.h as u16, jpeg_encoder::ColorType::Rgb).is_ok() {
        let _ = crate::writer::atomic_write(&f, &out).or_else(|_| std::fs::write(&f, &out).map_err(|e| e.to_string()));
    }
}

/// Thumbnail from the cache, or decoded and stored.
pub fn thumb(dir: Option<&Path>, path: &Path) -> Result<ThumbData, String> {
    if let Some(d) = dir
        && let Some(t) = get(d, path)
    {
        return Ok(t);
    }
    let (mut rgb, orientation) = decode::thumb_rgb(path)?;
    // The cache keeps sRGB; the monitor conversion happens on the way to the screen.
    if let Some(d) = dir {
        put(d, path, &rgb, orientation);
    }
    decode::to_display(&mut rgb);
    Ok(ThumbData { image: egui::ColorImage::from_rgb([rgb.w, rgb.h], &rgb.px), orientation })
}

/// Total size and count of cached thumbnails.
pub fn usage(dir: &Path) -> (u64, usize) {
    let mut size = 0;
    let mut n = 0;
    for sub in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(sub.path()).into_iter().flatten().flatten() {
            size += f.metadata().map(|m| m.len()).unwrap_or(0);
            n += 1;
        }
    }
    (size, n)
}

pub fn clear(dir: &Path) -> std::io::Result<()> {
    if dir.exists() { std::fs::remove_dir_all(dir) } else { Ok(()) }
}

/// Builds thumbnails for every photo under `root` (the `lucida cache maintain` command).
pub fn maintain(dir: &Path, root: &Path, mut progress: impl FnMut(usize, &Path)) -> usize {
    let mut stack = vec![root.to_path_buf()];
    let mut n = 0;
    while let Some(d) = stack.pop() {
        let Ok(scan) = crate::catalog::scan(&d) else { continue };
        stack.extend(scan.subdirs);
        for it in scan.items {
            if get(dir, it.display()).is_none() && thumb(Some(dir), it.display()).is_ok() {
                n += 1;
                progress(n, it.display());
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_invalidates() {
        let cache = tempfile::tempdir().unwrap();
        let photos = tempfile::tempdir().unwrap();
        let p = photos.path().join("a.jpg");
        image::RgbImage::from_pixel(1200, 800, image::Rgb([200, 30, 30])).save(&p).unwrap();
        assert!(get(cache.path(), &p).is_none());
        let t = thumb(Some(cache.path()), &p).unwrap();
        assert_eq!(t.image.size, [384, 256]);
        let again = get(cache.path(), &p).expect("cached");
        assert_eq!(again.image.size, [384, 256]);
        assert!(again.image.pixels[1000].r() > 180, "colour survives JPEG round trip");
        // Rewriting the file changes the key.
        std::thread::sleep(std::time::Duration::from_millis(20));
        image::RgbImage::from_pixel(600, 600, image::Rgb([0, 0, 255])).save(&p).unwrap();
        assert!(get(cache.path(), &p).is_none());
        assert_eq!(usage(cache.path()).1, 1);
        assert_eq!(maintain(cache.path(), photos.path(), |_, _| {}), 1);
    }
}
