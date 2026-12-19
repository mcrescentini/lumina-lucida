#![allow(clippy::chunks_exact_to_as_chunks)]
//! Image decoding: picks the fastest source (camera JPEG, RAW embedded preview, other decoder),
//! decodes on the CPU with SIMD and scales to the requested level of detail.

use std::io::Cursor;
use std::path::Path;

use egui::ColorImage;
use fast_image_resize as fr;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

use crate::catalog;

/// Longest side of grid / filmstrip thumbnails, in pixels.
pub const THUMB_PX: u32 = 384;
/// Longest side of the "screen" level used when the image fits the window.
pub const SCREEN_PX: u32 = 3072;
/// GPU texture limit we stay under for the full-resolution level.
pub const MAX_TEXTURE_PX: u32 = 8192;

/// Largest image Lucida decodes (500 megapixels, above any camera; a 400 MP multi-shot fits).
/// Checked from the header before any pixel buffer is allocated, so a damaged or crafted file
/// cannot make the app ask for gigabytes of memory.
pub const MAX_PIXELS: u64 = 500_000_000;
/// Largest single buffer a decoder may allocate (500 MP × 4 channels × 2 bytes).
const MAX_ALLOC: u64 = 4 << 30;

/// Refuses images above [`MAX_PIXELS`] (or with a zero side).
pub fn check_size(w: u64, h: u64) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err(tx!("immagine senza dimensioni", "image has no size").into());
    }
    match w.checked_mul(h) {
        Some(n) if n <= MAX_PIXELS => Ok(()),
        _ => Err(tf!("immagine troppo grande ({w}×{h}, oltre {} megapixel)", "image too large ({w}×{h}, over {} megapixels)", MAX_PIXELS / 1_000_000)),
    }
}

pub struct Rgb {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

pub struct ThumbData {
    pub image: ColorImage,
    pub orientation: u8,
}

pub struct FullData {
    /// Fits within `SCREEN_PX`.
    pub screen: ColorImage,
    /// Present only when the source is larger than the screen level.
    pub full: Option<ColorImage>,
    /// Frames of an animated GIF/WebP (image, duration in ms); empty for still images.
    pub frames: Vec<(ColorImage, u32)>,
    /// Smaller copies of the screen level (halving each time down to ~700 px): a CPU mip chain,
    /// so a photo shown small stays smooth (wgpu textures in egui have no mipmaps).
    pub levels: Vec<ColorImage>,
    pub orientation: u8,
    /// Decoded source size in pixels (before orientation).
    pub size: [usize; 2],
    /// The textures hold fewer pixels than `size` (a RAW developed at screen detail).
    pub reduced: bool,
    /// Where the pixels came from, e.g. "Anteprima incorporata 1920×1280".
    pub source: String,
    pub exif: Vec<(String, String)>,
    /// 256-bin histograms of R, G, B and luminance (from the screen level).
    pub histogram: Box<[[u32; 256]; 4]>,
    /// Overlay marking blown highlights (red) and blocked shadows (blue), transparent elsewhere.
    pub clipping: ColorImage,
    /// Overlay marking the sharpest edges (focus peaking), transparent elsewhere.
    pub peaking: ColorImage,
}

/// Longest side of the analysis overlays.
const OVERLAY_PX: u32 = 1600;


fn histogram(rgb: &Rgb) -> Box<[[u32; 256]; 4]> {
    let mut h = Box::new([[0u32; 256]; 4]);
    for p in rgb.px.as_chunks::<3>().0 {
        h[0][p[0] as usize] += 1;
        h[1][p[1] as usize] += 1;
        h[2][p[2] as usize] += 1;
        let y = (u32::from(p[0]) * 54 + u32::from(p[1]) * 183 + u32::from(p[2]) * 19) >> 8;
        h[3][y.min(255) as usize] += 1;
    }
    h
}

fn clipping_overlay(rgb: &Rgb) -> ColorImage {
    let mut out = ColorImage::new([rgb.w, rgb.h], vec![egui::Color32::TRANSPARENT; rgb.w * rgb.h]);
    for (o, p) in out.pixels.iter_mut().zip(rgb.px.chunks_exact(3)) {
        if p[0] >= 254 || p[1] >= 254 || p[2] >= 254 {
            *o = egui::Color32::from_rgb(255, 40, 40);
        } else if p[0] <= 2 && p[1] <= 2 && p[2] <= 2 {
            *o = egui::Color32::from_rgb(40, 110, 255);
        }
    }
    out
}

/// Sobel gradient magnitude on luminance; the strongest ~4 % of edges (and at least a fixed
/// contrast) are marked. Sharp areas light up, soft or shaken pictures barely do.
fn peaking_overlay(rgb: &Rgb) -> ColorImage {
    let (w, h) = (rgb.w, rgb.h);
    let lum: Vec<i32> = rgb.px.as_chunks::<3>().0.iter().map(|p| (i32::from(p[0]) * 54 + i32::from(p[1]) * 183 + i32::from(p[2]) * 19) >> 8).collect();
    let mut mag = vec![0u16; w * h];
    let mut hist = [0u32; 1024];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let at = |dx: isize, dy: isize| lum[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
            let gx = at(1, -1) + 2 * at(1, 0) + at(1, 1) - at(-1, -1) - 2 * at(-1, 0) - at(-1, 1);
            let gy = at(-1, 1) + 2 * at(0, 1) + at(1, 1) - at(-1, -1) - 2 * at(0, -1) - at(1, -1);
            let m = ((gx.abs() + gy.abs()) as u32).min(1023) as u16;
            mag[y * w + x] = m;
            hist[m as usize] += 1;
        }
    }
    let total: u32 = hist.iter().sum();
    let mut acc = 0;
    let mut thr = 1023;
    for (i, c) in hist.iter().enumerate().rev() {
        acc += c;
        if acc * 25 >= total {
            thr = i;
            break;
        }
    }
    let thr = thr.max(220) as u16;
    let mut out = ColorImage::new([w, h], vec![egui::Color32::TRANSPARENT; w * h]);
    for (o, m) in out.pixels.iter_mut().zip(&mag) {
        if *m >= thr {
            *o = egui::Color32::from_rgb(60, 255, 90);
        }
    }
    out
}

pub fn decode_jpeg(b: &[u8]) -> Result<Rgb, String> {
    let opts = DecoderOptions::default()
        .set_strict_mode(false)
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(65535)
        .set_max_height(65535);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(b), opts);
    d.decode_headers().map_err(|e| format!("JPEG: {e:?}"))?;
    if let Some(i) = d.info() {
        check_size(u64::from(i.width), u64::from(i.height))?;
    }
    let px = d.decode().map_err(|e| format!("JPEG: {e:?}"))?;
    let info = d.info().ok_or("JPEG: no header")?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    if px.len() < w * h * 3 {
        return Err(tx!("JPEG: dati incompleti", "JPEG: short output").into());
    }
    Ok(Rgb { w, h, px })
}

pub fn is_heif(path: &Path) -> bool {
    matches!(catalog::ext_of(path).as_str(), "heic" | "heif" | "hif")
}

/// Colour space of a HEIF's primary image: its ICC profile, else what `nclx` declares
/// (iPhones write Display P3; some cameras Rec. 2020). `None` = sRGB.
fn heif_profile(b: &[u8]) -> Option<lucida_cms::Profile> {
    let ctx = heic_rs::context::Context::open(b).ok()?;
    let p = ctx.props(ctx.meta.primary).ok()?;
    if let Some(icc) = p.icc
        && let Ok(prof) = lucida_cms::Profile::parse(icc)
    {
        return Some(prof);
    }
    match p.nclx.map(|n| n.primaries) {
        Some(11 | 12) => Some(lucida_cms::Builtin::DisplayP3.profile().clone()),
        Some(9) => Some(lucida_cms::Builtin::Rec2020.profile().clone()),
        _ => None,
    }
}

fn heif_rgb(img: heic_rs::Image) -> Result<Rgb, String> {
    let (w, h) = (img.width as usize, img.height as usize);
    if img.data.len() < w * h * 3 {
        return Err(tx!("HEIC: dati incompleti", "HEIC: incomplete data").into());
    }
    Ok(Rgb { w, h, px: img.data })
}

/// HEIC/HEIF through the pure-Rust decoder: rotation and mirroring come from the HEIF `irot`/`imir`
/// properties (already applied, so the orientation returned is always 1; the EXIF tag is only
/// informative in HEIF), colours converted from Display P3 / Rec. 2020 to sRGB.
pub fn decode_heif(b: &[u8]) -> Result<Rgb, String> {
    let opts = heic_rs::DecodeOptions::default().with_layout(heic_rs::PixelLayout::Rgb8).with_transforms(true).with_max_pixels(Some(MAX_PIXELS));
    let img = std::panic::catch_unwind(|| heic_rs::decode(b, &opts)).map_err(|_| tx!("HEIC: errore interno del decoder", "HEIC: internal decoder error").to_string())?.map_err(|e| format!("HEIC: {e}"))?;
    let mut rgb = heif_rgb(img)?;
    if let Some(p) = heif_profile(b) {
        convert_to_srgb(&mut rgb, &p);
    }
    Ok(rgb)
}

/// The small thumbnail iPhones and cameras store inside a HEIC (about 320 px), in a few ms.
pub fn heif_thumbnail(b: &[u8]) -> Option<Rgb> {
    let opts = heic_rs::DecodeOptions::default().with_layout(heic_rs::PixelLayout::Rgb8).with_transforms(true).with_max_pixels(Some(MAX_PIXELS));
    let img = std::panic::catch_unwind(|| heic_rs::decode_thumbnail(b, &opts)).ok()?.ok()??;
    let mut rgb = heif_rgb(img).ok()?;
    if let Some(p) = heif_profile(b) {
        convert_to_srgb(&mut rgb, &p);
    }
    Some(rgb)
}

/// The XMP packet of a HEIC's primary image, wherever it sits in the file.
pub fn heif_xmp(b: &[u8]) -> Option<String> {
    let ctx = heic_rs::context::Context::open(b).ok()?;
    let id = ctx.xmp_item(ctx.meta.primary)?;
    let data = ctx.item_data(id).ok()?;
    crate::meta::find_xmp(&data).map(str::to_string)
}

/// The EXIF TIFF block of a HEIC's primary image (for export into JPEG).
pub fn heif_exif(b: &[u8]) -> Option<Vec<u8>> {
    let ctx = heic_rs::context::Context::open(b).ok()?;
    ctx.exif(ctx.meta.primary).ok()?.map(<[u8]>::to_vec)
}

/// Photoshop PSD/PSB: the merged (flattened) image Photoshop stores with "Maximize compatibility",
/// read with PhotoSplice's PSD crate. RGB, grayscale and CMYK at 8, 16 and 32 bits; the embedded ICC
/// profile is honoured.
fn decode_psd(b: &[u8]) -> Result<Rgb, String> {
    use lucida_psd::header::ColorMode;
    let psd = lucida_psd::file::PsdFile::from_bytes(b).map_err(|e| format!("PSD: {e}"))?;
    let h = &psd.header;
    let (w, ht) = (h.width as usize, h.height as usize);
    check_size(w as u64, ht as u64)?;
    let n = w * ht;
    let planes = psd.decode_merged().map_err(|e| format!("PSD: {e}"))?;
    let bps = usize::from(h.depth / 8).max(1);
    if h.depth == 1 {
        return Err(tx!("PSD bitmap a 1 bit non supportato", "1-bit bitmap PSD not supported").into());
    }
    // Sample `i` of channel `c` as 0..1.
    let sample = |c: usize, i: usize| -> f32 {
        let o = (c * n + i) * bps;
        match h.depth {
            8 => f32::from(planes.get(o).copied().unwrap_or(0)) / 255.0,
            16 => f32::from(u16::from_be_bytes([planes.get(o).copied().unwrap_or(0), planes.get(o + 1).copied().unwrap_or(0)])) / 65535.0,
            // 32-bit documents are linear light: encode with the sRGB curve.
            _ => {
                let v = f32::from_be_bytes([planes.get(o).copied().unwrap_or(0), planes.get(o + 1).copied().unwrap_or(0), planes.get(o + 2).copied().unwrap_or(0), planes.get(o + 3).copied().unwrap_or(0)]).clamp(0.0, 1.0);
                if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
            }
        }
    };
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut px = Vec::with_capacity(n * 3);
    match h.color_mode {
        ColorMode::Rgb => {
            for i in 0..n {
                px.extend_from_slice(&[q(sample(0, i)), q(sample(1, i)), q(sample(2, i))]);
            }
        }
        ColorMode::Grayscale | ColorMode::Duotone => {
            for i in 0..n {
                let v = q(sample(0, i));
                px.extend_from_slice(&[v, v, v]);
            }
        }
        ColorMode::Cmyk => {
            // PSD stores CMYK inverted (1 = no ink). With a CMYK profile use it, else a naive mix.
            let ink: Vec<u8> = (0..n).flat_map(|i| (0..4).map(move |c| (c, i))).map(|(c, i)| q(1.0 - sample(c, i))).collect();
            let profile = psd.icc_profile().and_then(|p| lucida_cms::Profile::parse(p).ok()).filter(|p| p.color_space == lucida_cms::ColorSpace::Cmyk);
            match profile.and_then(|p| lucida_cms::Transform::new(&p, lucida_cms::builtin::srgb(), lucida_cms::Intent::Perceptual, true).ok()) {
                Some(t) => {
                    px.resize(n * 3, 0);
                    t.convert_u8(&ink, 4, &mut px, 3, false);
                }
                None => {
                    for k in ink.chunks_exact(4) {
                        let kk = 1.0 - f32::from(k[3]) / 255.0;
                        px.extend((0..3).map(|c| q((1.0 - f32::from(k[c]) / 255.0) * kk)));
                    }
                }
            }
            return Ok(Rgb { w, h: ht, px });
        }
        other => return Err(tf!("PSD in modalità colore {other:?} non supportata", "PSD colour mode {other:?} not supported")),
    }
    let mut rgb = Rgb { w, h: ht, px };
    if let Some(icc) = psd.icc_profile() {
        to_srgb_icc(&mut rgb, icc);
    }
    Ok(rgb)
}

/// Stereo display for MPO / JPS 3D photos: 0 = left eye only, 1 = red/cyan anaglyph, 2 = side by side.
pub static STEREO: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The second picture of an MPO (CIPA DC-007 Multi-Picture Format: index in the first APP2 "MPF").
fn mpo_second(b: &[u8]) -> Option<&[u8]> {
    let (segs, _) = crate::jpegmeta::segments(b).ok()?;
    let s = segs.iter().find(|s| s.marker == 0xE2 && b[s.payload.clone()].starts_with(b"MPF\0"))?;
    let base = s.payload.start + 4;
    let t = &b[base..s.payload.end];
    let le = t.get(..2)? == b"II";
    let u16_at = |o: usize| -> Option<u16> { let x = [*t.get(o)?, *t.get(o + 1)?]; Some(if le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) }) };
    let u32_at = |o: usize| -> Option<u32> { let x = [*t.get(o)?, *t.get(o + 1)?, *t.get(o + 2)?, *t.get(o + 3)?]; Some(if le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) }) };
    let ifd = u32_at(4)? as usize;
    let n = usize::from(u16_at(ifd)?);
    for i in 0..n.min(64) {
        let e = ifd + 2 + i * 12;
        if u16_at(e)? == 0xB002 {
            let entries = u32_at(e + 8)? as usize;
            // Entry 2 (16 bytes each): attribute, size, offset (relative to the MPF header).
            let size = u32_at(entries + 16 + 4)? as usize;
            let off = u32_at(entries + 16 + 8)? as usize;
            return b.get(base + off..base + off + size);
        }
    }
    None
}

fn stereo_compose(left: Rgb, right: Rgb) -> Rgb {
    match STEREO.load(std::sync::atomic::Ordering::Relaxed) {
        1 if left.w == right.w && left.h == right.h => {
            let px = left.px.chunks_exact(3).zip(right.px.chunks_exact(3)).flat_map(|(l, r)| [l[0], r[1], r[2]]).collect();
            Rgb { w: left.w, h: left.h, px }
        }
        2 if left.h == right.h => {
            let w = left.w + right.w;
            let mut px = Vec::with_capacity(w * left.h * 3);
            for y in 0..left.h {
                px.extend_from_slice(&left.px[y * left.w * 3..(y + 1) * left.w * 3]);
                px.extend_from_slice(&right.px[y * right.w * 3..(y + 1) * right.w * 3]);
            }
            Rgb { w, h: left.h, px }
        }
        _ => left,
    }
}

fn half(src: &Rgb, right_half: bool) -> Rgb {
    let hw = src.w / 2;
    let x0 = if right_half { hw } else { 0 };
    let mut px = Vec::with_capacity(hw * src.h * 3);
    for y in 0..src.h {
        px.extend_from_slice(&src.px[(y * src.w + x0) * 3..(y * src.w + x0 + hw) * 3]);
    }
    Rgb { w: hw, h: src.h, px }
}

/// SVG rendered with resvg on white, at about `long` pixels; system fonts for text.
fn decode_svg(b: &[u8], long: u32) -> Result<Rgb, String> {
    use resvg::{tiny_skia, usvg};
    static FONTS: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> = std::sync::OnceLock::new();
    let db = FONTS.get_or_init(|| {
        let mut d = usvg::fontdb::Database::new();
        d.load_system_fonts();
        std::sync::Arc::new(d)
    });
    // usvg recognises gzip-compressed SVGZ by itself.
    let data = b;
    let opt = usvg::Options { fontdb: db.clone(), ..Default::default() };
    let tree = usvg::Tree::from_data(data, &opt).map_err(|e| format!("SVG: {e}"))?;
    let size = tree.size();
    let s = long as f32 / size.width().max(size.height()).max(1.0);
    let (w, h) = (((size.width() * s).ceil() as u32).max(1), ((size.height() * s).ceil() as u32).max(1));
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or(tx!("SVG troppo grande", "SVG too large"))?;
    pm.fill(tiny_skia::Color::WHITE);
    resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    let px = pm.data().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    Ok(Rgb { w: w as usize, h: h as usize, px })
}

/// JPEG XL with jxl-oxide (pure Rust, already used for DNG 1.7).
fn decode_jxl(b: &[u8]) -> Result<Rgb, String> {
    let img = jxl_oxide::JxlImage::builder().read(std::io::Cursor::new(b)).map_err(|e| format!("JPEG XL: {e}"))?;
    check_size(u64::from(img.width()), u64::from(img.height()))?;
    let render = img.render_frame(0).map_err(|e| format!("JPEG XL: {e}"))?;
    let mut stream = render.stream_no_alpha();
    let (w, h, c) = (stream.width() as usize, stream.height() as usize, stream.channels() as usize);
    let mut buf = vec![0u8; w * h * c];
    stream.write_to_buffer(&mut buf);
    let px = if c == 1 { buf.iter().flat_map(|&v| [v, v, v]).collect() } else { buf.chunks_exact(c).flat_map(|p| [p[0], p[1], p[2]]).collect() };
    Ok(Rgb { w, h, px })
}

/// Video poster frame from the system thumbnailer (macOS Quick Look; `ffmpegthumbnailer` on Linux
/// when installed). Nothing is bundled.
fn video_poster(path: &Path, size: u32) -> Result<Rgb, String> {
    let dir = std::env::temp_dir().join(format!("lucida-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = if cfg!(target_os = "macos") {
        std::process::Command::new("qlmanage").args(["-t", "-s", &size.to_string(), "-o"]).arg(&dir).arg(path).output().map_err(|e| e.to_string())?;
        dir.join(format!("{}.png", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
    } else {
        let png = dir.join("poster.png");
        std::process::Command::new("ffmpegthumbnailer").arg("-i").arg(path).arg("-o").arg(&png).args(["-s", &size.to_string()]).output().map_err(|_| tx!("nessun generatore di miniature video", "no video thumbnailer available").to_string())?;
        png
    };
    let img = image::open(&out).map_err(|_| tx!("anteprima video non disponibile", "video preview not available").to_string())?.to_rgb8();
    let _ = std::fs::remove_file(&out);
    Ok(Rgb { w: img.width() as usize, h: img.height() as usize, px: img.into_raw() })
}

/// macOS fallback for formats without a Rust decoder here (AVIF, JPEG 2000…): the system's ImageIO
/// converts through `sips`.
fn decode_via_sips(path: &Path) -> Result<Rgb, String> {
    if !cfg!(target_os = "macos") {
        return Err(tf!("formato {} non supportato su questo sistema", "{} format not supported on this system", catalog::ext_of(path).to_uppercase()));
    }
    let out = std::env::temp_dir().join(format!("lucida-sips-{}-{}.png", std::process::id(), xxhash_rust::xxh3::xxh3_64(path.to_string_lossy().as_bytes())));
    let st = std::process::Command::new("sips").args(["-s", "format", "png"]).arg(path).arg("--out").arg(&out).output().map_err(|e| e.to_string())?;
    if !st.status.success() {
        return Err(tx!("conversione di sistema non riuscita", "system conversion failed").into());
    }
    let img = image::open(&out).map_err(|e| e.to_string())?.to_rgb8();
    let _ = std::fs::remove_file(&out);
    Ok(Rgb { w: img.width() as usize, h: img.height() as usize, px: img.into_raw() })
}

/// First page of a PDF, rendered on white with hayro (pure Rust, the library PhotoSplice uses to read
/// PDFs) at about `long` pixels on the longest side.
fn decode_pdf(b: &[u8], long: u32) -> Result<Rgb, String> {
    use hayro::hayro_syntax::Pdf;
    let pdf = Pdf::new(b.to_vec()).map_err(|e| format!("PDF: {e:?}"))?;
    let pages = pdf.pages();
    let page = pages.first().ok_or(tx!("PDF senza pagine", "PDF has no pages"))?;
    let (w, h) = page.render_dimensions();
    let scale = (long as f32 / w.max(h).max(1.0)).clamp(0.05, 8.0);
    let settings = hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE };
    let cache = hayro::RenderCache::new();
    let pm = hayro::render(page, &cache, &Default::default(), &Default::default(), &settings);
    let (pw, ph) = (usize::from(pm.width()), usize::from(pm.height()));
    let rgba = pm.data_as_u8_slice();
    let px = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    Ok(Rgb { w: pw, h: ph, px })
}

/// Formats beyond JPEG/RAW through PhotoSplice's codecs (HEIC, EXR, FITS, DDS, DPX…), with the
/// `image` crate as fallback. Alpha is composited over mid grey; embedded ICC profiles are honoured.
fn decode_other(b: &[u8]) -> Result<Rgb, String> {
    let limits = lucida_codecs::Limits { max_pixels: MAX_PIXELS, max_alloc: MAX_ALLOC, ..Default::default() };
    match lucida_codecs::decode_with(b, &lucida_codecs::DecodeOptions { limits, ..Default::default() }) {
        Ok(img) => {
            let (w, h) = (img.width() as usize, img.height() as usize);
            let rgba = img.to_rgba8();
            let mut px = Vec::with_capacity(w * h * 3);
            for p in rgba.as_chunks::<4>().0 {
                let a = u32::from(p[3]);
                for c in &p[..3] {
                    px.push(((u32::from(*c) * a + 128 * (255 - a)) / 255) as u8);
                }
            }
            let mut rgb = Rgb { w, h, px };
            if let Some(icc) = &img.icc {
                to_srgb_icc(&mut rgb, icc);
            }
            Ok(rgb)
        }
        Err(_) => {
            let reader = || image::ImageReader::new(Cursor::new(b)).with_guessed_format().map_err(|e| e.to_string());
            let (w, h) = reader()?.into_dimensions().map_err(|e| e.to_string())?;
            check_size(u64::from(w), u64::from(h))?;
            let mut r = reader()?;
            let mut lim = image::Limits::default();
            lim.max_alloc = Some(MAX_ALLOC);
            r.limits(lim);
            let img = r.decode().map_err(|e| e.to_string())?.to_rgb8();
            let (w, h) = (img.width() as usize, img.height() as usize);
            Ok(Rgb { w, h, px: img.into_raw() })
        }
    }
}

/// sRGB → monitor transform, set when the display profile is known and is not sRGB.
static DISPLAY: std::sync::RwLock<Option<std::sync::Arc<lucida_cms::Transform>>> = std::sync::RwLock::new(None);

/// Sets the monitor profile (`None` = assume sRGB). Returns whether the transform changed.
pub fn set_display_profile(icc: Option<&[u8]>) -> bool {
    let t = icc.and_then(|b| lucida_cms::Profile::parse(b).ok()).filter(|p| p.color_space == lucida_cms::ColorSpace::Rgb && !p.same_colors(lucida_cms::builtin::srgb())).and_then(|p| {
        lucida_cms::Transform::new(lucida_cms::builtin::srgb(), &p, lucida_cms::Intent::Perceptual, true).ok()
    });
    let Ok(mut g) = DISPLAY.write() else { return false };
    let changed = g.is_some() != t.is_some() || t.is_some();
    *g = t.map(std::sync::Arc::new);
    changed
}

/// Converts sRGB pixels to the monitor's colours (no-op on an sRGB or unknown display).
pub fn to_display(rgb: &mut Rgb) {
    let t = DISPLAY.read().ok().and_then(|g| g.clone());
    if let Some(t) = t {
        let mut out = vec![0u8; rgb.px.len()];
        t.convert_u8(&rgb.px, 3, &mut out, 3, false);
        rgb.px = out;
    }
}

/// Converts pixels from `src` to sRGB (the display assumption until the monitor profile is read).
fn convert_to_srgb(rgb: &mut Rgb, src: &lucida_cms::Profile) {
    if src.color_space != lucida_cms::ColorSpace::Rgb || src.same_colors(lucida_cms::builtin::srgb()) {
        return;
    }
    let Ok(t) = lucida_cms::Transform::new(src, lucida_cms::builtin::srgb(), lucida_cms::Intent::Perceptual, true) else { return };
    let mut out = vec![0u8; rgb.px.len()];
    t.convert_u8(&rgb.px, 3, &mut out, 3, false);
    rgb.px = out;
}

fn to_srgb_icc(rgb: &mut Rgb, icc: &[u8]) {
    if let Ok(p) = lucida_cms::Profile::parse(icc) {
        convert_to_srgb(rgb, &p);
    }
}

/// The ICC profile of a JPEG (APP2 `ICC_PROFILE` chunks, reassembled in order).
pub fn jpeg_icc(b: &[u8]) -> Option<Vec<u8>> {
    let (segs, _) = crate::jpegmeta::segments(b).ok()?;
    let mut chunks: Vec<(u8, &[u8])> = segs
        .iter()
        .filter(|s| s.marker == 0xE2)
        .filter_map(|s| {
            let p = &b[s.payload.clone()];
            if !p.starts_with(b"ICC_PROFILE\0") {
                return None;
            }
            Some((*p.get(12)?, p.get(14..)?))
        })
        .collect();
    if chunks.is_empty() {
        return None;
    }
    chunks.sort_by_key(|c| c.0);
    Some(chunks.into_iter().flat_map(|c| c.1.iter().copied()).collect())
}


/// Scales so the longest side is at most `max`, with a proper (convolution) filter.
pub fn fit(src: Rgb, max: u32) -> Rgb {
    let long = src.w.max(src.h) as u32;
    if long <= max || src.w == 0 || src.h == 0 {
        return src;
    }
    let s = f64::from(max) / f64::from(long);
    let nw = ((src.w as f64 * s).round() as u32).max(1);
    let nh = ((src.h as f64 * s).round() as u32).max(1);
    let (w, h) = (src.w as u32, src.h as u32);
    let Ok(from) = fr::images::Image::from_vec_u8(w, h, src.px, fr::PixelType::U8x3) else {
        return Rgb { w: 0, h: 0, px: Vec::new() };
    };
    let mut to = fr::images::Image::new(nw, nh, fr::PixelType::U8x3);
    let opts = fr::ResizeOptions::new().resize_alg(fr::ResizeAlg::Convolution(fr::FilterType::Bilinear));
    if fr::Resizer::new().resize(&from, &mut to, Some(&opts)).is_err() {
        return Rgb { w: 0, h: 0, px: Vec::new() };
    }
    Rgb { w: nw as usize, h: nh as usize, px: to.into_vec() }
}

/// [`fit`] without taking the source (a copy when it already fits).
pub fn fit_ref(src: &Rgb, max: u32) -> Rgb {
    let long = src.w.max(src.h) as u32;
    if long <= max || src.w == 0 || src.h == 0 {
        return Rgb { w: src.w, h: src.h, px: src.px.clone() };
    }
    let s = f64::from(max) / f64::from(long);
    let nw = ((src.w as f64 * s).round() as u32).max(1);
    let nh = ((src.h as f64 * s).round() as u32).max(1);
    let Ok(from) = fr::images::ImageRef::new(src.w as u32, src.h as u32, &src.px, fr::PixelType::U8x3) else {
        return Rgb { w: 0, h: 0, px: Vec::new() };
    };
    let mut to = fr::images::Image::new(nw, nh, fr::PixelType::U8x3);
    let opts = fr::ResizeOptions::new().resize_alg(fr::ResizeAlg::Convolution(fr::FilterType::Bilinear));
    if fr::Resizer::new().resize(&from, &mut to, Some(&opts)).is_err() {
        return Rgb { w: 0, h: 0, px: Vec::new() };
    }
    Rgb { w: nw as usize, h: nh as usize, px: to.into_vec() }
}

/// RGB → RGBA texture pixels, on every core (a full-size RAW is tens of megapixels).
fn to_color(rgb: &Rgb) -> ColorImage {
    let n = rgb.w * rgb.h;
    let mut pixels = vec![egui::Color32::BLACK; n];
    let per = n.div_ceil(num_cpus::get().max(1)).max(1 << 16);
    std::thread::scope(|sc| {
        for (out, src) in pixels.chunks_mut(per).zip(rgb.px.chunks(per * 3)) {
            sc.spawn(move || {
                for (o, p) in out.iter_mut().zip(src.as_chunks::<3>().0) {
                    *o = egui::Color32::from_rgb(p[0], p[1], p[2]);
                }
            });
        }
    });
    ColorImage::new([rgb.w, rgb.h], pixels)
}

fn exif_orientation(bytes: &[u8]) -> Option<u8> {
    let e = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()?;
    let f = e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?;
    f.value.get_uint(0).map(|v| v as u8)
}

/// An embedded RAW preview decoded to sRGB, as stored (not yet oriented).
fn preview_srgb(bytes: &[u8], jpeg: &[u8]) -> Result<Rgb, String> {
    let mut rgb = decode_jpeg(jpeg)?;
    // Previews carry no profile of their own; the RAW's EXIF says sRGB or Adobe RGB.
    if let Some(icc) = jpeg_icc(jpeg) {
        to_srgb_icc(&mut rgb, &icc);
    } else if lucida_raw::embedded_preview_color_space(bytes) == Some(lucida_raw::PreviewColorSpace::AdobeRgb) {
        convert_to_srgb(&mut rgb, lucida_cms::Builtin::AdobeRgbCompat.profile());
    }
    Ok(rgb)
}

/// The camera's own rendering of a RAW, upright: its largest embedded preview, as the reference
/// a developed RAW's colour and tone are fitted to.
fn camera_reference(bytes: &[u8]) -> Option<Rgb> {
    let previews = lucida_raw::embedded_previews(bytes);
    let big = previews.iter().max_by_key(|p| u64::from(p.width) * u64::from(p.height))?;
    let rgb = preview_srgb(bytes, big.jpeg).ok()?;
    let o = lucida_raw::orientation(bytes).map(|o| o as u8).unwrap_or(1);
    Some(crate::output::orient(rgb, o))
}

/// Source pixels plus orientation and a human description of the source.
fn load_source(path: &Path, bytes: &[u8], want: u32) -> Result<(Rgb, u8, String), String> {
    if catalog::is_raw(path) {
        let previews = lucida_raw::embedded_previews(bytes);
        if previews.is_empty() {
            // No camera preview (some DNGs): develop the sensor data instead.
            return develop_file(path, bytes, want);
        }
        // Smallest preview that still covers the requested size, else the largest one.
        let pick = previews
            .iter()
            .filter(|p| p.width.max(p.height) >= want)
            .min_by_key(|p| u64::from(p.width) * u64::from(p.height))
            .or_else(|| previews.iter().max_by_key(|p| u64::from(p.width) * u64::from(p.height)))
            .expect("non-empty");
        let orientation = lucida_raw::orientation(bytes).map(|o| o as u8).unwrap_or(1);
        let rgb = preview_srgb(bytes, pick.jpeg)?;
        let desc = format!("Anteprima incorporata {}×{}", rgb.w, rgb.h);
        Ok((rgb, orientation, desc))
    } else if catalog::is_jpeg(path) || (bytes.starts_with(&[0xFF, 0xD8, 0xFF]) && !matches!(catalog::ext_of(path).as_str(), "mpo" | "jps")) {
        // Also JPEG content behind another extension (some phone exports name JPEGs .heic).
        let mut rgb = decode_jpeg(bytes)?;
        if let Some(icc) = jpeg_icc(bytes) {
            to_srgb_icc(&mut rgb, &icc);
        }
        let desc = format!("JPEG {}×{}", rgb.w, rgb.h);
        Ok((rgb, exif_orientation(bytes).unwrap_or(1), desc))
    } else if is_heif(path) && !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let rgb = decode_heif(bytes)?;
        let desc = format!("HEIC {}×{}", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if catalog::is_video(path) {
        let rgb = video_poster(path, want.clamp(THUMB_PX, 1920))?;
        let desc = format!("Video (fotogramma {}×{})", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if matches!(catalog::ext_of(path).as_str(), "svg" | "svgz") {
        let rgb = decode_svg(bytes, want.clamp(THUMB_PX, SCREEN_PX))?;
        let desc = format!("SVG {}×{}", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if catalog::ext_of(path) == "jxl" {
        let rgb = decode_jxl(bytes).or_else(|_| decode_via_sips(path))?;
        let desc = format!("JPEG XL {}×{}", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if matches!(catalog::ext_of(path).as_str(), "avif" | "jp2" | "j2k") {
        let rgb = decode_via_sips(path)?;
        let desc = format!("{} {}×{} (ImageIO)", catalog::ext_of(path).to_uppercase(), rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if catalog::ext_of(path) == "mpo" {
        let left = decode_jpeg(bytes)?;
        let o = exif_orientation(bytes).unwrap_or(1);
        let rgb = match mpo_second(bytes).and_then(|r| decode_jpeg(r).ok()) {
            Some(right) if want > THUMB_PX => stereo_compose(left, right),
            _ => left,
        };
        let desc = format!("MPO 3D {}×{}", rgb.w, rgb.h);
        Ok((rgb, o, desc))
    } else if catalog::ext_of(path) == "jps" {
        // JPS: side by side, cross-eyed (right eye on the left half).
        let both = decode_jpeg(bytes)?;
        let (left, right) = (half(&both, true), half(&both, false));
        let rgb = if want > THUMB_PX { stereo_compose(left, right) } else { left };
        let desc = format!("JPS 3D {}×{}", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if catalog::ext_of(path) == "pdf" {
        let rgb = decode_pdf(bytes, want.clamp(THUMB_PX, SCREEN_PX))?;
        let desc = format!("PDF pagina 1, {}×{}", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else if matches!(catalog::ext_of(path).as_str(), "psd" | "psb") {
        let rgb = decode_psd(bytes)?;
        let desc = format!("PSD {}×{}", rgb.w, rgb.h);
        Ok((rgb, 1, desc))
    } else {
        let rgb = decode_other(bytes)?;
        let desc = format!("{} {}×{}", catalog::ext_of(path).to_uppercase(), rgb.w, rgb.h);
        Ok((rgb, exif_orientation(bytes).unwrap_or(1), desc))
    }
}

/// The tiny thumbnail cameras store in the EXIF of a JPEG (and of a RAF's embedded JPEG), shown
/// instantly while the real thumbnail is decoded. Reads only the first bytes of the file.
pub fn quick_thumb(path: &Path) -> Option<ThumbData> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(1 << 20).read_to_end(&mut head).ok()?;
    if is_heif(path) && !head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let bytes = std::fs::read(path).ok()?;
        let mut rgb = heif_thumbnail(&bytes)?;
        to_display(&mut rgb);
        return Some(ThumbData { image: to_color(&rgb), orientation: 1 });
    }
    let jpeg: &[u8] = if catalog::is_jpeg(path) || head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        &head
    } else if head.starts_with(b"FUJIFILMCCD-RAW") {
        // RAF: big-endian offset of the embedded JPEG at byte 84.
        let off = u32::from_be_bytes(head.get(84..88)?.try_into().ok()?) as usize;
        head.get(off..)?
    } else {
        return None;
    };
    let e = exif::Reader::new().read_from_container(&mut Cursor::new(jpeg)).ok()?;
    let off = e.get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)?.value.get_uint(0)? as usize;
    let len = e.get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)?.value.get_uint(0)? as usize;
    let thumb = e.buf().get(off..off.checked_add(len)?)?;
    let mut rgb = decode_jpeg(thumb).ok()?;
    let orientation = e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)).map(|o| o as u8).unwrap_or(1);
    to_display(&mut rgb);
    Some(ThumbData { image: to_color(&rgb), orientation })
}

/// Full-resolution source pixels and the file's orientation (export, print).
pub fn source_rgb(path: &Path) -> Result<(Rgb, u8), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rgb, o, _) = load_source(path, &bytes, u32::MAX)?;
    Ok((rgb, o))
}

/// Thumbnail pixels (longest side `THUMB_PX`) and orientation.
pub fn thumb_rgb(path: &Path) -> Result<(Rgb, u8), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rgb, orientation, _) = load_source(path, &bytes, THUMB_PX)?;
    let small = fit(rgb, THUMB_PX);
    if small.w == 0 {
        return Err(tx!("ridimensionamento fallito", "resize failed").into());
    }
    Ok((small, orientation))
}

#[cfg(test)]
pub fn thumb(path: &Path) -> Result<ThumbData, String> {
    let (small, orientation) = thumb_rgb(path)?;
    Ok(ThumbData { image: to_color(&small), orientation })
}

/// Develops the RAW sensor data (fallback for files whose preview is missing or too small for 100 %).
/// `want` limits the size: a thumbnail uses the fast bilinear demosaic.
pub enum DevelopError {
    /// A RAW variant Lucida's decoder doesn't read yet (e.g. Fujifilm compressed RAF).
    Unsupported(String),
    Other(String),
}

impl From<DevelopError> for String {
    fn from(e: DevelopError) -> Self {
        match e {
            DevelopError::Unsupported(m) => tf!("sviluppo RAW: formato non ancora supportato ({m})", "RAW development: format not supported yet ({m})"),
            DevelopError::Other(m) => tf!("sviluppo RAW: {m}", "RAW development: {m}"),
        }
    }
}

/// Develops a RAW file; on macOS, a variant Lucida's decoder doesn't read is developed by the
/// system's RAW engine instead. Returns the pixels, the orientation still to apply, a description.
pub fn develop_file(path: &Path, bytes: &[u8], want: u32) -> Result<(Rgb, u8, String), String> {
    develop_file_at(path, bytes, want, Detail::Full).map(|(rgb, o, d, _)| (rgb, o, d))
}

/// How much of the sensor's resolution a development keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Every pixel (100 % view, export).
    Full,
    /// 2×2 sensor pixels binned into one (half the width and height): about four times faster,
    /// and still larger than the screen of a 24 MP or bigger sensor.
    Screen,
}

/// Pixels, orientation still to apply, description, and the full-resolution size when the
/// pixels are fewer (screen detail).
type DevelopedFile = (Rgb, u8, String, Option<[usize; 2]>);

/// [`develop_file`] at `detail`.
fn develop_file_at(path: &Path, bytes: &[u8], want: u32, detail: Detail) -> Result<DevelopedFile, String> {
    match develop_at(bytes, want, detail) {
        Ok((rgb, d, full)) => Ok((rgb, 1, d, full)),
        #[cfg(target_os = "macos")]
        Err(DevelopError::Unsupported(m)) => match develop_system(path) {
            Ok(rgb) => {
                // The TIFF carries the RAW's orientation and its decoding applies it already.
                let desc = format!("RAW sviluppato da macOS {}×{}", rgb.w, rgb.h);
                Ok((rgb, 1, desc, None))
            }
            Err(e) => {
                log::warn!("{}: macOS RAW engine: {e}", path.display());
                Err(DevelopError::Unsupported(m).into())
            }
        },
        Err(e) => {
            let _ = path;
            Err(e.into())
        }
    }
}

/// macOS: Apple's RAW engine through `sips` (part of the system, like `curl` for the maps), into a
/// temporary sRGB TIFF. Upright: the TIFF's orientation tag is applied when it is decoded.
#[cfg(target_os = "macos")]
fn develop_system(path: &Path) -> Result<Rgb, String> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("lucida-raw-{}-{n}.tif", std::process::id()));
    let out = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "tiff", "-m", "/System/Library/ColorSync/Profiles/sRGB Profile.icc"])
        .arg(path)
        .arg("--out")
        .arg(&tmp)
        .output()
        .map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&tmp);
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    decode_other(&bytes.map_err(|e| e.to_string())?)
}

#[cfg(test)]
pub fn develop(bytes: &[u8], want: u32) -> Result<(Rgb, String), DevelopError> {
    develop_at(bytes, want, Detail::Full).map(|(rgb, d, _)| (rgb, d))
}

fn develop_at(bytes: &[u8], want: u32, detail: Detail) -> Result<(Rgb, String, Option<[usize; 2]>), DevelopError> {
    let mut opts = lucida_raw::DevelopOptions {
        demosaic: if want <= THUMB_PX { lucida_raw::Demosaic::Bilinear } else { lucida_raw::Demosaic::Mhc },
        orient: true,
        limits: lucida_raw::Limits { max_pixels: MAX_PIXELS, max_alloc: MAX_ALLOC, ..Default::default() },
        // 8-bit sRGB straight from the development, in the same pass.
        srgb8: true,
        ..Default::default()
    };
    let raw_err = |e| match e {
        lucida_raw::RawError::Unsupported(m) => DevelopError::Unsupported(m),
        e => DevelopError::Other(format!("{e:?}")),
    };
    let sensor = lucida_raw::decode(bytes, &opts.limits).map_err(raw_err)?;
    // Match the camera's JPEG (its colour and contrast), so that swapping the embedded preview for
    // the developed RAW only adds detail; when the fit is rejected the neutral rendering stays.
    if let Some(r) = camera_reference(bytes) {
        let reference = lucida_raw::Reference { width: r.w as u32, height: r.h as u32, rgb: &r.px };
        match lucida_raw::fit_look(&sensor, &opts, &reference) {
            Ok(look) => opts.camera_look = Some(look),
            Err(e) => log::info!("{e}"),
        }
    }
    // Screen detail: binned Bayer data (other sensors, e.g. X-Trans, develop in full).
    let half = if detail == Detail::Screen { lucida_raw::half_size(&sensor) } else { None };
    let d = lucida_raw::develop_sensor(half.as_ref().unwrap_or(&sensor), &opts).map_err(raw_err)?;
    let (w, h) = (d.width as usize, d.height as usize);
    let rgb = Rgb { w, h, px: d.srgb8 };
    if half.is_none() {
        return Ok((rgb, format!("RAW sviluppato {w}×{h}"), None));
    }
    let (cw, ch) = (sensor.crop.width, sensor.crop.height);
    let full = if (5..=8).contains(&sensor.orientation) { [ch, cw] } else { [cw, ch] };
    Ok((rgb, format!("RAW sviluppato {}×{} a metà risoluzione", full[0], full[1]), Some(full)))
}

/// Full decode of a RAW from its sensor data (used on request when the preview is small).
pub fn full_developed(path: &Path, detail: Detail) -> Result<FullData, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rgb, o, source, full) = develop_file_at(path, &bytes, u32::MAX, detail)?;
    let mut f = finish_full(rgb, o, source, exif_summary(&bytes, path))?;
    if let Some(size) = full {
        // Shown at its real size: the textures are half of it until the full development.
        f.size = size;
        f.reduced = true;
    }
    Ok(f)
}

pub fn full(path: &Path) -> Result<FullData, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rgb, orientation, source) = load_source(path, &bytes, u32::MAX)?;
    let exif = exif_summary(&bytes, path);
    let mut f = finish_full(rgb, orientation, source, exif)?;
    if matches!(catalog::ext_of(path).as_str(), "gif" | "webp") {
        f.frames = animation(&bytes, catalog::ext_of(path) == "gif");
        if !f.frames.is_empty() {
            f.source = format!("{} · animazione di {} fotogrammi", f.source, f.frames.len());
        }
    }
    Ok(f)
}

/// Frames of an animated GIF or WebP, scaled to the screen level (at most 300 frames).
fn animation(bytes: &[u8], gif: bool) -> Vec<(ColorImage, u32)> {
    use image::AnimationDecoder;
    let frames = if gif {
        image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok().map(|d| d.into_frames())
    } else {
        image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok().filter(|d| d.has_animation()).map(|d| d.into_frames())
    };
    let Some(frames) = frames else { return Vec::new() };
    let mut out = Vec::new();
    for f in frames.take(300).flatten() {
        let (num, den) = f.delay().numer_denom_ms();
        let ms = num.checked_div(den).map_or(100, |v| v.max(20));
        let buf = f.into_buffer();
        let (w, h) = (buf.width() as usize, buf.height() as usize);
        let px: Vec<u8> = buf.as_raw().chunks_exact(4).flat_map(|p| {
            let a = u32::from(p[3]);
            [0, 1, 2].map(|c| ((u32::from(p[c]) * a + 128 * (255 - a)) / 255) as u8)
        }).collect();
        let mut rgb = fit(Rgb { w, h, px }, SCREEN_PX);
        to_display(&mut rgb);
        out.push((to_color(&rgb), ms));
    }
    if out.len() < 2 { Vec::new() } else { out }
}

fn finish_full(rgb: Rgb, orientation: u8, source: String, exif: Vec<(String, String)>) -> Result<FullData, String> {
    let size = [rgb.w, rgb.h];
    let long = rgb.w.max(rgb.h) as u32;
    // Each level is resized from the next larger one, never copying the full image.
    let (mut screen_rgb, full_rgb) = if long > SCREEN_PX {
        let full_rgb = fit(rgb, MAX_TEXTURE_PX);
        (fit_ref(&full_rgb, SCREEN_PX), Some(full_rgb))
    } else {
        (rgb, None)
    };
    let small = fit_ref(&screen_rgb, OVERLAY_PX);
    let histogram = histogram(&small);
    let clipping = clipping_overlay(&small);
    let peaking = peaking_overlay(&small);
    drop(small);
    let full = full_rgb.map(|mut f| {
        to_display(&mut f);
        to_color(&f)
    });
    to_display(&mut screen_rgb);
    let mut levels = Vec::new();
    let mut cur = screen_rgb.w.max(screen_rgb.h) as u32 / 2;
    let mut prev: Option<Rgb> = None;
    while cur >= 700 {
        let l = fit_ref(prev.as_ref().unwrap_or(&screen_rgb), cur);
        levels.push(to_color(&l));
        prev = Some(l);
        cur /= 2;
    }
    let screen = to_color(&screen_rgb);
    Ok(FullData { screen, full, frames: Vec::new(), levels, orientation, size, reduced: false, source, exif, histogram, clipping, peaking })
}

/// A readable EXIF value: text fields keep only their first non-empty string (some cameras pad
/// LensModel with empty strings), numbers get their unit.
pub fn exif_text(f: &exif::Field, e: &exif::Exif) -> String {
    if let exif::Value::Ascii(parts) = &f.value {
        let t = parts.iter().map(|p| String::from_utf8_lossy(p).trim_matches(char::from(0)).trim().to_string()).find(|s| !s.is_empty()).unwrap_or_default();
        // EXIF dates are "YYYY:MM:DD HH:MM:SS": show the date part with dashes.
        let b = t.as_bytes();
        if b.len() >= 10 && b[4] == b':' && b[7] == b':' && b[..4].iter().all(u8::is_ascii_digit) {
            return format!("{}-{}-{}", &t[..4], &t[5..7], &t[8..]);
        }
        return t;
    }
    f.display_value().with_unit(e).to_string().trim_matches('"').trim().to_string()
}

/// The handful of EXIF fields a photographer looks at while culling.
pub fn exif_summary(bytes: &[u8], path: &Path) -> Vec<(String, String)> {
    let reader = exif::Reader::new();
    let mut parsed = reader.read_from_container(&mut Cursor::new(bytes)).ok();
    if parsed.is_none() && catalog::is_raw(path) {
        // CR3 / RAF: read the EXIF of the embedded camera JPEG instead.
        if let Some(p) = lucida_raw::embedded_preview(bytes) {
            parsed = reader.read_from_container(&mut Cursor::new(p.jpeg)).ok();
        }
    }
    let Some(e) = parsed else { return Vec::new() };
    let get = |t: exif::Tag| e.get_field(t, exif::In::PRIMARY).map(|f| crate::decode::exif_text(f, &e));
    let mut out = Vec::new();
    let camera = match (get(exif::Tag::Make), get(exif::Tag::Model)) {
        (Some(mk), Some(md)) if md.to_lowercase().starts_with(&mk.to_lowercase()) => Some(md),
        (Some(mk), Some(md)) => Some(format!("{mk} {md}")),
        (a, b) => a.or(b),
    };
    let mut push = |k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            out.push((k.to_string(), v));
        }
    };
    push("Fotocamera", camera);
    push("Obiettivo", get(exif::Tag::LensModel));
    push("Data scatto", get(exif::Tag::DateTimeOriginal));
    push("Tempo", get(exif::Tag::ExposureTime));
    push("Diaframma", get(exif::Tag::FNumber));
    push("ISO", get(exif::Tag::PhotographicSensitivity));
    push("Focale", get(exif::Tag::FocalLength));
    push("Compensazione", get(exif::Tag::ExposureBiasValue));
    out
}

