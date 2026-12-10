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
    pub orientation: u8,
    /// Decoded source size in pixels (before orientation).
    pub size: [usize; 2],
    /// Where the pixels came from, e.g. "Anteprima incorporata 1920×1280".
    pub source: String,
    pub exif: Vec<(String, String)>,
}

fn decode_jpeg(b: &[u8]) -> Result<Rgb, String> {
    let opts = DecoderOptions::default()
        .set_strict_mode(false)
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(65535)
        .set_max_height(65535);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(b), opts);
    let px = d.decode().map_err(|e| format!("JPEG: {e:?}"))?;
    let info = d.info().ok_or("JPEG: no header")?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    if px.len() < w * h * 3 {
        return Err("JPEG: short output".into());
    }
    Ok(Rgb { w, h, px })
}

fn decode_other(b: &[u8]) -> Result<Rgb, String> {
    let img = image::load_from_memory(b).map_err(|e| e.to_string())?.to_rgb8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Ok(Rgb { w, h, px: img.into_raw() })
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

fn to_color(rgb: &Rgb) -> ColorImage {
    ColorImage::from_rgb([rgb.w, rgb.h], &rgb.px)
}

fn exif_orientation(bytes: &[u8]) -> Option<u8> {
    let e = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()?;
    let f = e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?;
    f.value.get_uint(0).map(|v| v as u8)
}

/// Source pixels plus orientation and a human description of the source.
fn load_source(path: &Path, bytes: &[u8], want: u32) -> Result<(Rgb, u8, String), String> {
    if catalog::is_raw(path) {
        let previews = lucida_raw::embedded_previews(bytes);
        if previews.is_empty() {
            return Err("Nessuna anteprima incorporata in questo RAW".into());
        }
        // Smallest preview that still covers the requested size, else the largest one.
        let pick = previews
            .iter()
            .filter(|p| p.width.max(p.height) >= want)
            .min_by_key(|p| u64::from(p.width) * u64::from(p.height))
            .or_else(|| previews.iter().max_by_key(|p| u64::from(p.width) * u64::from(p.height)))
            .expect("non-empty");
        let orientation = lucida_raw::orientation(bytes).map(|o| o as u8).unwrap_or(1);
        let rgb = decode_jpeg(pick.jpeg)?;
        let desc = format!("Anteprima incorporata {}×{}", rgb.w, rgb.h);
        Ok((rgb, orientation, desc))
    } else if catalog::is_jpeg(path) {
        let rgb = decode_jpeg(bytes)?;
        let desc = format!("JPEG {}×{}", rgb.w, rgb.h);
        Ok((rgb, exif_orientation(bytes).unwrap_or(1), desc))
    } else {
        let rgb = decode_other(bytes)?;
        let desc = format!("{} {}×{}", catalog::ext_of(path).to_uppercase(), rgb.w, rgb.h);
        Ok((rgb, exif_orientation(bytes).unwrap_or(1), desc))
    }
}

pub fn thumb(path: &Path) -> Result<ThumbData, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rgb, orientation, _) = load_source(path, &bytes, THUMB_PX)?;
    let small = fit(rgb, THUMB_PX);
    if small.w == 0 {
        return Err("resize failed".into());
    }
    Ok(ThumbData { image: to_color(&small), orientation })
}

pub fn full(path: &Path) -> Result<FullData, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rgb, orientation, source) = load_source(path, &bytes, u32::MAX)?;
    let size = [rgb.w, rgb.h];
    let exif = exif_summary(&bytes, path);
    let long = rgb.w.max(rgb.h) as u32;
    let (screen, full) = if long > SCREEN_PX {
        let full_rgb = fit(rgb, MAX_TEXTURE_PX);
        let screen_rgb = fit(Rgb { w: full_rgb.w, h: full_rgb.h, px: full_rgb.px.clone() }, SCREEN_PX);
        (to_color(&screen_rgb), Some(to_color(&full_rgb)))
    } else {
        (to_color(&rgb), None)
    };
    Ok(FullData { screen, full, orientation, size, source, exif })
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
    let get = |t: exif::Tag| e.get_field(t, exif::In::PRIMARY).map(|f| f.display_value().with_unit(&e).to_string().trim_matches('"').trim().to_string());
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
