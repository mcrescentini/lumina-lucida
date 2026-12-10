//! Serial metadata writer: one background thread, so two edits never race on the same file.
//! Every write is atomic: new content → temporary file in the same folder → fsync → rename.

use std::path::{Path, PathBuf};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::meta::{Label, Meta};
use crate::{catalog, jpegmeta, meta, xmp};

/// Fields to change; `None` leaves a field as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub rating: Option<i8>,
    pub label: Option<Option<Label>>,
    pub tagged: Option<bool>,
}

impl Change {
    pub fn full(m: Meta) -> Self {
        Self { rating: Some(m.rating), label: Some(m.label), tagged: Some(m.tagged) }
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
        Ok(x)
    }
}

pub struct Job {
    pub epoch: u64,
    pub targets: Vec<PathBuf>,
    pub change: Change,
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
                    for t in &job.targets {
                        if let Err(err) = write_target(t, &job.change) {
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

    pub fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }
}

/// Writes `change` into a sidecar (`.xmp`) or into a JPEG.
pub fn write_target(path: &Path, change: &Change) -> Result<(), String> {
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
                let start = whole.find(x).ok_or("XMP non trovato")?;
                let edited = change.apply_xmp(x.to_string())?;
                format!("{}{}{}", &whole[..start], edited, &whole[start + x.len()..])
            }
            None => xmp::wrap_packet(&change.apply_xmp(xmp::empty_xmpmeta())?, 0),
        };
        atomic_write(path, new.as_bytes())
    } else if catalog::is_jpeg(path) {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let current = jpegmeta::read_xmp(&bytes).map(str::to_string).unwrap_or_else(xmp::empty_xmpmeta);
        let edited = change.apply_xmp(current)?;
        let out = jpegmeta::replace_xmp(&bytes, &xmp::wrap_packet(&edited, 2048))?;
        atomic_write(path, &out)
    } else {
        Err(format!("scrittura in {} non ancora supportata", ext.to_uppercase()))
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let name = path.file_name().ok_or("percorso senza nome")?.to_string_lossy().into_owned();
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
