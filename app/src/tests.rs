//! End-to-end checks of the non-UI pipeline on generated files.

use std::path::Path;

use crate::{catalog, decode, meta};

fn write_jpeg(path: &Path, w: u32, h: u32) {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 128]));
    img.save(path).expect("write jpeg");
}

#[test]
fn groups_raw_jpeg_and_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    for f in ["IMG_10.JPG", "IMG_10.ARW", "IMG_10.xmp", "IMG_2.RAF", "notes.txt", ".hidden.jpg"] {
        std::fs::write(dir.path().join(f), b"x").unwrap();
    }
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let scan = catalog::scan(dir.path()).unwrap();
    assert_eq!(scan.subdirs.len(), 1);
    let names: Vec<_> = scan.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["IMG_2.RAF", "IMG_10.JPG"], "natural order, one item per group");
    let pair = &scan.items[1];
    assert!(pair.raw.is_some() && pair.jpeg.is_some() && pair.sidecar.is_some());
    assert_eq!(pair.kinds(), "JPG + ARW + XMP");
    assert_eq!(pair.write_targets().len(), 2, "sidecar for the RAW, the JPEG itself");
}

#[test]
fn decodes_jpeg_thumb_and_full() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.jpg");
    write_jpeg(&p, 4000, 3000);
    let t = decode::thumb(&p).unwrap();
    assert_eq!(t.image.size, [384, 288]);
    let f = decode::full(&p).unwrap();
    assert_eq!(f.size, [4000, 3000]);
    assert_eq!(f.screen.size[0], 3072);
    assert_eq!(f.full.as_ref().unwrap().size, [4000, 3000]);
    assert_eq!(f.orientation, 1);
}

#[test]
fn reads_rating_from_sidecar_before_embedded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.jpg"), b"\xFF\xD8<x:xmpmeta xmp:Rating=\"2\"></x:xmpmeta>").unwrap();
    std::fs::write(dir.path().join("a.xmp"), "<x:xmpmeta><rdf:Description xmp:Rating=\"5\" xmp:Label=\"Blue\"/></x:xmpmeta>").unwrap();
    std::fs::write(dir.path().join("b.jpg"), b"\xFF\xD8<x:xmpmeta xmp:Rating=\"2\"></x:xmpmeta>").unwrap();
    let scan = catalog::scan(dir.path()).unwrap();
    assert_eq!(meta::read_item(&scan.items[0]), meta::Meta { rating: 5, label: Some(meta::Label::Blue) });
    assert_eq!(meta::read_item(&scan.items[1]).rating, 2);
}

/// Real camera files in `target/corpus` (downloaded from raw.pixls.us, CC0). Skipped when absent.
#[test]
fn corpus_raw_previews() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/corpus");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut files: Vec<_> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| catalog::is_raw(p)).collect();
    files.sort();
    for p in files {
        let bytes = std::fs::read(&p).unwrap();
        let previews: Vec<String> = lucida_raw::embedded_previews(&bytes).iter().map(|v| format!("{}x{}", v.width, v.height)).collect();
        let t0 = std::time::Instant::now();
        let thumb = decode::thumb(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let t_thumb = t0.elapsed();
        let t1 = std::time::Instant::now();
        let full = decode::full(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let t_full = t1.elapsed();
        let cam = full.exif.iter().find(|(k, _)| k == "Fotocamera").map(|(_, v)| v.as_str()).unwrap_or("?");
        println!(
            "{:<45} previews [{}]  thumb {:?} in {:>4} ms  full {}  in {:>4} ms  orient {}  exif {} ({cam})",
            p.file_name().unwrap().to_string_lossy(),
            previews.join(", "),
            thumb.image.size,
            t_thumb.as_millis(),
            full.source,
            t_full.as_millis(),
            full.orientation,
            full.exif.len(),
        );
        assert!(thumb.image.size[0] > 0 && full.size[0] >= 1000, "{}: preview too small", p.display());
    }
}
