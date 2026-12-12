//! Output: export (resize, sharpen, watermark, metadata), contact sheets and print layouts as PDF
//! (written by a minimal PDF generator, no dependencies), static web galleries.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use serde::{Deserialize, Serialize};

use crate::catalog::{self, Item};
use crate::decode::{self, Rgb};
use crate::{ingest, jpegmeta, vars, xmp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Jpeg,
    Png,
    Tiff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetaMode {
    All,
    Copyright,
    None,
}

/// Named export settings (presets).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportPreset {
    pub name: String,
    pub opts: ExportOptions,
}

/// Where exports go ("Save to").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Location {
    /// Chosen when the export starts.
    #[default]
    Ask,
    /// Next to each original.
    Original,
    Folder(PathBuf),
}

/// What to do when a file with the same name is already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Conflict {
    #[default]
    Unique,
    Overwrite,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ResizeMode {
    #[default]
    None,
    Percent,
    /// Fit inside width × height.
    Fit,
    LongSide,
    ShortSide,
    Width,
    Height,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Unit {
    #[default]
    Px,
    Cm,
    In,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Resample {
    /// Bicubic (smooth gradients): Catmull-Rom.
    Bicubic,
    /// Bicubic sharper (reduction): Lanczos-3.
    #[default]
    BicubicSharper,
    /// Bicubic smoother (enlargement): Mitchell.
    BicubicSmoother,
    Bilinear,
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resize {
    pub mode: ResizeMode,
    pub percent: f32,
    /// Width (or the single dimension for long side, short side, width, height) in `unit`.
    pub w: f32,
    pub h: f32,
    pub unit: Unit,
    pub ppi: u32,
    pub no_enlarge: bool,
    pub method: Resample,
}

impl Default for Resize {
    fn default() -> Self {
        Resize { mode: ResizeMode::LongSide, percent: 50.0, w: 2048.0, h: 2048.0, unit: Unit::Px, ppi: 300, no_enlarge: true, method: Resample::BicubicSharper }
    }
}

impl Resize {
    fn px(&self, v: f32) -> f64 {
        let v = f64::from(v.max(0.0));
        match self.unit {
            Unit::Px => v,
            Unit::In => v * f64::from(self.ppi),
            Unit::Cm => v / 2.54 * f64::from(self.ppi),
        }
    }

    /// The output size for a `w`×`h` image.
    pub fn target(&self, w: usize, h: usize) -> (usize, usize) {
        if w == 0 || h == 0 {
            return (w, h);
        }
        let (fw, fh) = (w as f64, h as f64);
        let scale = match self.mode {
            ResizeMode::None => 1.0,
            ResizeMode::Percent => f64::from(self.percent.max(0.1)) / 100.0,
            ResizeMode::Fit => (self.px(self.w) / fw).min(self.px(self.h) / fh),
            ResizeMode::LongSide => self.px(self.w) / fw.max(fh),
            ResizeMode::ShortSide => self.px(self.w) / fw.min(fh),
            ResizeMode::Width => self.px(self.w) / fw,
            ResizeMode::Height => self.px(self.w) / fh,
        };
        let scale = if self.no_enlarge { scale.min(1.0) } else { scale };
        if scale.is_nan() || scale <= 0.0 || (scale - 1.0).abs() < 1e-9 {
            return (w, h);
        }
        (((fw * scale).round() as usize).max(1), ((fh * scale).round() as usize).max(1))
    }
}

/// Resamples to exactly `nw`×`nh`.
pub fn resample(src: Rgb, nw: usize, nh: usize, method: Resample) -> Rgb {
    use fast_image_resize as fr;
    if (src.w, src.h) == (nw, nh) || src.w == 0 || src.h == 0 {
        return src;
    }
    let (w, h) = (src.w as u32, src.h as u32);
    let Ok(from) = fr::images::Image::from_vec_u8(w, h, src.px, fr::PixelType::U8x3) else {
        return Rgb { w: 0, h: 0, px: Vec::new() };
    };
    let mut to = fr::images::Image::new(nw as u32, nh as u32, fr::PixelType::U8x3);
    let alg = match method {
        Resample::Bicubic => fr::ResizeAlg::Convolution(fr::FilterType::CatmullRom),
        Resample::BicubicSharper => fr::ResizeAlg::Convolution(fr::FilterType::Lanczos3),
        Resample::BicubicSmoother => fr::ResizeAlg::Convolution(fr::FilterType::Mitchell),
        Resample::Bilinear => fr::ResizeAlg::Convolution(fr::FilterType::Bilinear),
        Resample::Nearest => fr::ResizeAlg::Nearest,
    };
    if fr::Resizer::new().resize(&from, &mut to, Some(&fr::ResizeOptions::new().resize_alg(alg))).is_err() {
        return Rgb { w: 0, h: 0, px: Vec::new() };
    }
    Rgb { w: nw, h: nh, px: to.into_vec() }
}

/// JPEG quality on the 0–12 scale common in photo software ↔ encoder quality 1–100.
pub fn quality_from_12(q: u8) -> u8 {
    (30 + u32::from(q.min(12)) * 70 / 12) as u8
}

pub fn quality_to_12(q: u8) -> u8 {
    ((f32::from(q.clamp(30, 100)) - 30.0) * 12.0 / 70.0).round() as u8
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub format: Format,
    pub quality: u8,
    /// Longest side in pixels; 0 keeps the original size.
    pub long_side: u32,
    /// Unsharp mask amount (0 = off, 0.5 = moderate).
    pub sharpen: f32,
    pub meta: MetaMode,
    /// File name template without extension; empty keeps the original name.
    pub rename: String,
    pub watermark: String,
    /// Develop RAW files from the sensor data instead of using their preview.
    pub develop_raw: bool,
    pub location: Location,
    /// Subfolder created inside the destination; empty = none.
    pub subfolder: String,
    pub conflict: Conflict,
    /// Size settings; `None` means "long side = `long_side` px" (also settings saved before these existed).
    pub resize: Option<Resize>,
    pub remove_location: bool,
    /// Metadata template (by name) applied to the exported copies.
    pub template: String,
    pub template_replace: bool,
    /// Keywords added to every copy, separated by ";".
    pub keywords: String,
    /// The template's operations, looked up by the caller before exporting.
    #[serde(skip)]
    pub template_edits: Vec<crate::iptc::Edit>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: Format::Jpeg,
            quality: 90,
            long_side: 2048,
            sharpen: 0.3,
            meta: MetaMode::All,
            rename: String::new(),
            watermark: String::new(),
            develop_raw: false,
            location: Location::Ask,
            subfolder: String::new(),
            conflict: Conflict::Unique,
            resize: None,
            remove_location: false,
            template: String::new(),
            template_replace: false,
            keywords: String::new(),
            template_edits: Vec::new(),
        }
    }
}

impl ExportOptions {
    pub fn resize(&self) -> Resize {
        self.resize.unwrap_or(if self.long_side > 0 { Resize { w: self.long_side as f32, ..Resize::default() } } else { Resize { mode: ResizeMode::None, ..Resize::default() } })
    }

    /// The folder an item's export goes to (`None` for `Location::Ask`: the caller asks first).
    pub fn dest_for(&self, item: &Item, asked: Option<&Path>) -> Option<PathBuf> {
        let base = match &self.location {
            Location::Ask => asked?.to_path_buf(),
            Location::Original => item.dir.clone(),
            Location::Folder(f) => f.clone(),
        };
        let sub = ingest::sanitize(self.subfolder.trim());
        Some(if sub.is_empty() { base } else { base.join(sub) })
    }

    /// The edits applied to the exported XMP: template, then extra keywords.
    fn meta_edits(&self) -> Vec<crate::iptc::Edit> {
        use crate::iptc::{Edit, Mode};
        let mut out: Vec<Edit> = self.template_edits.iter().filter(|e| !e.text.trim().is_empty()).map(|e| Edit { mode: if self.template_replace { Mode::Replace } else { e.mode }, ..e.clone() }).collect();
        let kw: Vec<&str> = self.keywords.split(';').map(str::trim).filter(|k| !k.is_empty()).collect();
        if !kw.is_empty() {
            out.push(Edit { field: "keywords".into(), mode: Mode::Append, text: kw.join(", ") });
        }
        out
    }
}

/// `lucida convert --to jpg|png|tif [--quality 0-12] [--long-side PX] [--out DIR] PATH…`:
/// files are converted whatever they are; for folders, the HEIC/HEIF files they contain.
/// Copies go next to the originals (or into `--out`); names already taken get "_1", "_2"…
pub fn convert_cli(args: &[String]) -> Result<String, String> {
    let usage = tx!("lucida convert --to jpg|png|tif [--quality 0-12] [--long-side PX] [--out CARTELLA] FILE|CARTELLA…", "lucida convert --to jpg|png|tif [--quality 0-12] [--long-side PX] [--out FOLDER] FILE|FOLDER…");
    let mut o = builtin_presets().remove(0).opts;
    let mut paths = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| tf!("{a}: valore mancante\n{usage}", "{a}: missing value\n{usage}"));
        match a.as_str() {
            "--to" => {
                o.format = match val()?.to_ascii_lowercase().as_str() {
                    "jpg" | "jpeg" => Format::Jpeg,
                    "png" => Format::Png,
                    "tif" | "tiff" => Format::Tiff,
                    other => return Err(tf!("formato sconosciuto: {other}\n{usage}", "unknown format: {other}\n{usage}")),
                }
            }
            "--quality" => o.quality = quality_from_12(val()?.parse().map_err(|_| usage.to_string())?),
            "--long-side" => o.resize = Some(Resize { mode: ResizeMode::LongSide, w: val()?.parse().map_err(|_| usage.to_string())?, ..Resize::default() }),
            "--out" => o.location = Location::Folder(PathBuf::from(val()?)),
            s if s.starts_with('-') => return Err(usage.to_string()),
            p => paths.push(PathBuf::from(p)),
        }
    }
    let mut files = Vec::new();
    for p in &paths {
        if p.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(p).map_err(|e| format!("{}: {e}", p.display()))?.flatten().map(|e| e.path()).filter(|f| decode::is_heif(f)).collect();
            inside.sort();
            files.extend(inside);
        } else if p.is_file() {
            files.push(p.clone());
        } else {
            return Err(tf!("{}: non trovato", "{}: not found", p.display()));
        }
    }
    if files.is_empty() {
        return Err(tf!("nessun file da convertire\n{usage}", "nothing to convert\n{usage}"));
    }
    // One item per file (a HEIC and a JPEG with the same name are separate photos here).
    let items: Vec<Item> = files.into_iter().flat_map(|f| catalog::group([f])).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new((0usize, Vec::<String>::new()));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    let Some(dest) = o.dest_for(item, None) else { break };
                    let r = export_one(item, i + 1, &dest, &o);
                    let mut d = done.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    match r {
                        Ok(Some(p)) => {
                            d.0 += 1;
                            println!("{} → {}", item.display().display(), p.display());
                        }
                        Ok(None) => {}
                        Err(e) => d.1.push(format!("{}: {e}", item.display().display())),
                    }
                }
            });
        }
    });
    let (n, errors) = done.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    if errors.is_empty() {
        Ok(tf!("Convertiti: {n}", "Converted: {n}"))
    } else {
        Err(tf!("Convertiti: {n}, errori: {}\n{}", "Converted: {n}, errors: {}\n{}", errors.len(), errors.join("\n")))
    }
}

/// Built-in presets offered next to the user's.
pub fn builtin_presets() -> Vec<ExportPreset> {
    vec![ExportPreset {
        name: "HEIC → JPEG".into(),
        opts: ExportOptions { quality: quality_from_12(11), sharpen: 0.0, resize: Some(Resize { mode: ResizeMode::None, ..Resize::default() }), location: Location::Original, ..ExportOptions::default() },
    }]
}

/// Applies an EXIF orientation to the pixels.
pub fn orient(src: Rgb, o: u8) -> Rgb {
    if o <= 1 || o > 8 {
        return src;
    }
    let (w, h) = (src.w, src.h);
    let swap = o >= 5;
    let (nw, nh) = if swap { (h, w) } else { (w, h) };
    let mut px = vec![0u8; w * h * 3];
    for y in 0..nh {
        for x in 0..nw {
            // Source pixel shown at display position (x, y).
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            let s = (sy * w + sx) * 3;
            let d = (y * nw + x) * 3;
            px[d..d + 3].copy_from_slice(&src.px[s..s + 3]);
        }
    }
    Rgb { w: nw, h: nh, px }
}

/// Unsharp mask with a 3×3 box blur.
pub fn sharpen(img: &mut Rgb, amount: f32) {
    if amount <= 0.0 || img.w < 3 || img.h < 3 {
        return;
    }
    let (w, h) = (img.w, img.h);
    let src = img.px.clone();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            for c in 0..3 {
                let mut s = 0u32;
                for dy in 0..3 {
                    for dx in 0..3 {
                        s += u32::from(src[((y + dy - 1) * w + (x + dx - 1)) * 3 + c]);
                    }
                }
                let o = f32::from(src[(y * w + x) * 3 + c]);
                let v = o + amount * (o - s as f32 / 9.0);
                img.px[(y * w + x) * 3 + c] = v.clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Draws `text` in the bottom-right corner, white with a soft shadow.
pub fn watermark(img: &mut Rgb, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let Ok(font) = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT) else { return };
    let size = (img.w.min(img.h) as f32 / 28.0).max(12.0);
    let sf = font.as_scaled(PxScale::from(size));
    let width: f32 = text.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum();
    let margin = size;
    let mut x = img.w as f32 - width - margin;
    let baseline = img.h as f32 - margin;
    for c in text.chars() {
        let gid = sf.glyph_id(c);
        let glyph = gid.with_scale_and_position(size, ab_glyph::point(x, baseline));
        x += sf.h_advance(gid);
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let b = outline.px_bounds();
        outline.draw(|gx, gy, cov| {
            for (off, val, alpha) in [(2i64, 0.0f32, 0.45f32), (0, 255.0, 0.85)] {
                let px = b.min.x as i64 + i64::from(gx) + off;
                let py = b.min.y as i64 + i64::from(gy) + off;
                if px < 0 || py < 0 || px >= img.w as i64 || py >= img.h as i64 {
                    continue;
                }
                let i = (py as usize * img.w + px as usize) * 3;
                let a = cov * alpha;
                for ch in 0..3 {
                    let o = f32::from(img.px[i + ch]);
                    img.px[i + ch] = (o + (val - o) * a) as u8;
                }
            }
        });
    }
}

/// XMP to embed: all of the source's, only rights/creator, or nothing; then the template and
/// extra keywords.
fn export_xmp(item: &Item, mode: MetaMode, edits: &[crate::iptc::Edit]) -> Option<String> {
    if mode == MetaMode::None && edits.is_empty() {
        return None;
    }
    let x = base_xmp(item, mode)?;
    if edits.is_empty() { Some(x) } else { crate::iptc::apply_edits(x, edits).ok() }
}

fn base_xmp(item: &Item, mode: MetaMode) -> Option<String> {
    if mode == MetaMode::None {
        return Some(xmp::empty_xmpmeta());
    }
    let all = crate::iptc::read_all(item);
    let mut x = xmp::empty_xmpmeta();
    let keep: Vec<&str> = match mode {
        MetaMode::All => crate::iptc::FIELDS.iter().map(|f| f.id).chain(["keywords", "hier_keywords"]).collect(),
        _ => vec!["creator", "rights", "usage_terms", "web_statement", "credit"],
    };
    for id in keep {
        if let (Some(f), Some(v)) = (crate::iptc::field(id), all.get(id)) {
            x = xmp::set_value(&x, f.prop, Some(v)).ok()?;
        }
    }
    if mode == MetaMode::All {
        let m = crate::meta::read_item(item);
        if m.rating != 0 {
            x = xmp::set(&x, xmp::RATING, Some(&m.rating.to_string())).ok()?;
        }
        if let Some(l) = m.label {
            x = xmp::set(&x, xmp::LABEL, Some(l.xmp_name())).ok()?;
        }
    }
    Some(x)
}

/// The source's EXIF segment payload (from the JPEG, or the RAW's embedded preview).
fn source_exif(item: &Item) -> Option<Vec<u8>> {
    if let Some(o) = item.other.as_deref().filter(|p| crate::decode::is_heif(p)) {
        // HEIC: the Exif item becomes a JPEG APP1 segment.
        let tiff = crate::decode::heif_exif(&std::fs::read(o).ok()?)?;
        let tiff = tiff.strip_prefix(b"Exif\0\0").unwrap_or(&tiff);
        let mut seg = vec![0xFF, 0xE1];
        seg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        seg.extend_from_slice(b"Exif\0\0");
        seg.extend_from_slice(tiff);
        return (tiff.len() + 8 <= 65535).then_some(seg);
    }
    let bytes = std::fs::read(item.jpeg.as_deref().or(item.raw.as_deref())?).ok()?;
    let jpeg: &[u8] = if catalog::is_raw(item.display()) && item.jpeg.is_none() { lucida_raw::embedded_preview(&bytes)?.jpeg } else { &bytes };
    let (segs, _) = jpegmeta::segments(jpeg).ok()?;
    let s = segs.iter().find(|s| s.marker == 0xE1 && jpeg[s.payload.clone()].starts_with(b"Exif\0\0"))?;
    Some(jpeg[s.range.clone()].to_vec())
}

pub fn export_item(item: &Item, seq: usize, dest: &Path, o: &ExportOptions) -> Result<PathBuf, String> {
    let ext = format_ext(o.format);
    export_one(item, seq, dest, o).map(|r| r.unwrap_or_else(|| dest.join(format!("{}.{ext}", item.stem))))
}

fn format_ext(f: Format) -> &'static str {
    match f {
        Format::Jpeg => "jpg",
        Format::Png => "png",
        Format::Tiff => "tif",
    }
}

/// Exports one photo into `dest`; `Ok(None)` when it was skipped because the name was taken.
pub fn export_one(item: &Item, seq: usize, dest: &Path, o: &ExportOptions) -> Result<Option<PathBuf>, String> {
    let ctx = vars::Context::for_item(item, seq);
    let stem = if o.rename.trim().is_empty() { item.stem.clone() } else { ingest::sanitize(&vars::expand(&o.rename, &ctx)) };
    let ext = format_ext(o.format);
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let stem = match o.conflict {
        Conflict::Unique => crate::fileops::free_stem(dest, &stem, &[ext.to_string(), "xmp".into()], &[]),
        Conflict::Overwrite => stem,
        Conflict::Skip if dest.join(format!("{stem}.{ext}")).exists() => return Ok(None),
        Conflict::Skip => stem,
    };
    let out_path = dest.join(format!("{stem}.{ext}"));
    // Never overwrite the source itself (e.g. JPEG → JPEG next to the original).
    if item.files().iter().any(|f| rename_same(f, &out_path)) {
        return Err(tx!("la copia sovrascriverebbe l'originale", "the copy would overwrite the original").into());
    }
    let src_path = if o.develop_raw { item.raw.as_deref().unwrap_or(item.display()) } else { item.display() };
    let (rgb, orientation) = if o.develop_raw && item.raw.is_some() {
        let bytes = std::fs::read(src_path).map_err(|e| e.to_string())?;
        let (rgb, o, _) = decode::develop_file(src_path, &bytes, u32::MAX)?;
        (rgb, o)
    } else {
        decode::source_rgb(src_path)?
    };
    let user_o = crate::meta::read_item(item).orientation.unwrap_or(orientation);
    let mut img = orient(rgb, user_o);
    let r = o.resize();
    let (nw, nh) = r.target(img.w, img.h);
    img = resample(img, nw, nh, r.method);
    if img.w == 0 {
        return Err(tx!("ridimensionamento fallito", "resize failed").into());
    }
    sharpen(&mut img, o.sharpen);
    watermark(&mut img, &vars::expand(&o.watermark, &ctx));
    let edits = o.meta_edits();
    let ppi = u16::try_from(r.ppi.clamp(1, 65535)).unwrap_or(300);
    let bytes = match o.format {
        Format::Jpeg => {
            let mut buf = Vec::new();
            let mut enc = jpeg_encoder::Encoder::new(&mut buf, o.quality.clamp(1, 100));
            enc.set_density(jpeg_encoder::PixelDensity { density: (ppi, ppi), unit: jpeg_encoder::PixelDensityUnit::Inches });
            enc.encode(&img.px, img.w as u16, img.h as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
            if o.meta == MetaMode::All
                && let Some(exif) = source_exif(item)
            {
                // Insert the camera EXIF after SOI; pixels are already upright.
                let mut with = buf[..2].to_vec();
                with.extend_from_slice(&exif);
                with.extend_from_slice(&buf[2..]);
                buf = jpegmeta::patch_exif_orientation(&with, 1).unwrap_or(with);
                buf = jpegmeta::patch_exif_resolution(&buf, u32::from(ppi)).unwrap_or(buf);
                if o.remove_location {
                    buf = jpegmeta::strip_exif_gps(&buf).unwrap_or(buf);
                }
            }
            if let Some(x) = export_xmp(item, o.meta, &edits) {
                buf = jpegmeta::replace_xmp(&buf, &xmp::wrap_packet(&x, 0))?;
            }
            buf
        }
        Format::Png | Format::Tiff => {
            let im = image::RgbImage::from_raw(img.w as u32, img.h as u32, img.px).ok_or(tx!("immagine non valida", "invalid image"))?;
            let mut cur = std::io::Cursor::new(Vec::new());
            let f = if o.format == Format::Png { image::ImageFormat::Png } else { image::ImageFormat::Tiff };
            im.write_to(&mut cur, f).map_err(|e| e.to_string())?;
            if let Some(x) = export_xmp(item, o.meta, &edits) {
                // PNG/TIFF: metadata goes into a sidecar next to the export.
                let _ = std::fs::write(dest.join(format!("{stem}.xmp")), xmp::wrap_packet(&x, 0));
            }
            cur.into_inner()
        }
    };
    crate::writer::atomic_write(&out_path, &bytes)?;
    Ok(Some(out_path))
}

fn rename_same(a: &Path, b: &Path) -> bool {
    a == b || (b.exists() && std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok())
}

// ----- PDF -------------------------------------------------------------------------------------

/// A tiny PDF writer: pages with JPEG images and Helvetica text (WinAnsi), nothing else.
pub struct Pdf {
    objects: Vec<Vec<u8>>,
    pages: Vec<usize>,
    font: usize,
}

pub struct Page {
    content: String,
    images: Vec<(String, usize)>,
}

fn win_ansi(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let b = match c {
            '(' | ')' | '\\' => {
                out.push(b'\\');
                c as u8
            }
            c if (c as u32) < 128 => c as u8,
            'à' => 0xE0,
            'á' => 0xE1,
            'è' => 0xE8,
            'é' => 0xE9,
            'ì' => 0xEC,
            'ò' => 0xF2,
            'ù' => 0xF9,
            'À' => 0xC0,
            'È' => 0xC8,
            'É' => 0xC9,
            '’' => b'\'',
            '…' => 0x85,
            '©' => 0xA9,
            '°' => 0xB0,
            _ => b'?',
        };
        out.push(b);
    }
    out
}

impl Pdf {
    pub fn new() -> Self {
        let mut p = Pdf { objects: Vec::new(), pages: Vec::new(), font: 0 };
        p.font = p.add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
        p
    }

    fn add(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        self.objects.len()
    }

    /// Adds a JPEG image; returns its object number.
    pub fn image(&mut self, jpeg: &[u8], w: usize, h: usize) -> usize {
        let mut o = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).into_bytes();
        o.extend_from_slice(jpeg);
        o.extend_from_slice(b"\nendstream");
        self.add(o)
    }

    pub fn page(&mut self, page: Page, width: f32, height: f32) {
        let mut content = Vec::new();
        content.extend_from_slice(page.content.as_bytes());
        let stream = {
            let mut s = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            s.extend_from_slice(&content);
            s.extend_from_slice(b"\nendstream");
            s
        };
        let c = self.add(stream);
        let xobjs: String = page.images.iter().map(|(n, o)| format!("/{n} {o} 0 R ")).collect();
        let body = format!("<< /Type /Page /Parent PAGES 0 R /MediaBox [0 0 {width} {height}] /Contents {c} 0 R /Resources << /Font << /F1 {} 0 R >> /XObject << {xobjs}>> >> >>", self.font);
        let p = self.add(body.into_bytes());
        self.pages.push(p);
    }

    pub fn finish(mut self) -> Vec<u8> {
        let kids: String = self.pages.iter().map(|p| format!("{p} 0 R ")).collect();
        let pages_no = self.objects.len() + 1;
        let pages = format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", self.pages.len());
        for &p in &self.pages {
            let s = String::from_utf8_lossy(&self.objects[p - 1]).replace("PAGES 0 R", &format!("{pages_no} 0 R"));
            self.objects[p - 1] = s.into_bytes();
        }
        self.add(pages.into_bytes());
        let catalog = self.add(format!("<< /Type /Catalog /Pages {pages_no} 0 R >>").into_bytes());
        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", self.objects.len() + 1);
        for off in offsets {
            let _ = writeln!(x, "{off:010} 00000 n ");
        }
        let _ = write!(x, "trailer\n<< /Size {} /Root {catalog} 0 R >>\nstartxref\n{xref}\n%%EOF\n", self.objects.len() + 1);
        out.extend_from_slice(x.as_bytes());
        out
    }
}

impl Page {
    pub fn new() -> Self {
        Page { content: String::new(), images: Vec::new() }
    }

    pub fn draw_image(&mut self, obj: usize, x: f32, y: f32, w: f32, h: f32) {
        let name = format!("Im{}", self.images.len() + 1);
        let _ = writeln!(self.content, "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /{name} Do Q");
        self.images.push((name, obj));
    }

    pub fn text(&mut self, x: f32, y: f32, size: f32, s: &str) {
        let bytes = win_ansi(s);
        let mut lit = String::new();
        for b in bytes {
            if b < 128 {
                lit.push(b as char);
            } else {
                let _ = write!(lit, "\\{b:03o}");
            }
        }
        let _ = writeln!(self.content, "BT /F1 {size:.1} Tf {x:.2} {y:.2} Td ({lit}) Tj ET");
    }
}

fn jpeg_of(rgb: &Rgb, q: u8) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    jpeg_encoder::Encoder::new(&mut buf, q).encode(&rgb.px, rgb.w as u16, rgb.h as u16, jpeg_encoder::ColorType::Rgb).ok()?;
    Some(buf)
}

fn upright(item: &Item, max: u32) -> Option<Rgb> {
    let (rgb, o) = decode::source_rgb(item.display()).ok()?;
    let o = crate::meta::read_item(item).orientation.unwrap_or(o);
    Some(decode::fit(orient(rgb, o), max))
}

/// A4 contact sheet: `cols`×`rows` cells per page, caption from a variables template.
pub fn contact_sheet(items: &[Item], cols: usize, rows: usize, title: &str, caption: &str, mut progress: impl FnMut(usize)) -> Vec<u8> {
    let (pw, ph) = (595.0f32, 842.0f32);
    let margin = 28.0;
    let header = if title.is_empty() { 0.0 } else { 24.0 };
    let cell_w = (pw - 2.0 * margin) / cols as f32;
    let cell_h = (ph - 2.0 * margin - header) / rows as f32;
    let mut pdf = Pdf::new();
    for (pn, chunk) in items.chunks(cols * rows).enumerate() {
        let mut page = Page::new();
        if !title.is_empty() {
            page.text(margin, ph - margin - 14.0, 14.0, title);
        }
        page.text(pw - margin - 40.0, margin / 2.0, 8.0, &format!("{}", pn + 1));
        for (i, it) in chunk.iter().enumerate() {
            progress(pn * cols * rows + i + 1);
            let (c, r) = (i % cols, i / cols);
            let x0 = margin + c as f32 * cell_w;
            let y_top = ph - margin - header - r as f32 * cell_h;
            let img_box_h = cell_h - 22.0;
            if let Some(rgb) = upright(it, 900)
                && let Some(j) = jpeg_of(&rgb, 82)
            {
                let o = pdf.image(&j, rgb.w, rgb.h);
                let s = ((cell_w - 8.0) / rgb.w as f32).min((img_box_h - 4.0) / rgb.h as f32);
                let (w, h) = (rgb.w as f32 * s, rgb.h as f32 * s);
                page.draw_image(o, x0 + (cell_w - w) / 2.0, y_top - 2.0 - (img_box_h - h) / 2.0 - h, w, h);
            }
            let ctx = vars::Context::for_item(it, pn * cols * rows + i + 1);
            let text: String = vars::expand(caption, &ctx).chars().take((cell_w / 4.2) as usize).collect();
            page.text(x0 + 4.0, y_top - cell_h + 8.0, 7.5, &text);
        }
        pdf.page(page, pw, ph);
    }
    pdf.finish()
}

/// One photo per A4 page, fitted, with an optional caption: the print layout.
pub fn print_pages(items: &[Item], caption: &str) -> Vec<u8> {
    let (pw, ph) = (595.0f32, 842.0f32);
    let mut pdf = Pdf::new();
    for (n, it) in items.iter().enumerate() {
        let mut page = Page::new();
        if let Some(rgb) = upright(it, 3000)
            && let Some(j) = jpeg_of(&rgb, 92)
        {
            let o = pdf.image(&j, rgb.w, rgb.h);
            let s = ((pw - 56.0) / rgb.w as f32).min((ph - 100.0) / rgb.h as f32);
            let (w, h) = (rgb.w as f32 * s, rgb.h as f32 * s);
            page.draw_image(o, (pw - w) / 2.0, (ph - h) / 2.0 + 12.0, w, h);
        }
        if !caption.is_empty() {
            page.text(28.0, 30.0, 9.0, &vars::expand(caption, &vars::Context::for_item(it, n + 1)));
        }
        pdf.page(page, pw, ph);
    }
    pdf.finish()
}

/// Static web gallery: `index.html` + `img/` (large) + `thumb/` (small).
pub fn web_gallery(items: &[Item], dest: &Path, title: &str, mut progress: impl FnMut(usize)) -> Result<PathBuf, String> {
    let large = ExportOptions { long_side: 2048, quality: 86, meta: MetaMode::Copyright, ..Default::default() };
    let small = ExportOptions { long_side: 480, quality: 80, sharpen: 0.4, meta: MetaMode::None, ..Default::default() };
    let mut cells = String::new();
    for (i, it) in items.iter().enumerate() {
        progress(i + 1);
        let big = export_item(it, i + 1, &dest.join("img"), &large)?;
        let th = export_item(it, i + 1, &dest.join("thumb"), &small)?;
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let cap = crate::iptc::read_all(it).get("title").map(crate::iptc::to_text).unwrap_or_default();
        let _ = writeln!(cells, "<a href=\"img/{}\" data-cap=\"{}\"><img loading=\"lazy\" src=\"thumb/{}\" alt=\"\"></a>", name(&big), html(&cap), name(&th));
    }
    let page = format!(
        "<!doctype html><html lang=\"it\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{t}</title>\
<style>body{{margin:0;background:#1e2534;color:#e4e9f2;font:15px system-ui,sans-serif}}h1{{font-weight:500;margin:24px}}\
.g{{display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:8px;padding:0 16px 24px}}.g img{{width:100%;aspect-ratio:3/2;object-fit:cover;border-radius:6px;display:block}}\
#lb{{position:fixed;inset:0;background:rgba(0,0,0,.92);display:none;align-items:center;justify-content:center;flex-direction:column}}#lb img{{max-width:94vw;max-height:86vh}}#lb p{{margin:12px}}</style></head>\
<body><h1>{t}</h1><div class=\"g\">\n{cells}</div><div id=\"lb\"><img id=\"lbi\" alt=\"\"><p id=\"lbc\"></p></div>\
<script>const a=[...document.querySelectorAll('.g a')];let i=0;const lb=document.getElementById('lb');function show(n){{i=(n+a.length)%a.length;document.getElementById('lbi').src=a[i].href;document.getElementById('lbc').textContent=a[i].dataset.cap;lb.style.display='flex'}}\
a.forEach((x,n)=>x.onclick=e=>{{e.preventDefault();show(n)}});lb.onclick=()=>lb.style.display='none';document.onkeydown=e=>{{if(lb.style.display!=='flex')return;if(e.key==='ArrowRight')show(i+1);if(e.key==='ArrowLeft')show(i-1);if(e.key==='Escape')lb.style.display='none'}}</script></body></html>",
        t = html(title)
    );
    let index = dest.join("index.html");
    std::fs::write(&index, page).map_err(|e| e.to_string())?;
    Ok(index)
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(dir: &Path, name: &str) -> Item {
        let img = image::RgbImage::from_fn(600, 400, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        img.save(dir.join(name)).unwrap();
        catalog::scan(dir).unwrap().items.into_iter().find(|i| i.name == name).unwrap()
    }

    #[test]
    fn resize_targets() {
        let r = |mode, w: f32, h: f32, unit, no_enlarge| Resize { mode, w, h, unit, ppi: 300, no_enlarge, percent: 25.0, ..Resize::default() };
        assert_eq!(r(ResizeMode::LongSide, 2048.0, 0.0, Unit::Px, true).target(6000, 4000), (2048, 1365));
        assert_eq!(r(ResizeMode::ShortSide, 1000.0, 0.0, Unit::Px, true).target(6000, 4000), (1500, 1000));
        assert_eq!(r(ResizeMode::Fit, 1000.0, 1000.0, Unit::Px, true).target(4000, 6000), (667, 1000));
        assert_eq!(r(ResizeMode::Width, 600.0, 0.0, Unit::Px, true).target(6000, 4000), (600, 400));
        assert_eq!(r(ResizeMode::Height, 600.0, 0.0, Unit::Px, true).target(6000, 4000), (900, 600));
        assert_eq!(r(ResizeMode::Percent, 0.0, 0.0, Unit::Px, true).target(6000, 4000), (1500, 1000));
        assert_eq!(r(ResizeMode::LongSide, 10.0, 0.0, Unit::In, true).target(6000, 4000), (3000, 2000));
        assert_eq!(r(ResizeMode::LongSide, 8000.0, 0.0, Unit::Px, true).target(6000, 4000), (6000, 4000), "no enlarging");
        assert_eq!(r(ResizeMode::LongSide, 8000.0, 0.0, Unit::Px, false).target(6000, 4000), (8000, 5333));
        assert_eq!(quality_from_12(12), 100);
        assert_eq!(quality_to_12(quality_from_12(8)), 8);
        assert_eq!(ExportOptions { long_side: 0, ..Default::default() }.resize().target(10, 10), (10, 10));
    }

    #[test]
    fn orientation_of_pixels() {
        let src = Rgb { w: 2, h: 1, px: vec![1, 1, 1, 2, 2, 2] };
        let r = orient(Rgb { w: 2, h: 1, px: src.px.clone() }, 6);
        assert_eq!((r.w, r.h, r.px[0], r.px[3]), (1, 2, 1, 2), "90° clockwise: left pixel goes on top");
        let r = orient(src, 8);
        assert_eq!((r.w, r.h, r.px[0]), (1, 2, 2));
    }

    #[test]
    fn exports_with_metadata_and_writes_pdf_and_gallery() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let it = photo(dir.path(), "a.jpg");
        crate::writer::write_with(
            &dir.path().join("a.jpg"),
            &|x| crate::iptc::apply_edits(x, &[crate::iptc::Edit { field: "rights".into(), mode: crate::iptc::Mode::Replace, text: "© Anna".into() }, crate::iptc::Edit { field: "city".into(), mode: crate::iptc::Mode::Replace, text: "Roma".into() }]),
        )
        .unwrap();
        let o = ExportOptions { long_side: 300, meta: MetaMode::Copyright, watermark: "© Anna".into(), rename: "web_{seq:2}".into(), ..Default::default() };
        let p = export_item(&it, 3, out.path(), &o).unwrap();
        assert_eq!(p.file_name().unwrap(), "web_03.jpg");
        let bytes = std::fs::read(&p).unwrap();
        let x = jpegmeta::read_xmp(&bytes).unwrap().to_string();
        assert!(x.contains("© Anna") && !x.contains("Roma"), "copyright only");
        let f = decode::full(&p).unwrap();
        assert_eq!(f.size, [300, 200]);
        let pdf = contact_sheet(std::slice::from_ref(&it), 4, 5, "Provini città", "{filename}", |_| {});
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        assert!(memchr::memmem::find(&pdf, b"/DCTDecode").is_some());
        // Every xref entry points at its object.
        let sx = memchr::memmem::rfind(&pdf, b"startxref\n").unwrap() + 10;
        let xref_at: usize = String::from_utf8_lossy(&pdf[sx..]).lines().next().unwrap().parse().unwrap();
        let table = String::from_utf8_lossy(&pdf[xref_at..]).into_owned();
        for (n, line) in table.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", n + 1).as_bytes()), "object {}", n + 1);
        }
        std::fs::write(out.path().join("sheet.pdf"), &pdf).unwrap();
        if let Ok(dir) = std::env::var("LUCIDA_KEEP_PDF") {
            std::fs::write(Path::new(&dir).join("sheet.pdf"), &pdf).unwrap();
        }
        let idx = web_gallery(std::slice::from_ref(&it), &out.path().join("web"), "Galleria", |_| {}).unwrap();
        assert!(std::fs::read_to_string(idx).unwrap().contains("thumb/a.jpg"));
    }
}
