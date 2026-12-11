//! Serial metadata writer: one background thread, so two edits never race on the same file.
//! Every write is atomic: new content → temporary file in the same folder → fsync → rename.

use std::path::{Path, PathBuf};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::meta::{Label, Meta};
use crate::catalog::Item;
use crate::iptc::Edit;
use crate::{catalog, jpegmeta, meta, vars, xmp};

/// Fields to change; `None` leaves a field as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub rating: Option<i8>,
    pub label: Option<Option<Label>>,
    pub tagged: Option<bool>,
    pub orientation: Option<u8>,
}

impl Change {
    pub fn full(m: Meta) -> Self {
        Self { rating: Some(m.rating), label: Some(m.label), tagged: Some(m.tagged), orientation: m.orientation }
    }

    pub fn applied(&self, mut m: Meta) -> Meta {
        if let Some(r) = self.rating {
            m.rating = r;
        }
        if let Some(l) = self.label {
            m.label = l;
        }
        if let Some(t) = self.tagged {
            m.tagged = t;
        }
        if let Some(o) = self.orientation {
            m.orientation = Some(o);
        }
        m
    }

    /// Applies the change to an `x:xmpmeta` element.
    pub fn apply_xmp(&self, mut x: String) -> Result<String, String> {
        if let Some(r) = self.rating {
            x = xmp::set(&x, xmp::RATING, Some(&r.to_string()))?;
        }
        if let Some(l) = self.label {
            x = xmp::set(&x, xmp::LABEL, l.map(Label::xmp_name))?;
        }
        if let Some(t) = self.tagged {
            x = xmp::set(&x, xmp::TAGGED, t.then_some("True"))?;
        }
        if let Some(o) = self.orientation {
            x = xmp::set(&x, xmp::ORIENTATION, Some(&o.to_string()))?;
        }
        Ok(x)
    }
}

pub struct Job {
    pub epoch: u64,
    pub targets: Vec<PathBuf>,
    pub change: Change,
    /// IPTC field operations; variables are expanded per item on the writer thread.
    pub iptc: Vec<Edit>,
    pub item: Option<Item>,
    /// 1-based position in the batch, for `{seq}`.
    pub seq: usize,
    /// New capture time (`YYYY:MM:DD HH:MM:SS`).
    pub date: Option<String>,
    /// New GPS position (`Some(None)` removes it).
    pub gps: Option<Option<crate::geo::Gps>>,
}

/// XMP date (ISO 8601, no zone) from an EXIF style date.
pub fn exif_to_iso(d: &str) -> String {
    let (day, time) = d.split_once(' ').unwrap_or((d, "00:00:00"));
    format!("{}T{time}", day.replace(':', "-"))
}

fn apply_extra(mut x: String, date: &Option<String>, gps: &Option<Option<crate::geo::Gps>>) -> Result<String, String> {
    if let Some(d) = date {
        let iso = exif_to_iso(d);
        for p in [xmp::DATE_ORIGINAL, xmp::CREATE_DATE, xmp::PS_DATE_CREATED] {
            x = xmp::set(&x, p, Some(&iso))?;
        }
    }
    match gps {
        Some(Some(g)) => {
            x = xmp::set(&x, xmp::GPS_LAT, Some(&crate::geo::format_xmp_coord(g.lat, true)))?;
            x = xmp::set(&x, xmp::GPS_LON, Some(&crate::geo::format_xmp_coord(g.lon, false)))?;
            x = xmp::set(&x, xmp::GPS_VERSION, Some("2.2.0.0"))?;
        }
        Some(None) => {
            for p in [xmp::GPS_LAT, xmp::GPS_LON, xmp::GPS_VERSION] {
                x = xmp::set(&x, p, None)?;
            }
        }
        None => {}
    }
    Ok(x)
}

pub enum Outcome {
    Saved,
    Failed { epoch: u64, path: PathBuf, err: String },
}

pub struct Writer {
    tx: Sender<Job>,
    pub rx: Receiver<Outcome>,
}

impl Writer {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = unbounded::<Job>();
        let (done, rx) = unbounded();
        std::thread::Builder::new()
            .name("metadata-writer".into())
            .spawn(move || {
                for job in jobs {
                    let mut outcome = Outcome::Saved;
                    let edits: Vec<Edit> = match (&job.item, job.iptc.iter().any(|e| e.text.contains('{'))) {
                        (Some(item), true) => {
                            let ctx = vars::Context::for_item(item, job.seq);
                            job.iptc.iter().map(|e| Edit { text: vars::expand(&e.text, &ctx), ..e.clone() }).collect()
                        }
                        _ => job.iptc.clone(),
                    };
                    let apply = |x: String| -> Result<String, String> { apply_extra(crate::iptc::apply_edits(job.change.apply_xmp(x)?, &edits)?, &job.date, &job.gps) };
                    for t in &job.targets {
                        // The capture time before the change, to patch it in a JPEG's EXIF.
                        let old_date = job.date.as_ref().filter(|_| catalog::is_jpeg(t)).and_then(|_| std::fs::read(t).ok()).and_then(|b| meta::capture_date(&b));
                        let mut res = write_with(t, &apply);
                        if res.is_ok()
                            && let (Some(new), Some(old)) = (&job.date, &old_date)
                            && let Ok(bytes) = std::fs::read(t)
                            && let Some(out) = jpegmeta::patch_exif_dates(&bytes, old, new)
                        {
                            res = atomic_write(t, &out);
                        }
                        // A JPEG's EXIF orientation is patched too, so every viewer agrees.
                        if res.is_ok()
                            && let Some(o) = job.change.orientation
                            && catalog::is_jpeg(t)
                            && let Ok(bytes) = std::fs::read(t)
                            && let Some(out) = jpegmeta::patch_exif_orientation(&bytes, o)
                        {
                            res = atomic_write(t, &out);
                        }
                        if let Err(err) = res {
                            log::error!("{}: {err}", t.display());
                            outcome = Outcome::Failed { epoch: job.epoch, path: t.clone(), err };
                        }
                    }
                    if done.send(outcome).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawn writer");
        Self { tx, rx }
    }

    /// A handle for background threads that queue writes themselves.
    pub fn sender(&self) -> Sender<Job> {
        self.tx.clone()
    }

    pub fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }
}

/// Writes `change` into a sidecar (`.xmp`) or into a JPEG.
#[cfg(test)]
pub fn write_target(path: &Path, change: &Change) -> Result<(), String> {
    write_with(path, &|x| change.apply_xmp(x))
}

/// Applies `apply` to the XMP of a sidecar (`.xmp`) or a JPEG and writes the result atomically.
pub fn write_with(path: &Path, apply: &dyn Fn(String) -> Result<String, String>) -> Result<(), String> {
    let ext = catalog::ext_of(path);
    if ext == "xmp" {
        let old = match std::fs::read_to_string(path) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        let new = match old.as_deref().and_then(|s| meta::find_xmp(s.as_bytes()).map(|x| (s, x))) {
            Some((whole, x)) => {
                // Keep everything around the x:xmpmeta element (packet wrapper, padding).
                let start = whole.find(x).ok_or(tx!("XMP non trovato", "XMP not found"))?;
                let edited = apply(x.to_string())?;
                format!("{}{}{}", &whole[..start], edited, &whole[start + x.len()..])
            }
            None => xmp::wrap_packet(&apply(xmp::empty_xmpmeta())?, 0),
        };
        atomic_write(path, new.as_bytes())
    } else if catalog::is_jpeg(path) {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let current = jpegmeta::read_xmp(&bytes).map(str::to_string).unwrap_or_else(xmp::empty_xmpmeta);
        let edited = apply(current)?;
        let out = jpegmeta::replace_xmp(&bytes, &xmp::wrap_packet(&edited, 2048))?;
        // IPTC-IIM kept in sync with the XMP for older readers (MWG guidelines, Photo Mechanic).
        let iim = crate::iim::build(|id| crate::iptc::field(id).and_then(|f| xmp::get(&edited, f.prop)));
        let out = crate::iim::replace_in_jpeg(&out, iim.as_deref())?;
        atomic_write(path, &out)
    } else {
        Err(tf!("scrittura in {} non ancora supportata", "writing to {} is not supported yet", ext.to_uppercase()))
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let name = path.file_name().ok_or(tx!("percorso senza nome", "path without a name"))?.to_string_lossy().into_owned();
    let tmp = path.with_file_name(format!(".{name}.lucida-tmp"));
    let perms = std::fs::metadata(path).ok().map(|m| m.permissions());
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        if let Some(p) = perms {
            std::fs::set_permissions(&tmp, p)?;
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}
