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
    assert_eq!(meta::read_item(&scan.items[0]), meta::Meta { rating: 5, label: Some(meta::Label::Blue), tagged: false, orientation: None });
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
        assert!(full.exif.iter().all(|(_, v)| !v.contains("\"\"")), "{:?}", full.exif);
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

#[test]
fn writes_rating_label_tag_into_jpeg_and_sidecar() {
    use crate::writer::{Change, write_target};
    let dir = tempfile::tempdir().unwrap();
    let jpg = dir.path().join("pair.jpg");
    write_jpeg(&jpg, 640, 480);
    std::fs::write(dir.path().join("pair.arw"), b"raw").unwrap();
    let before = decode::full(&jpg).unwrap().screen;
    let scan = catalog::scan(dir.path()).unwrap();
    let item = &scan.items[0];
    let change = Change { rating: Some(4), label: Some(Some(meta::Label::Yellow)), tagged: Some(true), orientation: None };
    for t in item.write_targets() {
        write_target(&t, &change).unwrap();
    }
    // The sidecar now exists; rescan so the item knows it.
    let scan = catalog::scan(dir.path()).unwrap();
    let m = meta::read_item(&scan.items[0]);
    assert_eq!(m, meta::Meta { rating: 4, label: Some(meta::Label::Yellow), tagged: true, orientation: None });
    // The JPEG carries the same values, and its pixels are unchanged.
    let bytes = std::fs::read(&jpg).unwrap();
    let x = crate::jpegmeta::read_xmp(&bytes).unwrap();
    assert_eq!(meta::parse_xmp(x).unwrap().rating, 4);
    assert_eq!(decode::full(&jpg).unwrap().screen.pixels, before.pixels);
    // Second edit changes only what it names.
    write_target(&jpg, &Change { rating: Some(1), ..Default::default() }).unwrap();
    let x = crate::jpegmeta::read_xmp(&std::fs::read(&jpg).unwrap()).unwrap().to_string();
    let m = meta::parse_xmp(&x).unwrap();
    assert_eq!((m.rating, m.label, m.tagged), (1, Some(meta::Label::Yellow), true));
    assert!(!dir.path().read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("lucida-tmp")));
}

#[test]
fn sidecar_merge_keeps_foreign_properties() {
    use crate::writer::{Change, write_target};
    let dir = tempfile::tempdir().unwrap();
    let side = dir.path().join("x.xmp");
    let lr = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/" crs:Exposure2012="+1.00" crs:Temperature="5600"/>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;
    std::fs::write(&side, lr).unwrap();
    write_target(&side, &Change { rating: Some(5), ..Default::default() }).unwrap();
    let out = std::fs::read_to_string(&side).unwrap();
    assert!(out.starts_with("<?xpacket begin") && out.trim_end().ends_with("<?xpacket end=\"w\"?>"));
    assert!(out.contains(r#"crs:Exposure2012="+1.00""#) && out.contains(r#"crs:Temperature="5600""#));
    assert_eq!(meta::parse_xmp(&out).unwrap().rating, 5);
}

#[test]
fn capture_date_from_corpus_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/corpus");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if !catalog::is_raw(&p) {
            continue;
        }
        let mut head = std::fs::read(&p).unwrap();
        head.truncate(4 << 20);
        let d = meta::capture_date(&head);
        println!("{:<45} {:?}", p.file_name().unwrap().to_string_lossy(), d);
        assert!(d.is_some(), "{}: no capture date in first 4 MB", p.display());
    }
}

#[test]
fn template_with_variables_through_the_writer() {
    use crate::iptc::{Edit, Mode};
    use crate::writer::{Change, Job, Outcome, Writer};
    let dir = tempfile::tempdir().unwrap();
    write_jpeg(&dir.path().join("evento.jpg"), 320, 200);
    std::fs::write(dir.path().join("evento.raf"), b"raw").unwrap();
    let scan = catalog::scan(dir.path()).unwrap();
    let item = scan.items[0].clone();
    let w = Writer::new(egui::Context::default());
    let edits = vec![
        Edit { field: "title".into(), mode: Mode::Replace, text: "{name} n.{seq:3}".into() },
        Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna Rossi".into() },
        Edit { field: "keywords".into(), mode: Mode::Append, text: "evento, Luoghi|Italia|Roma".into() },
        Edit { field: "city".into(), mode: Mode::Replace, text: "Roma".into() },
    ];
    w.send(Job { epoch: 1, targets: item.write_targets(), change: Change { rating: Some(3), ..Default::default() }, iptc: edits, item: Some(item), seq: 12, date: None, gps: None });
    match w.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap() {
        Outcome::Saved => {}
        Outcome::Failed { err, path, .. } => panic!("{}: {err}", path.display()),
    }
    let scan = catalog::scan(dir.path()).unwrap();
    let all = crate::iptc::read_all(&scan.items[0]);
    use crate::xmp::Value;
    assert_eq!(all.get("title"), Some(&Value::LangAlt("evento n.012".into())));
    assert_eq!(all.get("creator"), Some(&Value::Seq(vec!["Anna Rossi".into()])));
    assert_eq!(all.get("keywords"), Some(&Value::Bag(vec!["evento".into(), "Roma".into()])));
    assert_eq!(all.get("hier_keywords"), Some(&Value::Bag(vec!["Luoghi|Italia|Roma".into()])));
    assert_eq!(meta::read_item(&scan.items[0]).rating, 3);
    // The JPEG received the same metadata as the RAW's sidecar.
    let jx = crate::jpegmeta::read_xmp(&std::fs::read(dir.path().join("evento.jpg")).unwrap()).unwrap().to_string();
    assert_eq!(crate::xmp::get(&jx, crate::iptc::field("city").unwrap().prop), Some(Value::Text("Roma".into())));
}

/// Import of an `.xmp` file through the app: preview window drawn, applied to the photo, codes
/// Lucida doesn't know left out.
#[test]
fn xmp_import_applies_to_the_photo() {
    unsafe {
        std::env::set_var("LUCIDA_NO_REMOTE", "1");
    }
    let dir = tempfile::tempdir().unwrap();
    let photos = dir.path().join("foto");
    std::fs::create_dir(&photos).unwrap();
    write_jpeg(&photos.join("a.jpg"), 320, 200);
    let xmp = dir.path().join("modello.xmp");
    std::fs::write(
        &xmp,
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" photoshop:City="Roma" photoshop:Headline="{pm_code}">
<dc:subject><rdf:Bag><rdf:li>concerto</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:RDF></x:xmpmeta>"#,
    )
    .unwrap();
    let start = photos.clone();
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |cc| crate::app::App::new(cc, Some(start.clone())));
    let ctx = egui::Context::default();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < end && h.state_mut().run_action("list", &ctx).map(|l| l.lines().count()).unwrap_or(0) < 1 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    h.state_mut().run_action("first", &ctx).unwrap();
    h.state_mut().run_action(&format!("meta.import_xmp.file {}", xmp.display()), &ctx).unwrap();
    for _ in 0..5 {
        h.step();
    }
    h.state_mut().run_action("meta.import_xmp.apply", &ctx).unwrap();
    assert!(h.state_mut().run_action("meta.import_xmp.apply", &ctx).is_err(), "the preview closes once applied");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let item = || catalog::scan(&photos).unwrap().items[0].clone();
    while std::time::Instant::now() < end && !crate::iptc::read_all(&item()).contains_key("city") {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let all = crate::iptc::read_all(&item());
    use crate::xmp::Value;
    assert_eq!(all.get("city"), Some(&Value::Text("Roma".into())));
    assert_eq!(all.get("keywords"), Some(&Value::Bag(vec!["concerto".into()])));
    assert_eq!(all.get("headline"), None, "an unknown code is not written");
}

#[test]
fn peaking_and_clipping_overlays() {
    let dir = tempfile::tempdir().unwrap();
    let sharp = dir.path().join("sharp.jpg");
    let soft = dir.path().join("soft.jpg");
    image::RgbImage::from_fn(800, 600, |x, y| if (x / 8 + y / 8) % 2 == 0 { image::Rgb([255, 255, 255]) } else { image::Rgb([0, 0, 0]) }).save(&sharp).unwrap();
    image::RgbImage::from_fn(800, 600, |x, _| { let v = (x * 255 / 800) as u8; image::Rgb([v, v, v]) }).save(&soft).unwrap();
    let count = |img: &egui::ColorImage| img.pixels.iter().filter(|p| p.a() > 0).count();
    let s = decode::full(&sharp).unwrap();
    let f = decode::full(&soft).unwrap();
    assert!(count(&s.peaking) > 10 * count(&f.peaking).max(1), "sharp {} soft {}", count(&s.peaking), count(&f.peaking));
    assert!(count(&s.clipping) > 1000, "checkerboard has pure white and black");
    assert_eq!(s.histogram[3].iter().map(|&v| u64::from(v)).sum::<u64>(), 800 * 600);
}

#[test]
fn date_and_gps_written_and_read_back() {
    use crate::writer::{Change, Job, Outcome, Writer};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.arw"), b"raw").unwrap();
    let item = catalog::scan(dir.path()).unwrap().items.remove(0);
    let w = Writer::new(egui::Context::default());
    let g = crate::geo::Gps { lat: 45.4642, lon: 9.19, dir: None };
    w.send(Job { epoch: 1, targets: item.write_targets(), change: Change::default(), iptc: Vec::new(), item: None, seq: 0, date: Some("2025:06:11 16:05:00".into()), gps: Some(Some(g)) });
    assert!(matches!(w.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), Outcome::Saved));
    let item = catalog::scan(dir.path()).unwrap().items.remove(0);
    let s = meta::read_scan(&item);
    assert_eq!(s.date.as_deref(), Some("2025:06:11 16:05:00"));
    let got = s.gps.unwrap();
    assert!((got.lat - 45.4642).abs() < 1e-6 && (got.lon - 9.19).abs() < 1e-6);
}

#[test]
fn colour_management_and_extra_formats() {
    let dir = tempfile::tempdir().unwrap();
    // A saturated green JPEG tagged Adobe RGB must come out less saturated in sRGB terms… or rather,
    // converted: the pixels differ from the untagged decode.
    let plain = dir.path().join("plain.jpg");
    image::RgbImage::from_pixel(64, 64, image::Rgb([20, 200, 40])).save(&plain).unwrap();
    let bytes = std::fs::read(&plain).unwrap();
    let icc = lucida_cms::Builtin::AdobeRgbCompat.profile().to_bytes();
    let mut payload = b"ICC_PROFILE\0\x01\x01".to_vec();
    payload.extend_from_slice(&icc);
    let mut seg = vec![0xFF, 0xE2];
    seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(&payload);
    let mut tagged = bytes[..2].to_vec();
    tagged.extend_from_slice(&seg);
    tagged.extend_from_slice(&bytes[2..]);
    let tp = dir.path().join("adobe.jpg");
    std::fs::write(&tp, &tagged).unwrap();
    assert_eq!(decode::jpeg_icc(&tagged).as_deref(), Some(icc.as_slice()));
    let a = decode::full(&plain).unwrap().screen.pixels[100];
    let b = decode::full(&tp).unwrap().screen.pixels[100];
    assert!(b.g() > a.g() || b.r() < a.r(), "Adobe RGB green is more saturated than sRGB: {a:?} vs {b:?}");
    // A Netpbm file goes through the PhotoSplice codecs.
    let ppm = dir.path().join("x.ppm");
    let mut data = b"P6\n2 1\n255\n".to_vec();
    data.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
    std::fs::write(&ppm, data).unwrap();
    let f = decode::full(&ppm).unwrap();
    assert_eq!(f.size, [2, 1]);
    assert_eq!(f.screen.pixels[0], egui::Color32::from_rgb(255, 0, 0));
    assert!(catalog::is_image_or_sidecar(Path::new("a.HEIC")));
}

/// Developing a real Sony RAW whose preview is only 1616 px (needs `target/corpus`).
#[test]
fn corpus_develops_sony_raw() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/corpus/SONY_ILCE-6400A_DSC04880.ARW");
    if !p.exists() {
        return;
    }
    let t = std::time::Instant::now();
    match decode::full_developed(&p, decode::Detail::Full) {
        Ok(f) => {
            println!("developed {:?} in {:?}: {}", f.size, t.elapsed(), f.source);
            assert!(f.size[0] > 4000, "full sensor resolution");
        }
        Err(e) => println!("develop not supported for this file: {e}"),
    }
}

/// "Applica" on a RAW without sidecar: the editor re-reads the item scanned *before* the sidecar existed.
#[test]
fn iptc_reload_sees_sidecar_created_after_scan() {
    use crate::iptc::{Edit, Mode};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("DSC1.ARW"), b"raw").unwrap();
    let stale = catalog::scan(dir.path()).unwrap().items.remove(0);
    assert!(stale.sidecar.is_none());
    for t in stale.write_targets() {
        crate::writer::write_with(&t, &|x| crate::iptc::apply_edits(x, &[Edit { field: "title".into(), mode: Mode::Replace, text: "Prova".into() }])).unwrap();
    }
    let all = crate::iptc::read_all(&stale);
    assert_eq!(all.get("title"), Some(&crate::xmp::Value::LangAlt("Prova".into())), "read back through the stale item");
    let s = meta::read_scan(&stale);
    let _ = s;
}

#[test]
fn reads_photoshop_files() {
    use lucida_psd::builder::{PixelData, PsdBuilder};
    use lucida_psd::header::ColorMode;
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (40u32, 30u32);
    let mut rgba = Vec::new();
    for _ in 0..w * h {
        rgba.extend_from_slice(&[200, 40, 20, 255]);
    }
    let mut b = PsdBuilder::new(w, h);
    b.composite(PixelData::Rgba8(rgba));
    std::fs::write(dir.path().join("a.psd"), b.to_bytes().unwrap()).unwrap();
    let mut b16 = PsdBuilder::new(w, h).depth(16);
    b16.composite(PixelData::Rgba16([65535, 0, 0, 65535].repeat((w * h) as usize)));
    std::fs::write(dir.path().join("b.psd"), b16.to_bytes().unwrap()).unwrap();
    let mut bc = PsdBuilder::new(w, h).color_mode(ColorMode::Cmyk);
    // Pure cyan ink (builder takes ink amounts, 255 = full).
    bc.composite(PixelData::Cmyka8([255u8, 0, 0, 0, 255].repeat((w * h) as usize)));
    std::fs::write(dir.path().join("c.psd"), bc.to_bytes().unwrap()).unwrap();
    let a = decode::full(&dir.path().join("a.psd")).unwrap();
    assert_eq!(a.size, [40, 30]);
    assert_eq!(a.screen.pixels[0], egui::Color32::from_rgb(200, 40, 20));
    assert_eq!(decode::full(&dir.path().join("b.psd")).unwrap().screen.pixels[5], egui::Color32::from_rgb(255, 0, 0));
    let c = decode::full(&dir.path().join("c.psd")).unwrap().screen.pixels[0];
    assert!(c.r() < 40 && c.g() > 200 && c.b() > 200, "cyan: {c:?}");
    assert_eq!(catalog::scan(dir.path()).unwrap().items.len(), 3);
}

/// The user's DJI DNG (preview 960×720) develops at sensor resolution (needs `rawwe/`).
#[test]
fn user_dji_dng_develops() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe/DJI_20261010112312_0001_D.DNG");
    if !p.exists() {
        return;
    }
    let t = std::time::Instant::now();
    let f = decode::full_developed(&p, decode::Detail::Full).unwrap();
    println!("DJI DNG developed {:?} in {:?}", f.size, t.elapsed());
    assert!(f.size[0] > 3000);
}

#[test]
fn renders_first_pdf_page() {
    // A contact sheet made by Lucida itself is a convenient real PDF.
    let dir = tempfile::tempdir().unwrap();
    image::RgbImage::from_pixel(300, 200, image::Rgb([10, 120, 220])).save(dir.path().join("p.jpg")).unwrap();
    let items = catalog::scan(dir.path()).unwrap().items;
    std::fs::write(dir.path().join("sheet.pdf"), crate::output::contact_sheet(&items, 2, 2, "Titolo", "{filename}", |_| {})).unwrap();
    let f = decode::full(&dir.path().join("sheet.pdf")).unwrap();
    assert!(f.size[1] > f.size[0], "A4 portrait: {:?}", f.size);
    assert!(f.source.starts_with("PDF"));
    let blueish = f.screen.pixels.iter().filter(|p| p.b() > 180 && p.r() < 60).count();
    assert!(blueish > 100, "the embedded photo is drawn");
    let t = decode::thumb(&dir.path().join("sheet.pdf")).unwrap();
    assert_eq!(t.image.size[1], 384);
}

/// Interoperability on the user's own files (copies in a temp dir; skipped without `rawwe/`).
#[test]
fn user_adobe_sidecar_round_trip() {
    use crate::writer::{Change, write_target};
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
    if !src.join("MCF43730.xmp").exists() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for f in ["MCF43730.RAF", "MCF43730.JPG", "MCF43730.xmp"] {
        std::fs::copy(src.join(f), dir.path().join(f)).unwrap();
    }
    let item = catalog::scan(dir.path()).unwrap().items.remove(0);
    let before = std::fs::read_to_string(dir.path().join("MCF43730.xmp")).unwrap();
    // What Adobe wrote is read as Adobe meant it.
    let m = meta::read_item(&item);
    assert_eq!((m.rating, m.label), (0, Some(meta::Label::Red)));
    assert_eq!(crate::iptc::read_all(&item).get("title"), Some(&crate::xmp::Value::LangAlt("TEST DI METADATI".into())));
    // A rating from Lucida keeps every Camera Raw setting byte for byte.
    write_target(&dir.path().join("MCF43730.xmp"), &Change { rating: Some(4), label: Some(Some(meta::Label::Green)), ..Default::default() }).unwrap();
    let after = std::fs::read_to_string(dir.path().join("MCF43730.xmp")).unwrap();
    let crs = |s: &str| s.lines().filter(|l| l.contains("crs:")).map(str::trim).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(crs(&before), crs(&after), "Camera Raw settings untouched");
    assert_eq!(crs(&before).len(), crs(&after).len());
    assert!(after.contains(r#"xmp:Rating="4""#) && after.contains(r#"xmp:Label="Green""#));
    roxmltree::Document::parse(crate::meta::find_xmp(after.as_bytes()).unwrap()).unwrap();
    // Only the two attributes changed.
    let diff = before.lines().zip(after.lines()).filter(|(a, b)| a != b).count();
    assert_eq!(diff, 2, "minimal change");
}

#[test]
fn jpeg_gets_iim_in_sync_and_old_iim_is_read() {
    use crate::iptc::{Edit, Mode};
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.jpg");
    write_jpeg(&p, 64, 48);
    crate::writer::write_with(&p, &|x| crate::iptc::apply_edits(x, &[
        Edit { field: "title".into(), mode: Mode::Replace, text: "Concerto".into() },
        Edit { field: "keywords".into(), mode: Mode::Replace, text: "musica, live".into() },
    ])).unwrap();
    let iim = crate::iim::read_jpeg(&std::fs::read(&p).unwrap()).expect("IIM written");
    let f = crate::iim::fields(&iim);
    assert!(f.iter().any(|(id, v)| *id == "keywords" && *v == crate::xmp::Value::Bag(vec!["musica".into(), "live".into()])));
    // Clearing the title in XMP clears it in IIM too.
    crate::writer::write_with(&p, &|x| crate::iptc::apply_edits(x, &[Edit { field: "title".into(), mode: Mode::Clear, text: String::new() }])).unwrap();
    let f = crate::iim::fields(&crate::iim::read_jpeg(&std::fs::read(&p).unwrap()).unwrap());
    assert!(!f.iter().any(|(id, _)| *id == "title"));
    // A JPEG with IIM only (no XMP) shows its fields.
    let old = dir.path().join("old.jpg");
    write_jpeg(&old, 32, 32);
    let iim = crate::iim::build(|id| (id == "city").then(|| crate::xmp::Value::Text("Napoli".into()))).unwrap();
    std::fs::write(&old, crate::iim::replace_in_jpeg(&std::fs::read(&old).unwrap(), Some(&iim)).unwrap()).unwrap();
    let item = catalog::scan(dir.path()).unwrap().items.into_iter().find(|i| i.name == "old.jpg").unwrap();
    assert_eq!(crate::iptc::read_all(&item).get("city"), Some(&crate::xmp::Value::Text("Napoli".into())));
    assert!(decode::full(&p).is_ok(), "the JPEG still decodes");
}

/// Writes a tagged JPEG to $LUCIDA_KEEP_IIM for checking with other readers.
#[test]
fn keep_iim_sample() {
    let Ok(out) = std::env::var("LUCIDA_KEEP_IIM") else { return };
    use crate::iptc::{Edit, Mode};
    let p = Path::new(&out).join("iimcheck.jpg");
    write_jpeg(&p, 200, 150);
    crate::writer::write_with(&p, &|x| crate::iptc::apply_edits(x, &[
        Edit { field: "title".into(), mode: Mode::Replace, text: "Concerto in piazza".into() },
        Edit { field: "description".into(), mode: Mode::Replace, text: "Didascalia di prova àèìòù".into() },
        Edit { field: "keywords".into(), mode: Mode::Replace, text: "musica, live, Roma".into() },
        Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna Rossi".into() },
        Edit { field: "city".into(), mode: Mode::Replace, text: "Roma".into() },
    ])).unwrap();
}

#[test]
fn editor_sees_common_and_mixed_values() {
    use crate::iptc::{Edit, Mode};
    let dir = tempfile::tempdir().unwrap();
    for (n, city) in [("a", "Roma"), ("b", "Milano")] {
        let p = dir.path().join(format!("{n}.jpg"));
        write_jpeg(&p, 32, 32);
        crate::writer::write_with(&p, &|x| crate::iptc::apply_edits(x, &[
            Edit { field: "city".into(), mode: Mode::Replace, text: city.into() },
            Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna".into() },
        ])).unwrap();
    }
    let items = catalog::scan(dir.path()).unwrap().items;
    let (common, mixed) = crate::app::common_values_for_tests(&items);
    assert_eq!(common.get("creator"), Some(&crate::xmp::Value::Seq(vec!["Anna".into()])));
    assert!(!common.contains_key("city") && mixed.contains("city"));
}

/// Builds `$LUCIDA_INTEROP/` with copies of the user's photos tagged by Lucida, for checking in
/// Lightroom, Bridge and Photo Mechanic.
#[test]
fn make_interop_folder() {
    let Ok(out) = std::env::var("LUCIDA_INTEROP") else { return };
    use crate::iptc::{Edit, Mode};
    use crate::writer::{Change, write_with};
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
    let out = Path::new(&out);
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out).unwrap();
    for f in ["MCF43731.RAF", "MCF43731.JPG", "DJI_20261010112402_0007_D.DNG"] {
        std::fs::copy(src.join(f), out.join(f)).unwrap();
    }
    let edits = vec![
        Edit { field: "title".into(), mode: Mode::Replace, text: "Interop Lucida".into() },
        Edit { field: "description".into(), mode: Mode::Replace, text: "Didascalia scritta da Lucida: àèìòù".into() },
        Edit { field: "keywords".into(), mode: Mode::Replace, text: "lucida-test, Luoghi|Italia|Umbria".into() },
        Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna Rossi".into() },
        Edit { field: "rights".into(), mode: Mode::Replace, text: "© 2026 Anna Rossi".into() },
        Edit { field: "city".into(), mode: Mode::Replace, text: "Perugia".into() },
        Edit { field: "country".into(), mode: Mode::Replace, text: "Italia".into() },
    ];
    let change = Change { rating: Some(4), label: Some(Some(meta::Label::Green)), tagged: Some(true), orientation: None };
    for it in catalog::scan(out).unwrap().items {
        for t in it.write_targets() {
            write_with(&t, &|x| crate::iptc::apply_edits(change.apply_xmp(x)?, &edits)).unwrap();
        }
    }
}


#[test]
fn quick_exif_thumbnail_from_user_files() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
    for f in ["MCF43727.JPG", "MCF43727.RAF"] {
        let p = src.join(f);
        if !p.exists() {
            return;
        }
        let t = std::time::Instant::now();
        let q = decode::quick_thumb(&p).expect("EXIF thumbnail");
        println!("{f}: EXIF thumbnail {:?} in {:?}", q.image.size, t.elapsed());
        assert!(q.image.size[0] >= 120);
    }
}

/// Timings on the user's folder (release: `cargo test --release bench_user -- --nocapture`).
#[test]
fn bench_user_folder() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
    let Ok(scan) = catalog::scan(&src) else { return };
    let items = scan.items;
    let t = std::time::Instant::now();
    let q: usize = items.iter().filter(|i| decode::quick_thumb(i.display()).is_some()).count();
    let quick = t.elapsed();
    let t = std::time::Instant::now();
    for i in &items {
        let _ = decode::thumb(i.display()).unwrap();
    }
    let thumbs = t.elapsed();
    let cache = tempfile::tempdir().unwrap();
    for i in &items {
        let _ = crate::cache::thumb(Some(cache.path()), i.display()).unwrap();
    }
    let t = std::time::Instant::now();
    for i in &items {
        let _ = crate::cache::thumb(Some(cache.path()), i.display()).unwrap();
    }
    let cached = t.elapsed();
    let t = std::time::Instant::now();
    for i in &items {
        let _ = decode::full(i.display()).unwrap();
    }
    let fulls = t.elapsed();
    let n = items.len() as u32;
    println!("{n} photos (1 thread): EXIF placeholders {q} in {quick:?} | thumbnails cold {:?}/photo, cached {:?}/photo | full view {:?}/photo", thumbs / n, cached / n, fulls / n);
}

fn jpeg_bytes(w: u32, h: u32, c: [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(w, h, image::Rgb(c)).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[test]
fn extra_formats_svg_gif_stereo_zip() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    // SVG
    std::fs::write(dir.path().join("a.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="200" height="100" fill="rgb(255,0,0)"/></svg>"#).unwrap();
    let s = decode::full(&dir.path().join("a.svg")).unwrap();
    assert!(s.size[0] > s.size[1] && s.screen.pixels[10] == egui::Color32::from_rgb(255, 0, 0), "{:?}", s.screen.pixels[10]);
    // Animated GIF with 3 frames
    {
        let f = std::fs::File::create(dir.path().join("anim.gif")).unwrap();
        let mut enc = image::codecs::gif::GifEncoder::new(f);
        for c in [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
            let frame = image::Frame::from_parts(image::RgbaImage::from_pixel(20, 20, image::Rgba(c)), 0, 0, image::Delay::from_numer_denom_ms(100, 1));
            enc.encode_frame(frame).unwrap();
        }
    }
    let g = decode::full(&dir.path().join("anim.gif")).unwrap();
    assert_eq!(g.frames.len(), 3);
    assert_eq!(g.frames[1].0.pixels[0], egui::Color32::from_rgb(0, 255, 0));
    // JPS: right eye on the left half (red), left eye on the right half (blue)
    let mut sbs = image::RgbImage::new(200, 100);
    for (x, _, p) in sbs.enumerate_pixels_mut() {
        *p = if x < 100 { image::Rgb([250, 0, 0]) } else { image::Rgb([0, 0, 250]) };
    }
    sbs.save(dir.path().join("s.jps").with_extension("jpg")).unwrap();
    std::fs::rename(dir.path().join("s.jpg"), dir.path().join("s.jps")).unwrap();
    decode::STEREO.store(0, Ordering::Relaxed);
    let left = decode::full(&dir.path().join("s.jps")).unwrap();
    assert_eq!(left.size, [100, 100]);
    assert!(left.screen.pixels[5050].b() > 200, "left eye = right half");
    decode::STEREO.store(1, Ordering::Relaxed);
    let ana = decode::full(&dir.path().join("s.jps")).unwrap().screen.pixels[5050];
    assert!(ana.r() < 40 && ana.b() < 40, "anaglyph: red from the (blue) left eye, cyan from the (red) right eye: {ana:?}");
    decode::STEREO.store(2, Ordering::Relaxed);
    assert_eq!(decode::full(&dir.path().join("s.jps")).unwrap().size, [200, 100]);
    // MPO: first picture + MPF index pointing at the second picture
    let first = jpeg_bytes(64, 48, [200, 20, 20]);
    let second = jpeg_bytes(64, 48, [20, 20, 200]);
    let mut mpf = b"MPF\0".to_vec();
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    t.extend_from_slice(&1u16.to_le_bytes());
    t.extend_from_slice(&0xB002u16.to_le_bytes());
    t.extend_from_slice(&7u16.to_le_bytes());
    t.extend_from_slice(&32u32.to_le_bytes());
    t.extend_from_slice(&26u32.to_le_bytes()); // entries at offset 26
    t.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(t.len(), 26);
    let seg_len = 2 + 4 + 26 + 32;
    let first_len = first.len() + 2 + seg_len;
    let second_off_from_mpf = first_len - (2 + 2 + 2 + 4); // file offset of second minus MPF header start (SOI+marker+len+"MPF\0")
    for (attr, size, off) in [(0x20030000u32, first_len as u32, 0u32), (0, second.len() as u32, second_off_from_mpf as u32)] {
        t.extend_from_slice(&attr.to_le_bytes());
        t.extend_from_slice(&size.to_le_bytes());
        t.extend_from_slice(&off.to_le_bytes());
        t.extend_from_slice(&0u32.to_le_bytes());
    }
    mpf.extend_from_slice(&t);
    let mut mpo = first[..2].to_vec();
    mpo.extend_from_slice(&[0xFF, 0xE2]);
    mpo.extend_from_slice(&((mpf.len() + 2) as u16).to_be_bytes());
    mpo.extend_from_slice(&mpf);
    mpo.extend_from_slice(&first[2..]);
    assert_eq!(mpo.len(), first_len);
    mpo.extend_from_slice(&second);
    std::fs::write(dir.path().join("x.mpo"), &mpo).unwrap();
    decode::STEREO.store(2, Ordering::Relaxed);
    let m = decode::full(&dir.path().join("x.mpo")).unwrap();
    assert_eq!(m.size, [128, 48], "side by side");
    assert!(m.screen.pixels[100].b() > 150, "right half is the second picture");
    decode::STEREO.store(0, Ordering::Relaxed);
    // ZIP archive
    let zpath = dir.path().join("pack.cbz");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zpath).unwrap());
        let o: zip::write::SimpleFileOptions = Default::default();
        z.start_file("cap1/p01.jpg", o).unwrap();
        std::io::Write::write_all(&mut z, &jpeg_bytes(30, 30, [9, 9, 9])).unwrap();
        z.start_file("../evil.jpg", o).unwrap();
        std::io::Write::write_all(&mut z, &jpeg_bytes(30, 30, [9, 9, 9])).unwrap();
        z.start_file("readme.txt", o).unwrap();
        z.finish().unwrap();
    }
    let (out, n) = crate::app::extract_archive_for_tests(&zpath).unwrap();
    assert_eq!(n, 1, "only safe image entries");
    assert_eq!(catalog::scan(&out).unwrap().items.len(), 1);
}

#[test]
#[cfg(target_os = "macos")]
fn avif_and_jpeg2000_through_imageio() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("src.png");
    image::RgbImage::from_pixel(80, 60, image::Rgb([30, 160, 90])).save(&png).unwrap();
    for (fmt, ext) in [("jp2", "jp2"), ("avif", "avif")] {
        let out = dir.path().join(format!("x.{ext}"));
        let ok = std::process::Command::new("sips").args(["-s", "format", fmt]).arg(&png).arg("--out").arg(&out).output().map(|o| o.status.success()).unwrap_or(false);
        if !ok || !out.exists() {
            println!("sips cannot write {fmt} here; skipped");
            continue;
        }
        let f = decode::full(&out).unwrap();
        assert_eq!(f.size, [80, 60], "{fmt}");
    }
}

/// Demo folder for README screenshots from the CC0 corpus (`$LUCIDA_DEMO`).
#[test]
fn make_demo_folder() {
    let Ok(out) = std::env::var("LUCIDA_DEMO") else { return };
    use crate::iptc::{Edit, Mode};
    use crate::writer::{Change, Job, Outcome, Writer};
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/corpus");
    let out = Path::new(&out);
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out).unwrap();
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        let p = e.path();
        if catalog::is_raw(&p) {
            std::fs::copy(&p, out.join(p.file_name().unwrap())).unwrap();
        }
    }
    let w = Writer::new(egui::Context::default());
    let places = [(41.8902, 12.4922, "Roma"), (43.7731, 11.2560, "Firenze"), (45.4340, 12.3388, "Venezia"), (40.8518, 14.2681, "Napoli"), (44.4949, 11.3426, "Bologna"), (43.1107, 12.3908, "Perugia")];
    let labels = [Some(meta::Label::Green), None, Some(meta::Label::Red), Some(meta::Label::Blue), None, Some(meta::Label::Yellow)];
    for (n, it) in catalog::scan(out).unwrap().items.into_iter().enumerate() {
        let (lat, lon, city) = places[n % places.len()];
        w.send(Job {
            epoch: 1,
            targets: it.write_targets(),
            change: Change { rating: Some([5, 3, 4, 2, 5, 1][n % 6]), label: Some(labels[n % 6]), tagged: Some(n % 2 == 0), orientation: None },
            iptc: vec![
                Edit { field: "title".into(), mode: Mode::Replace, text: city.to_string() },
                Edit { field: "description".into(), mode: Mode::Replace, text: format!("Sample photo (raw.pixls.us, CC0) placed in {city}.") },
                Edit { field: "keywords".into(), mode: Mode::Replace, text: format!("sample, Places|Italy|{city}") },
                Edit { field: "creator".into(), mode: Mode::Replace, text: "raw.pixls.us contributors".into() },
                Edit { field: "city".into(), mode: Mode::Replace, text: city.into() },
                Edit { field: "country".into(), mode: Mode::Replace, text: "Italy".into() },
            ],
            item: None,
            seq: 0,
            date: None,
            gps: Some(Some(crate::geo::Gps { lat, lon, dir: Some(90.0) })),
        });
        assert!(matches!(w.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), Outcome::Saved));
    }
}

/// README screenshots rendered headless with egui_kittest + wgpu ($LUCIDA_SHOTS = output folder).
#[test]
fn readme_screenshots() {
    let Ok(out) = std::env::var("LUCIDA_SHOTS") else { return };
    let demo = std::env::var("LUCIDA_DEMO").map(std::path::PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/demo"));
    assert!(demo.is_dir(), "run make_demo_folder first");
    // The environment is only touched when this test is run on its own.
    unsafe {
        std::env::set_var("LUCIDA_NO_REMOTE", "1");
        std::env::set_var("LUCIDA_NO_KEYRING", "1");
    }
    // A sample XMP template (as Photo Mechanic or Lightroom would save it) and a send log.
    let scratch = tempfile::tempdir().unwrap();
    let xmp = scratch.path().join("agency.xmp");
    {
        use crate::iptc::{Edit, Mode, Template};
        let e = |f: &str, t: &str| Edit { field: f.into(), mode: Mode::Replace, text: t.into() };
        let t = Template {
            name: "Agency".into(),
            edits: vec![
                e("headline", "Italian landscapes"),
                e("description", "Sample photo, Italy\n(Photo Anna Rossi/Studio Lucida)"),
                e("creator", "Anna Rossi"),
                e("credit", "Studio Lucida"),
                e("source", "Studio Lucida"),
                e("copyright", "© Studio Lucida"),
                e("city", "Bologna"),
                e("country", "Italia"),
                e("keywords", "landscape, travel, Places|Italy"),
                e("date_created", "2026-11-09"),
            ],
        };
        std::fs::write(&xmp, crate::iptc::template_to_xmp(&t).unwrap().0).unwrap();
    }
    let log = std::sync::Arc::new(crate::upload::SentLog::open(&scratch.path().join("sent.redb")).unwrap());
    for lang in ["it", "en"] {
        unsafe {
            std::env::set_var("LUCIDA_LANG", lang);
        }
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1500.0, 940.0))
            .with_pixels_per_point(1.5)
            .wgpu()
            .build_eframe(|cc| crate::app::App::new(cc, Some(demo.clone())));
        fn settle(h: &mut egui_kittest::Harness<'_, crate::app::App>, secs: f32) {
            let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(secs);
            while std::time::Instant::now() < end {
                h.step();
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
        let shot = |h: &mut egui_kittest::Harness<'_, crate::app::App>, name: &str, secs: f32| {
            settle(h, secs);
            let img = h.render().expect("render");
            img.save(Path::new(&out).join(format!("{lang}-{name}.png"))).unwrap();
        };
        // Favourites rather than the folder tree: the tree would list whatever else is in /tmp.
        for a in ["view.grid", "tab.favorites", "tab.info", "first"] {
            h.state_mut().act(a);
        }
        shot(&mut h, "grid", 5.0);
        h.state_mut().act("next");
        h.state_mut().act("view.viewer");
        shot(&mut h, "viewer", 3.0);
        for a in ["select.all", "view.compare", "peaking"] {
            h.state_mut().act(a);
        }
        shot(&mut h, "compare", 4.0);
        for a in ["peaking", "select.none", "view.viewer", "tab.metadata"] {
            h.state_mut().act(a);
        }
        shot(&mut h, "metadata", 2.0);
        h.state_mut().act("view.grid");
        h.state_mut().act("tab.map");
        shot(&mut h, "map", 8.0);
        for a in ["tab.info", "select.all", "rename"] {
            h.state_mut().act(a);
        }
        shot(&mut h, "rename", 2.0);
        for a in ["dialogs.close", "export.preset 0"] {
            h.state_mut().act(a);
        }
        shot(&mut h, "export", 2.0);
        h.state_mut().act("dialogs.close");
        // XMP template applied to all the selected photos: the preview.
        h.state_mut().act(&format!("meta.import_xmp.file {}", xmp.display()));
        shot(&mut h, "xmp", 2.0);
        h.state_mut().act("dialogs.close");
        // Upload servers: an SFTP profile that sends JPEG copies made with an export preset.
        let p = crate::upload::Profile {
            name: "Agenzia / Agency".into(),
            protocol: crate::upload::Protocol::Sftp,
            host: "photos.example.com".into(),
            port: 22,
            user: "anna".into(),
            auth: crate::upload::Auth::Key("~/.ssh/id_ed25519".into()),
            remote_dir: "/incoming/{date:%Y-%m-%d}".into(),
            payload: crate::upload::Payload::Export("HEIC → JPEG".into()),
            rename: "{date:%Y%m%d}_{city}_{seq:3}".into(),
            ..Default::default()
        };
        h.state_mut().upload_test_setup(p, log.clone());
        h.state_mut().act("upload.servers");
        shot(&mut h, "upload", 2.0);
        h.state_mut().act("dialogs.close");
    }
}

/// Real HEIC from $LUCIDA_HEIC (e.g. made by macOS sips or an iPhone): decode, orientation, EXIF.
#[test]
fn heic_probe() {
    let Ok(p) = std::env::var("LUCIDA_HEIC") else { return };
    let p = Path::new(&p);
    let t = std::time::Instant::now();
    let th = decode::thumb(p);
    let t_thumb = t.elapsed();
    let t = std::time::Instant::now();
    let f = decode::full(p);
    println!("thumb: {:?} in {t_thumb:?}", th.as_ref().map(|t| (t.image.size, t.orientation)));
    match f {
        Ok(f) => println!("full: {:?} orient {} in {:?} source {} exif {:?}", f.size, f.orientation, t.elapsed(), f.source, f.exif),
        Err(e) => println!("full error: {e}"),
    }
    let item = catalog::group([p.to_path_buf()]).remove(0);
    println!("scan: {:?}", meta::read_scan(&item));
}

/// Every HEIC in rawwe/: decode result, size against the HEIF-oriented size, timing.
#[test]
fn heic_user_survey() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| catalog::ext_of(p) == "heic").collect();
    files.sort();
    let (mut ok, mut bad) = (0, 0);
    for p in &files {
        let t = std::time::Instant::now();
        match decode::full(p) {
            Ok(f) => {
                ok += 1;
                println!("{:<22} {:?} orient {} {:>4} ms", p.file_name().unwrap().to_string_lossy(), f.size, f.orientation, t.elapsed().as_millis());
            }
            Err(e) => {
                bad += 1;
                println!("{:<22} ERROR {e}", p.file_name().unwrap().to_string_lossy());
            }
        }
    }
    println!("HEIC: {ok} ok, {bad} errors");
}

/// HEIC from the user's iPhone: orientation, embedded thumbnail, colours vs macOS, export to JPEG.
#[test]
fn heic_user_end_to_end() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
    let rotated = src.join("IMG_9716.heic"); // portrait (EXIF says Rotate 90 CW, HEIF irot does it)
    if !rotated.exists() {
        return;
    }
    // 1. Orientation: shown as portrait exactly once.
    let f = decode::full(&rotated).unwrap();
    assert_eq!((f.size, f.orientation), ([3024, 4032], 1), "portrait, not rotated twice");
    let upside = decode::full(&src.join("IMG_9746.heic")).unwrap();
    assert_eq!(upside.orientation, 1);
    // 2. Embedded thumbnail: fast.
    let t = std::time::Instant::now();
    let q = decode::quick_thumb(&rotated).expect("HEIC thumbnail");
    let qt = t.elapsed();
    println!("HEIC thumbnail {:?} in {qt:?}", q.image.size);
    assert!(q.image.size[1] > q.image.size[0], "thumbnail is portrait too");
    if !cfg!(debug_assertions) {
        assert!(qt.as_millis() < 60);
    }
    // 3. Colours against macOS's own conversion (ImageIO via sips, Display P3 → sRGB JPEG).
    if cfg!(target_os = "macos") {
        let tmp = tempfile::tempdir().unwrap();
        let mac = tmp.path().join("mac.png");
        let ok = std::process::Command::new("sips").args(["-s", "format", "png", "-m", "/System/Library/ColorSync/Profiles/sRGB Profile.icc"]).arg(&rotated).arg("--out").arg(&mac).output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            let mut m = image::open(&mac).unwrap().to_rgb8();
            let (ours, _) = decode::source_rgb(&rotated).unwrap();
            // sips keeps the stored pixels and only tags the orientation: turn them like a viewer.
            if (m.width() as usize, m.height() as usize) == (ours.h, ours.w) {
                m = image::imageops::rotate90(&m);
            }
            assert_eq!((m.width() as usize, m.height() as usize), (ours.w, ours.h), "same orientation as macOS");
            let mut diff = 0f64;
            let mut n = 0f64;
            for y in (0..ours.h).step_by(17) {
                for x in (0..ours.w).step_by(17) {
                    let a = &ours.px[(y * ours.w + x) * 3..][..3];
                    let b = m.get_pixel(x as u32, y as u32).0;
                    diff += (0..3).map(|c| (f64::from(a[c]) - f64::from(b[c])).abs()).sum::<f64>() / 3.0;
                    n += 1.0;
                }
            }
            println!("mean difference vs macOS: {:.2} levels", diff / n);
            assert!(diff / n < 3.0, "colours match macOS within 3 levels on average");
        }
    }
    // 4. Export to JPEG: upright pixels, EXIF orientation 1, camera EXIF and GPS kept.
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(&rotated, dir.path().join("IMG_9716.heic")).unwrap();
    let item = catalog::scan(dir.path()).unwrap().items.remove(0);
    let o = crate::output::ExportOptions { long_side: 0, meta: crate::output::MetaMode::All, ..Default::default() };
    let out = crate::output::export_item(&item, 1, dir.path(), &o).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let e = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)), Some(1));
    assert!(e.get_field(exif::Tag::Model, exif::In::PRIMARY).is_some(), "camera EXIF kept");
    assert!(e.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY).is_some(), "GPS kept");
    assert_eq!(decode::full(&out).unwrap().size, [3024, 4032]);
}

/// The menu model: unique ids, every id known to run_action, keys that parse (egui and AppKit).
#[test]
fn menu_model_is_consistent() {
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(|cc| crate::app::App::new(cc, None));
    h.run();
    let app = h.state_mut();
    let mut all = Vec::new();
    for m in app.menu_model() {
        crate::app::menu::entries(&m.nodes, &mut all);
    }
    assert!(all.len() > 80, "{} entries", all.len());
    let mut seen = std::collections::HashSet::new();
    let mut keys = std::collections::HashSet::new();
    for e in &all {
        assert!(seen.insert(e.id.clone()) || e.id == "shortcuts", "duplicate id {}", e.id);
        if let Some(k) = e.key {
            assert!(crate::app::menu::shortcut(k).is_some(), "key {k} of {}", e.id);
            #[cfg(target_os = "macos")]
            assert!(crate::app::native_menu::native_key_ok(k), "AppKit key {k} of {}", e.id);
            assert!(keys.insert(k) || e.id == "shortcuts", "key {k} used twice ({})", e.id);
        }
    }
    // The right-click menus use the same actions.
    let mut ctx_entries = Vec::new();
    crate::app::menu::entries(&app.photo_menu(), &mut ctx_entries);
    crate::app::menu::entries(&app.grid_menu(), &mut ctx_entries);
    crate::app::menu::entries(&app.folder_menu(std::path::Path::new("/tmp")), &mut ctx_entries);
    assert!(ctx_entries.len() > 30);
    let all: Vec<_> = all.into_iter().chain(ctx_entries).collect();
    // Every id must be an action: run the harmless ones, check the others are recognised.
    let ctx = egui::Context::default();
    for e in &all {
        let probe = matches!(e.id.split(' ').next().unwrap(), "quit" | "window.new" | "window.open" | "reveal.path" | "reveal.folder" | "transfer" | "fav.add" | "sortdest.add" | "library.add" | "open" | "copy.to" | "move.to" | "archive.open" | "collection.open" | "collection.save" | "meta.import_xmp" | "upload.send" | "upload.last" | "open.with" | "editor" | "print" | "cache.clear" | "trash" | "report" | "help");
        if probe {
            continue;
        }
        if let Err(err) = app.run_action(&e.id, &ctx) {
            assert!(!err.contains("sconosciuta") && !err.contains("unknown"), "{}: {err}", e.id);
        }
    }
}

/// Off-screen shots of the layout styles (set LUCIDA_LAYOUT_SHOTS=<dir>, LUCIDA_DEMO=<folder>).
#[test]
fn layout_screenshots() {
    let Ok(out) = std::env::var("LUCIDA_LAYOUT_SHOTS") else { return };
    let demo = std::path::PathBuf::from(std::env::var("LUCIDA_DEMO").expect("LUCIDA_DEMO"));
    unsafe {
        std::env::set_var("LUCIDA_NO_REMOTE", "1");
    }
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1500.0, 940.0)).with_pixels_per_point(1.0).wgpu().build_eframe(|cc| crate::app::App::new(cc, Some(demo.clone())));
    let shots: &[(&str, &[&str])] = &[("thumbs", &["view.grid", "first"]), ("details", &["style details"]), ("list", &["style list"]), ("filmstrip", &["workspace 1"]), ("metadata-ws", &["workspace 2"]), ("rename", &["workspace 0", "select.all", "rename"]), ("export", &["workspace 0", "select.all", "export.preset 0"]), ("about", &["dialogs.close", "about"])];
    for (name, acts) in shots {
        for a in *acts {
            h.state_mut().act(a);
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < end {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        h.render().expect("render").save(Path::new(&out).join(format!("{name}.png"))).unwrap();
    }
}

/// Filter panel facets on the demo folder: values come from the index, choices narrow the view.
#[test]
fn facets_narrow_the_view() {
    let Ok(demo) = std::env::var("LUCIDA_DEMO") else { return };
    unsafe {
        std::env::set_var("LUCIDA_NO_REMOTE", "1");
    }
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 800.0)).wgpu().build_eframe(|cc| crate::app::App::new(cc, Some(std::path::PathBuf::from(&demo))));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < end && h.state_mut().run_action("list", &egui::Context::default()).map(|l| l.lines().count()).unwrap_or(0) < 6 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let ctx = egui::Context::default();
    // Let the background indexing deliver the entries.
    for _ in 0..200 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let all = h.state_mut().run_action("list", &ctx).unwrap().lines().count();
    h.state_mut().run_action("facet kind ARW", &ctx).unwrap();
    let arw = h.state_mut().run_action("list", &ctx).unwrap();
    assert!(arw.lines().count() < all && arw.lines().all(|l| l.ends_with(".ARW")), "{arw}");
    h.state_mut().run_action("facet kind RAF", &ctx).unwrap();
    assert_eq!(h.state_mut().run_action("list", &ctx).unwrap().lines().count(), all, "ARW or RAF = everything");
    h.state_mut().run_action("facet rating ★★★★★", &ctx).unwrap();
    let five = h.state_mut().run_action("list", &ctx).unwrap().lines().count();
    assert!(five >= 1 && five < all);
    h.state_mut().run_action("facet.clear", &ctx).unwrap();
    assert_eq!(h.state_mut().run_action("list", &ctx).unwrap().lines().count(), all);
}

/// Batch rename end to end on fresh files: name parts, RAW+XMP pairs kept together,
/// original name preserved in XMP, extension case, copy mode, undo.
#[test]
fn batch_rename_end_to_end() {
    use crate::rename::{Case, DateSource, DestMode, Facts, Spec, Token};
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for n in 1..=3 {
        image::RgbImage::from_pixel(32, 24, image::Rgb([n * 40, 90, 160])).save(d.join(format!("IMG_{n:04}.JPG"))).unwrap();
    }
    let items = catalog::scan(d).unwrap().items;
    assert_eq!(items.len(), 3);
    let spec = Spec {
        tokens: vec![Token::Text("Roma_".into()), Token::Date { source: DateSource::Today, format: "%Y".into() }, Token::Text("_".into()), Token::Seq { start: 7, digits: 3 }],
        preserve: true,
        ext_case: Case::Lower,
        ..Spec::default()
    };
    let facts: Vec<Facts> = items.iter().map(Facts::read).collect();
    let plan = crate::rename::plan(&spec, &items, &facts);
    assert!(plan[0].to.starts_with("Roma_") && plan[0].to.ends_with("_007.jpg"), "{}", plan[0].to);
    assert!(plan.iter().all(|p| !p.conflict));
    let mut all = crate::fileops::Done::default();
    for (n, (it, f)) in items.iter().zip(&facts).enumerate() {
        let done = crate::fileops::transfer_cased(it, &spec.dest_dir(it), false, Some(&spec.stem(it, n, f)), spec.ext_case).unwrap();
        crate::rename::write_preserved(&done, &it.name);
        all.extend(done);
    }
    let after = catalog::scan(d).unwrap().items;
    let names: Vec<&str> = after.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names.len(), 3);
    assert!(names.iter().all(|n| n.starts_with("Roma_") && n.ends_with(".jpg")), "{names:?}");
    // The original name sits in the renamed JPEG's XMP.
    let first = after.iter().find(|i| i.name.ends_with("_007.jpg")).unwrap();
    assert_eq!(crate::iptc::read_prop(first, crate::rename::PRESERVED).as_deref(), Some("IMG_0001.JPG"));
    // The "preserved filename" part brings it back.
    let back = Spec { tokens: vec![Token::PreservedName], ..Spec::default() };
    assert_eq!(back.stem(first, 0, &Facts::read(first)), "IMG_0001");
    // Copy mode leaves the originals.
    let out = tempfile::tempdir().unwrap();
    let copy = Spec { dest: DestMode::Copy, folder: Some(out.path().to_path_buf()), tokens: vec![Token::CurrentName(Case::Upper)], ..Spec::default() };
    let f = Facts::read(first);
    crate::fileops::transfer_cased(first, &copy.dest_dir(first), true, Some(&copy.stem(first, 0, &f)), copy.ext_case).unwrap();
    assert_eq!(catalog::scan(out.path()).unwrap().items.len(), 1);
    assert_eq!(catalog::scan(d).unwrap().items.len(), 3);
    // Undo restores the original names.
    assert!(crate::fileops::undo(&all).is_empty());
    let restored: Vec<String> = catalog::scan(d).unwrap().items.into_iter().map(|i| i.name).collect();
    assert_eq!(restored, ["IMG_0001.JPG", "IMG_0002.JPG", "IMG_0003.JPG"]);
}

/// Export on a copy of a real iPhone HEIC: HEIC → JPEG preset, subfolder, conflict
/// handling, size in cm at a given PPI, location removed, template + extra keywords.
#[test]
fn export_bridge_options() {
    use crate::output::{self, Conflict, ExportOptions, Location, Resize, ResizeMode, Unit};
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe/IMG_9716.heic");
    if !src.exists() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(&src, dir.path().join("IMG_9716.heic")).unwrap();
    let item = catalog::scan(dir.path()).unwrap().items.remove(0);
    let gps = |p: &Path| exif::Reader::new().read_from_container(&mut std::io::Cursor::new(std::fs::read(p).unwrap())).ok().and_then(|e| e.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY).map(|_| ()));
    // 1. The built-in HEIC → JPEG preset: full size, next to the original, GPS kept.
    let heic = output::builtin_presets().remove(0).opts;
    assert_eq!(heic.location, Location::Original);
    let a = output::export_one(&item, 1, &heic.dest_for(&item, None).unwrap(), &heic).unwrap().unwrap();
    assert_eq!(a, dir.path().join("IMG_9716.jpg"));
    assert_eq!(image::image_dimensions(&a).unwrap(), (3024, 4032));
    assert!(gps(&a).is_some(), "GPS kept by default");
    // 2. Same again: unique name, or skipped.
    let b = output::export_one(&item, 1, dir.path(), &heic).unwrap().unwrap();
    assert_eq!(b.file_name().unwrap(), "IMG_9716_1.jpg");
    let skip = ExportOptions { conflict: Conflict::Skip, ..heic.clone() };
    assert!(output::export_one(&item, 1, dir.path(), &skip).unwrap().is_none());
    // 3. Long side 10 cm at 254 ppi = 1000 px, subfolder, no location, template + keywords.
    let o = ExportOptions {
        location: Location::Folder(dir.path().join("out")),
        subfolder: "Web".into(),
        resize: Some(Resize { mode: ResizeMode::LongSide, w: 10.0, unit: Unit::Cm, ppi: 254, ..Resize::default() }),
        remove_location: true,
        template: "x".into(),
        template_edits: vec![crate::iptc::Edit { field: "creator".into(), mode: crate::iptc::Mode::Replace, text: "Studio Test".into() }],
        keywords: "vacanze; mare ;".into(),
        ..heic
    };
    let dest = o.dest_for(&item, None).unwrap();
    assert_eq!(dest, dir.path().join("out/Web"));
    let c = output::export_one(&item, 1, &dest, &o).unwrap().unwrap();
    assert_eq!(image::image_dimensions(&c).unwrap(), (750, 1000));
    assert!(gps(&c).is_none(), "location removed");
    let bytes = std::fs::read(&c).unwrap();
    let e = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&bytes)).unwrap();
    assert!(e.get_field(exif::Tag::Model, exif::In::PRIMARY).is_some(), "other EXIF kept");
    assert_eq!(e.get_field(exif::Tag::XResolution, exif::In::PRIMARY).unwrap().display_value().to_string(), "254");
    let x = crate::jpegmeta::read_xmp(&bytes).unwrap();
    assert!(x.contains("Studio Test") && x.contains("vacanze") && x.contains("mare"), "{x}");
    // 4. Never overwrite the source.
    let same = ExportOptions { conflict: Conflict::Overwrite, location: Location::Original, ..ExportOptions::default() };
    let jpg_dir = tempfile::tempdir().unwrap();
    image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])).save(jpg_dir.path().join("a.jpg")).unwrap();
    let j = catalog::scan(jpg_dir.path()).unwrap().items.remove(0);
    assert!(output::export_one(&j, 1, jpg_dir.path(), &same).is_err());
}

// ----- Light fuzzing ---------------------------------------------------------------------------

/// xorshift64*: deterministic, so a failing case can be replayed from its seed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// One random corruption: flipped bytes, a truncation, an extreme 32-bit value (sizes, offsets,
/// counts), a duplicated or deleted run of bytes.
fn mutate(src: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut b = src.to_vec();
    if b.is_empty() {
        return b;
    }
    for _ in 0..1 + rng.below(4) {
        let at = rng.below(b.len());
        match rng.below(6) {
            0 => {
                for _ in 0..1 + rng.below(16) {
                    let i = rng.below(b.len());
                    b[i] = rng.next() as u8;
                }
            }
            1 => b.truncate(at.max(1)),
            2 => {
                let v: [u8; 4] = [[0xFF; 4], [0; 4], [0x7F, 0xFF, 0xFF, 0xFF], [0xFF, 0xFF, 0xFF, 0x7F], [0x80, 0, 0, 0]][rng.below(5)];
                let end = (at + 4).min(b.len());
                b[at..end].copy_from_slice(&v[..end - at]);
            }
            3 => {
                let len = rng.below(64.min(b.len() - at)) + 1;
                let run = b[at..(at + len).min(b.len())].to_vec();
                let to = rng.below(b.len());
                b.splice(to..to, run);
            }
            4 => {
                let len = rng.below(64.min(b.len() - at)) + 1;
                b.drain(at..(at + len).min(b.len()));
                if b.is_empty() {
                    b.push(0);
                }
            }
            _ => {
                // Bit flip in the first kilobyte, where headers live.
                let i = rng.below(b.len().min(1024));
                b[i] ^= 1 << rng.below(8);
            }
        }
    }
    b
}

/// Every parser that reads file content, on one (possibly broken) file.
fn parse_everything(path: &Path, bytes: &[u8]) {
    let _ = decode::full(path);
    let _ = decode::thumb(path);
    let _ = decode::quick_thumb(path);
    let _ = decode::exif_summary(bytes, path);
    let _ = crate::jpegmeta::segments(bytes);
    let _ = crate::jpegmeta::read_xmp(bytes);
    let _ = crate::jpegmeta::patch_exif_orientation(bytes, 1);
    let _ = crate::jpegmeta::patch_exif_resolution(bytes, 300);
    let _ = crate::jpegmeta::strip_exif_gps(bytes);
    let _ = crate::jpegmeta::replace_xmp(bytes, &crate::xmp::wrap_packet(&crate::xmp::empty_xmpmeta(), 0));
    let _ = crate::iim::read_jpeg(bytes).map(|b| crate::iim::fields(&b));
    let _ = crate::iim::read_irb(bytes);
    let _ = lucida_raw::embedded_previews(bytes);
    let _ = lucida_raw::orientation(bytes);
    if decode::is_heif(path) {
        let _ = decode::heif_thumbnail(bytes);
        let _ = decode::heif_exif(bytes);
        let _ = decode::heif_xmp(bytes);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let _ = crate::meta::parse_xmp(text);
        let _ = crate::geo::from_xmp(text);
        let _ = crate::geo::parse_gpx(text);
        let _ = crate::xmp::get(text, crate::xmp::RATING);
        let _ = crate::iptc::apply_edits(text.to_string(), &[crate::iptc::Edit { field: "title".into(), mode: crate::iptc::Mode::Replace, text: "x".into() }]);
    }
}

/// Seeds made by the test itself (always available, also in CI).
fn fuzz_seeds(dir: &Path) -> Vec<std::path::PathBuf> {
    let img = image::RgbImage::from_fn(48, 32, |x, y| image::Rgb([(x * 5) as u8, (y * 7) as u8, 90]));
    let mut seeds = Vec::new();
    for ext in ["png", "tif", "gif", "bmp", "webp"] {
        let p = dir.join(format!("seed.{ext}"));
        img.save(&p).unwrap();
        seeds.push(p);
    }
    // A JPEG written by Lucida's own exporter: EXIF-less but with XMP and IPTC-IIM segments.
    let jpg = dir.join("seed.jpg");
    img.save(&jpg).unwrap();
    let item = catalog::scan(dir).unwrap().items.into_iter().find(|i| i.name == "seed.jpg").unwrap();
    crate::writer::write_with(&jpg, &|x| crate::iptc::apply_edits(x, &[crate::iptc::Edit { field: "title".into(), mode: crate::iptc::Mode::Replace, text: "Fuzz".into() }])).unwrap();
    drop(item);
    seeds.push(jpg);
    let xmp = dir.join("seed.xmp");
    std::fs::write(&xmp, crate::xmp::wrap_packet(&crate::iptc::apply_edits(crate::xmp::empty_xmpmeta(), &[crate::iptc::Edit { field: "keywords".into(), mode: crate::iptc::Mode::Replace, text: "a, Luoghi|Italia|Roma".into() }]).unwrap(), 0)).unwrap();
    seeds.push(xmp);
    let gpx = dir.join("seed.gpx");
    std::fs::write(&gpx, r#"<?xml version="1.0"?><gpx><trk><trkseg><trkpt lat="43.7" lon="11.2"><time>2026-10-10T10:00:00Z</time></trkpt><trkpt lat="43.8" lon="11.3"><time>2026-10-10T10:05:00Z</time></trkpt></trkseg></trk></gpx>"#).unwrap();
    seeds.push(gpx);
    seeds
}

/// Light fuzzing: random corruptions of sample files through every parser. A case fails if it
/// panics or takes longer than the time limit (hang); failing inputs are saved for replay.
/// `LUCIDA_FUZZ=<cases per seed>` runs longer and adds the demo RAWs ($LUCIDA_DEMO) and the local
/// HEIC files (copies only; nothing is written next to the originals).
#[test]
fn fuzz_smoke() {
    let deep: Option<usize> = std::env::var("LUCIDA_FUZZ").ok().and_then(|v| v.parse().ok());
    let per_seed = deep.unwrap_or(150);
    let dir = tempfile::tempdir().unwrap();
    let mut seeds = fuzz_seeds(dir.path());
    if deep.is_some() {
        let mut extra: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(demo) = std::env::var("LUCIDA_DEMO") {
            extra.extend(std::fs::read_dir(demo).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| catalog::is_raw(p)).take(3));
        }
        let heic = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rawwe");
        extra.extend(std::fs::read_dir(heic).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| decode::is_heif(p)).take(2));
        for p in extra {
            let to = dir.path().join(format!("real-{}", p.file_name().unwrap().to_string_lossy()));
            std::fs::copy(&p, &to).unwrap();
            seeds.push(to);
        }
    }
    let limit = std::time::Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 20 });
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/fuzz-failures");
    let mut failures = Vec::new();
    let mut cases = 0;
    let started = std::time::Instant::now();
    for (s, seed) in seeds.iter().enumerate() {
        let src = std::fs::read(seed).unwrap();
        let ext = catalog::ext_of(seed);
        // The intact seed must really decode, or the corrupted copies would test nothing.
        if !matches!(ext.as_str(), "xmp" | "gpx") {
            let f = decode::full(seed).unwrap_or_else(|e| panic!("seed {}: {e}", seed.display()));
            assert!(f.size[0] > 0, "seed {}", seed.display());
        }
        // Clean seed first: must parse without trouble.
        for k in 0..=per_seed {
            let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ ((s as u64) << 32) ^ k as u64);
            let bytes = if k == 0 { src.clone() } else { mutate(&src, &mut rng) };
            let path = dir.path().join(format!("case-{s}-{k}.{ext}"));
            std::fs::write(&path, &bytes).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let (p2, b2) = (path.clone(), bytes.clone());
            std::thread::spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse_everything(&p2, &b2)));
                let _ = tx.send(r.err().map(|e| e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()));
            });
            let problem = match rx.recv_timeout(limit) {
                Ok(None) => None,
                Ok(Some(msg)) => Some(format!("panic: {msg}")),
                Err(_) => Some(format!("no answer after {} s (hang)", limit.as_secs())),
            };
            cases += 1;
            if let Some(p) = problem {
                std::fs::create_dir_all(&out).unwrap();
                let keep = out.join(format!("case-{s}-{k}.{ext}"));
                std::fs::write(&keep, &bytes).unwrap();
                failures.push(format!("{} ← {}: {p}", keep.display(), seed.file_name().unwrap().to_string_lossy()));
            }
            let _ = std::fs::remove_file(&path);
        }
    }
    println!("fuzz: {cases} cases on {} seeds in {:.1} s", seeds.len(), started.elapsed().as_secs_f32());
    assert!(failures.is_empty(), "{} failing inputs:\n{}", failures.len(), failures.join("\n"));
}

/// A tiny JPEG whose header claims 40000×40000 (1.6 gigapixels) is refused from the header, at
/// once and without allocating the pixels; normal sizes still pass.
#[test]
fn oversized_images_are_refused() {
    assert!(decode::check_size(20_000, 20_000).is_ok());
    assert!(decode::check_size(40_000, 40_000).is_err());
    assert!(decode::check_size(u64::MAX, 2).is_err());
    assert!(decode::check_size(0, 10).is_err());
    let mut buf = Vec::new();
    jpeg_encoder::Encoder::new(&mut buf, 80).encode(&[128u8; 8 * 8 * 3], 8, 8, jpeg_encoder::ColorType::Rgb).unwrap();
    // SOF0: FF C0, length (2), precision (1), height (2), width (2).
    let sof = buf.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    buf[sof + 5..sof + 7].copy_from_slice(&40_000u16.to_be_bytes());
    buf[sof + 7..sof + 9].copy_from_slice(&40_000u16.to_be_bytes());
    let t = std::time::Instant::now();
    let Err(err) = decode::decode_jpeg(&buf) else { panic!("1.6 GP JPEG accepted") };
    assert!(err.contains("40000"), "{err}");
    assert!(t.elapsed().as_millis() < 500, "refused from the header, not after decoding");
}

// ---------------------------------------------------------------- upload (real servers)
//
// These run against servers given in the environment, and are skipped otherwise:
//   LUCIDA_TEST_FTP=host:port:user:password:local folder the server serves
//   LUCIDA_TEST_FTPS=host:port:user:password   (a server whose certificate the system does NOT trust)
//   LUCIDA_TEST_SFTP=host:port:user:key file:passphrase key file:absolute remote folder:host key fingerprint

mod upload_servers {
    use super::write_jpeg;
    use crate::upload::{self, transport, Auth, Conflict, Event, Payload, Profile, Protocol, SentLog, State, Worker};
    use std::path::{Path, PathBuf};

    fn env(name: &str) -> Option<Vec<String>> {
        unsafe {
            std::env::set_var("LUCIDA_NO_KEYRING", "1");
        }
        std::env::var(name).ok().map(|v| v.split(':').map(str::to_string).collect())
    }

    /// Two photos, the first a RAW+JPEG pair with a sidecar.
    fn photos(dir: &Path) -> Vec<crate::catalog::Item> {
        write_jpeg(&dir.join("DSC_0001.jpg"), 640, 480);
        std::fs::write(dir.join("DSC_0001.nef"), vec![7u8; 300_000]).unwrap();
        std::fs::write(dir.join("DSC_0001.xmp"), r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" photoshop:City="Roma"/></rdf:RDF></x:xmpmeta>"#).unwrap();
        write_jpeg(&dir.join("DSC_0002.jpg"), 3000, 2000);
        crate::catalog::scan(dir).unwrap().items
    }

    /// Runs tasks to the end; returns their final states in order.
    fn run(p: &Profile, items: &[crate::catalog::Item], export: Option<(crate::output::ExportOptions, Vec<crate::iptc::Edit>)>, log: Option<std::sync::Arc<SentLog>>) -> Vec<State> {
        let w = Worker::start(Vec::new(), None, vec![p.clone()], log, egui::Context::default());
        let tasks = upload::tasks_for(items, p, export);
        let ids: Vec<u64> = tasks.iter().map(|t| t.id).collect();
        w.tx.send(upload::Cmd::Add(tasks)).unwrap();
        let mut states: std::collections::HashMap<u64, State> = Default::default();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while std::time::Instant::now() < end {
            if let Ok(Event::Changed(t)) = w.rx.recv_timeout(std::time::Duration::from_millis(200)) {
                states.insert(t.id, t.state);
            }
            if ids.iter().all(|i| matches!(states.get(i), Some(State::Done | State::Skipped | State::Failed(_)))) {
                break;
            }
        }
        ids.iter().map(|i| states.get(i).cloned().unwrap_or(State::Waiting)).collect()
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn ftp_originals_export_conflicts_and_log() {
        let Some(v) = env("LUCIDA_TEST_FTP") else { return };
        let (host, port, user, pass, root) = (&v[0], v[1].parse().unwrap(), &v[2], &v[3], PathBuf::from(&v[4]));
        let tmp = tempfile::tempdir().unwrap();
        let items = photos(tmp.path());
        let folder = format!("lucida-{}", std::process::id());
        let mut p = Profile { name: "test".into(), protocol: Protocol::Ftp, host: host.clone(), port, user: user.clone(), remote_dir: format!("{folder}/{{name}}"), ..Default::default() };
        p.payload = Payload::Original { raw: true, sidecar: true };
        upload::set_secret(&p.id, pass).unwrap();
        assert!(transport::test(&p, pass).is_ok());
        let log = std::sync::Arc::new(SentLog::open(&tmp.path().join("sent.redb")).unwrap());
        assert_eq!(run(&p, &items, None, Some(log.clone())), vec![State::Done, State::Done]);
        // Folders made from variables, RAW and sidecar beside the JPEG, nothing half-written.
        assert_eq!(files_in(&root.join(&folder).join("DSC_0001")), vec!["DSC_0001.jpg", "DSC_0001.nef", "DSC_0001.xmp"]);
        assert_eq!(std::fs::metadata(root.join(&folder).join("DSC_0001/DSC_0001.nef")).unwrap().len(), 300_000);
        assert_eq!(files_in(&root.join(&folder).join("DSC_0002")), vec!["DSC_0002.jpg"]);
        let rec = log.of(items[0].display());
        assert_eq!(rec.len(), 1);
        assert_eq!(rec[0].remote.len(), 3);
        // Again: skip, then rename keeps RAW and sidecar on the JPEG's new name.
        p.conflict = Conflict::Skip;
        assert_eq!(run(&p, &items[..1], None, None), vec![State::Skipped]);
        p.conflict = Conflict::Rename;
        assert_eq!(run(&p, &items[..1], None, None), vec![State::Done]);
        assert_eq!(files_in(&root.join(&folder).join("DSC_0001")), vec!["DSC_0001.jpg", "DSC_0001.nef", "DSC_0001.xmp", "DSC_0001_1.jpg", "DSC_0001_1.nef", "DSC_0001_1.xmp"]);
        // Exported copies, renamed with variables.
        p.payload = Payload::Export("web".into());
        p.rename = "roma_{seq:3}".into();
        p.remote_dir = format!("{folder}/export");
        let o = crate::output::ExportOptions { long_side: 800, ..Default::default() };
        assert_eq!(run(&p, &items, Some((o, Vec::new())), None), vec![State::Done, State::Done]);
        assert_eq!(files_in(&root.join(&folder).join("export")), vec!["roma_001.jpg", "roma_002.jpg"]);
        let big = image::image_dimensions(root.join(&folder).join("export/roma_002.jpg")).unwrap();
        assert_eq!(big.0.max(big.1), 800);
        // Wrong password: refused, not retried.
        upload::set_secret(&p.id, "sbagliata").unwrap();
        assert!(matches!(run(&p, &items[..1], None, None)[0], State::Failed(_)));
        assert!(matches!(transport::test(&p, "sbagliata"), Err(transport::Error::Auth(_))));
        let _ = std::fs::remove_dir_all(root.join(&folder));
    }

    #[test]
    fn ftps_untrusted_certificate_is_refused() {
        let Some(v) = env("LUCIDA_TEST_FTPS") else { return };
        let p = Profile { protocol: Protocol::Ftps, host: v[0].clone(), port: v[1].parse().unwrap(), user: v[2].clone(), ..Default::default() };
        match transport::test(&p, &v[3]) {
            Err(transport::Error::Certificate(_)) => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sftp_host_key_keys_and_upload() {
        let Some(v) = env("LUCIDA_TEST_SFTP") else { return };
        let fp = &v[6..].join(":");
        let (host, port, user, key, key_pass, root) = (&v[0], v[1].parse().unwrap(), &v[2], &v[3], &v[4], PathBuf::from(&v[5]));
        let folder = root.join(format!("lucida-{}", std::process::id()));
        let mut p = Profile { protocol: Protocol::Sftp, host: host.clone(), port, user: user.clone(), auth: Auth::Key(key.into()), remote_dir: folder.to_string_lossy().into_owned(), ..Default::default() };
        // First contact: the server's key is shown, nothing is sent.
        match transport::test(&p, "") {
            Err(transport::Error::HostKeyUnknown(got)) => assert_eq!(&got, fp),
            other => panic!("{other:?}"),
        }
        p.host_key = Some("SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into());
        assert!(matches!(transport::test(&p, ""), Err(transport::Error::HostKeyChanged { .. })));
        p.host_key = Some(fp.clone());
        transport::test(&p, "").unwrap();
        // Key with a passphrase: wrong one refused, right one accepted.
        p.auth = Auth::Key(key_pass.into());
        assert!(matches!(transport::test(&p, "sbagliata"), Err(transport::Error::Auth(_))));
        transport::test(&p, "frase").unwrap();
        upload::set_secret(&p.id, "frase").unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let items = photos(tmp.path());
        p.payload = Payload::Original { raw: false, sidecar: true };
        assert_eq!(run(&p, &items, None, None), vec![State::Done, State::Done]);
        assert_eq!(files_in(&folder), vec!["DSC_0001.jpg", "DSC_0001.xmp", "DSC_0002.jpg"]);
        assert_eq!(std::fs::read(folder.join("DSC_0002.jpg")).unwrap(), std::fs::read(tmp.path().join("DSC_0002.jpg")).unwrap());
        // Overwrite replaces the file in place.
        assert_eq!(run(&p, &items[1..], None, None), vec![State::Done]);
        assert_eq!(files_in(&folder), vec!["DSC_0001.jpg", "DSC_0001.xmp", "DSC_0002.jpg"]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// Sending from the app: menu action, queue, sent marks, filter, "already sent" question.
#[test]
fn upload_from_the_app() {
    let Ok(v) = std::env::var("LUCIDA_TEST_FTP") else { return };
    let v: Vec<&str> = v.split(':').collect();
    unsafe {
        std::env::set_var("LUCIDA_NO_KEYRING", "1");
        std::env::set_var("LUCIDA_NO_REMOTE", "1");
    }
    let dir = tempfile::tempdir().unwrap();
    let photos = dir.path().join("foto");
    std::fs::create_dir(&photos).unwrap();
    for n in 1..=3 {
        write_jpeg(&photos.join(format!("IMG_{n}.jpg")), 400, 300);
    }
    let folder = format!("lucida-app-{}", std::process::id());
    let p = crate::upload::Profile { name: "Agenzia".into(), host: v[0].into(), port: v[1].parse().unwrap(), user: v[2].into(), remote_dir: folder.clone(), ..Default::default() };
    crate::upload::set_secret(&p.id, v[3]).unwrap();
    let log = std::sync::Arc::new(crate::upload::SentLog::open(&dir.path().join("sent.redb")).unwrap());
    let start = photos.clone();
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |cc| crate::app::App::new(cc, Some(start.clone())));
    let ctx = egui::Context::default();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < end && h.state_mut().run_action("list", &ctx).map(|l| l.lines().count()).unwrap_or(0) < 3 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    h.state_mut().upload_test_setup(p, log);
    let wait = |h: &mut egui_kittest::Harness<'_, crate::app::App>, n: usize| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < end {
            h.step();
            let (s, _, _) = h.state().upload_test_state();
            if s.len() >= n && s.iter().all(|s| matches!(s, crate::upload::State::Done | crate::upload::State::Skipped | crate::upload::State::Failed(_))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    // All three photos selected, sent.
    h.state_mut().run_action("first", &ctx).unwrap();
    h.state_mut().run_action("select.all", &ctx).unwrap();
    h.state_mut().run_action("upload.send 0", &ctx).unwrap();
    wait(&mut h, 3);
    let (states, sent, _) = h.state().upload_test_state();
    assert_eq!(states, vec![crate::upload::State::Done; 3]);
    assert_eq!(sent, 3);
    let root = std::path::PathBuf::from(v[4]).join(&folder);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
    // The Filter panel knows where they went.
    h.state_mut().run_action("facet sent Inviata a Agenzia", &ctx).ok();
    h.state_mut().run_action("facet sent Sent to Agenzia", &ctx).ok();
    assert_eq!(h.state_mut().run_action("list", &ctx).unwrap().lines().count(), 3);
    h.state_mut().run_action("facet.clear", &ctx).unwrap();
    // Again: the app asks first; "only the new ones" sends nothing more.
    h.state_mut().run_action("upload.clear", &ctx).unwrap();
    h.state_mut().run_action("upload.last", &ctx).unwrap();
    h.step();
    assert!(h.state().upload_test_state().2, "asks before sending again");
    h.state_mut().upload_test_confirm(false);
    for _ in 0..20 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(h.state().upload_test_state().0.is_empty(), "{:?}", h.state().upload_test_state().0);
    let _ = std::fs::remove_dir_all(root);
}

/// Real caption templates from Photo Mechanic (LUCIDA_TEST_PM_XMP=<folder of .XMP files>): each is
/// imported and applied to every selected photo, JPEG and RAW alike, then read back.
#[test]
fn photo_mechanic_templates() {
    let Ok(dir) = std::env::var("LUCIDA_TEST_PM_XMP") else { return };
    unsafe {
        std::env::set_var("LUCIDA_NO_REMOTE", "1");
    }
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xmp"))).collect();
    files.sort();
    assert!(!files.is_empty());
    for xmp in files {
        let text = std::fs::read_to_string(&xmp).unwrap();
        let r = crate::iptc::template_from_xmp(&text, "t").unwrap();
        println!("\n{}: {} fields, not handled: {:?}", xmp.display(), r.template.edits.len(), r.skipped);
        // Exported as .xmp and read again: the same fields and values.
        let (out, left_out) = crate::iptc::template_to_xmp(&r.template).unwrap();
        assert!(left_out.is_empty());
        if let Ok(o) = std::env::var("LUCIDA_TEST_PM_XMP_OUT") {
            std::fs::write(Path::new(&o).join(xmp.file_name().unwrap()), &out).unwrap();
        }
        let again = crate::iptc::template_from_xmp(&out, "t").unwrap();
        let sorted = |t: &crate::iptc::Template| {
            let mut v: Vec<(String, String)> = t.edits.iter().map(|e| (e.field.clone(), e.text.clone())).collect();
            v.sort();
            v
        };
        assert_eq!(sorted(&again.template), sorted(&r.template));
        for e in &r.template.edits {
            println!("  {:<16} {:?} {:?}", e.field, e.mode, e.text.chars().take(70).collect::<String>());
        }
        let tmp = tempfile::tempdir().unwrap();
        let photos = tmp.path().join("foto");
        std::fs::create_dir(&photos).unwrap();
        write_jpeg(&photos.join("A.jpg"), 400, 300);
        write_jpeg(&photos.join("B.jpg"), 400, 300);
        std::fs::write(photos.join("C.NEF"), b"raw").unwrap();
        let start = photos.clone();
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |cc| crate::app::App::new(cc, Some(start.clone())));
        let ctx = egui::Context::default();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < end && h.state_mut().run_action("list", &ctx).map(|l| l.lines().count()).unwrap_or(0) < 3 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        h.state_mut().run_action("first", &ctx).unwrap();
        h.state_mut().run_action("select.all", &ctx).unwrap();
        h.state_mut().run_action(&format!("meta.import_xmp.file {}", xmp.display()), &ctx).unwrap();
        h.step();
        h.state_mut().run_action("meta.import_xmp.apply", &ctx).unwrap();
        let items = || catalog::scan(&photos).unwrap().items;
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < end && !items().iter().all(|i| crate::iptc::read_all(i).contains_key("caption_writer")) {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let want = |id: &str| r.template.edits.iter().find(|e| e.field == id).map(|e| e.text.clone()).unwrap();
        for it in items() {
            let all = crate::iptc::read_all(&it);
            let get = |id: &str| all.get(id).map(crate::iptc::to_text).unwrap_or_default();
            for id in ["title", "headline", "description", "city", "country", "country_code", "category", "supp_categories", "creator", "creator_title", "caption_writer", "credit", "source", "rights", "usage_terms", "keywords", "organisations", "marked", "digital_source"] {
                assert_eq!(get(id), want(id), "{}: {id}", it.name);
            }
            assert!(get("description").contains('\n'), "line breaks kept");
            assert_eq!(get("date_created"), "", "a fixed date is not written unless asked");
            assert_eq!(get("persons"), "", "empty entries are not written");
        }
        // The JPEGs carry the caption in IPTC-IIM too, for older readers.
        let b = std::fs::read(photos.join("A.jpg")).unwrap();
        let iim = crate::iim::fields(&crate::iim::read_jpeg(&b).expect("IIM block"));
        assert!(iim.iter().any(|(id, v)| *id == "caption_writer" && crate::iptc::to_text(v) == want("caption_writer")), "{iim:?}");
        assert!(photos.join("C.xmp").exists(), "the RAW got a sidecar");
    }
}

/// Real Fujifilm RAFs (LUCIDA_TEST_RAF=<folder>): orientation from the RAF, development of
/// compressed files through the macOS RAW engine.
#[test]
fn real_raf_files() {
    let Ok(dir) = std::env::var("LUCIDA_TEST_RAF") else { return };
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("raf")) {
            continue;
        }
        let bytes = std::fs::read(&p).unwrap();
        let o = lucida_raw::orientation(&bytes);
        let full = decode::full(&p).unwrap();
        println!("{}: orientation {o:?}, preview {:?} {}", p.display(), full.size, full.source);
        assert_eq!(full.orientation, o.unwrap_or(1) as u8);
        assert_eq!(decode::thumb(&p).unwrap().orientation, full.orientation, "thumbnail");
        assert_eq!(decode::quick_thumb(&p).map(|t| t.orientation), Some(full.orientation), "quick thumbnail");
        let cache = tempfile::tempdir().unwrap();
        crate::cache::thumb(Some(cache.path()), &p).unwrap();
        assert_eq!(crate::cache::get(cache.path(), &p).unwrap().orientation, full.orientation, "cached thumbnail");
        let t = std::time::Instant::now();
        let dev = decode::full_developed(&p, decode::Detail::Full);
        match dev {
            Ok(d) => {
                println!("  developed {:?} orientation {} in {:?}: {}", d.size, d.orientation, t.elapsed(), d.source);
                assert!(d.size[0].max(d.size[1]) > 4000);
                // Upright the same way as the preview once each one's orientation is applied.
                let upright = |size: [usize; 2], o: u8| if (5..=8).contains(&o) { size[1] > size[0] } else { size[0] > size[1] };
                assert_eq!(upright(d.size, d.orientation), upright(full.size, full.orientation));
            }
            Err(e) => panic!("{e}"),
        }
    }
}

/// Real DNGs (LUCIDA_TEST_DNG=<file>, LUCIDA_TEST_DNG_OUT=<dir>): developed vs camera preview.
#[test]
fn real_dng_look() {
    let (Ok(f), Ok(out)) = (std::env::var("LUCIDA_TEST_DNG"), std::env::var("LUCIDA_TEST_DNG_OUT")) else { return };
    let p = Path::new(&f);
    let bytes = std::fs::read(p).unwrap();
    let stats = |rgb: &decode::Rgb| {
        let n = (rgb.w * rgb.h) as f64;
        let (mut l, mut l2, mut sat) = (0.0, 0.0, 0.0);
        for px in rgb.px.as_chunks::<3>().0 {
            let (r, g, b) = (px[0] as f64, px[1] as f64, px[2] as f64);
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            l += y;
            l2 += y * y;
            let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
            sat += if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        }
        let m = l / n;
        format!("mean {:.1} contrast {:.1} saturation {:.3}", m, (l2 / n - m * m).sqrt(), sat / n)
    };
    let save = |rgb: &decode::Rgb, name: &str| {
        let small = decode::fit(decode::Rgb { w: rgb.w, h: rgb.h, px: rgb.px.clone() }, 1200);
        image::RgbImage::from_raw(small.w as u32, small.h as u32, small.px).unwrap().save(Path::new(&out).join(name)).unwrap();
    };
    let prev = lucida_raw::embedded_previews(&bytes);
    let big = prev.iter().max_by_key(|p| p.width * p.height).unwrap();
    let jpg = decode::decode_jpeg(big.jpeg).unwrap();
    println!("preview   {}x{} {}", jpg.w, jpg.h, stats(&jpg));
    save(&jpg, "preview.png");
    let (dev, _) = decode::develop(&bytes, u32::MAX).map_err(String::from).unwrap();
    println!("developed {}x{} {}", dev.w, dev.h, stats(&dev));
    save(&dev, "developed.png");
}

