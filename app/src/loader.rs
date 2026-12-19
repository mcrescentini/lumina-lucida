//! Background decoding with a priority queue: full images for the viewer first, then thumbnails
//! (most recently requested first, so the rows that just scrolled into view win).

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::catalog::Item;
use crate::decode::{self, FullData, ThumbData};
use crate::meta::{self, Meta};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Thumb,
    Full,
    /// The RAW sensor data developed at screen detail (2×2 binned: fast).
    Develop,
    /// The RAW sensor data developed at full resolution (zoom to 100 %, D).
    DevelopFull,
}

struct Job {
    epoch: u64,
    idx: usize,
    path: PathBuf,
    kind: Kind,
}

pub enum Done {
    Thumb { epoch: u64, idx: usize, data: ThumbData },
    /// Low-resolution placeholder (EXIF thumbnail) while the real thumbnail is decoded.
    Placeholder { epoch: u64, idx: usize, data: ThumbData },
    Full { epoch: u64, idx: usize, data: Box<FullData> },
    Meta { epoch: u64, idx: usize, meta: Meta, date: Option<String>, gps: Option<crate::geo::Gps> },
    Failed { epoch: u64, idx: usize, kind: Kind, err: String },
}

#[derive(Default)]
struct Queue {
    epoch: u64,
    full: Vec<Job>,
    thumbs: Vec<Job>,
    /// EXIF placeholders, served by their own thread so they never wait behind real decodes.
    quick: Vec<Job>,
}

pub struct Loader {
    q: Arc<(Mutex<Queue>, Condvar)>,
    tx: Sender<Done>,
    pub rx: Receiver<Done>,
    ctx: egui::Context,
}

impl Loader {
    pub fn new(ctx: egui::Context, cache_dir: Option<PathBuf>) -> Self {
        let (tx, rx) = unbounded();
        let q: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let workers = num_cpus::get().saturating_sub(1).clamp(2, 12);
        for n in 0..workers {
            let q = q.clone();
            let tx = tx.clone();
            let ctx = ctx.clone();
            let cache_dir = cache_dir.clone();
            std::thread::Builder::new()
                .name(format!("decode-{n}"))
                .spawn(move || worker(&q, &tx, &ctx, cache_dir.as_deref()))
                .expect("spawn decode worker");
        }
        {
            let q = q.clone();
            let tx = tx.clone();
            let ctx = ctx.clone();
            let cache_dir = cache_dir.clone();
            std::thread::Builder::new().name("placeholders".into()).spawn(move || quick_worker(&q, &tx, &ctx, cache_dir.as_deref())).expect("spawn placeholder worker");
        }
        Self { q, tx, rx, ctx }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.q.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Drops every queued job: a new folder was opened.
    pub fn reset(&self, epoch: u64) {
        let mut q = self.lock();
        q.epoch = epoch;
        q.full.clear();
        q.thumbs.clear();
        q.quick.clear();
    }

    pub fn want(&self, epoch: u64, idx: usize, path: PathBuf, kind: Kind) {
        let mut q = self.lock();
        if kind == Kind::Thumb {
            q.quick.retain(|j| j.idx != idx);
            q.quick.push(Job { epoch, idx, path: path.clone(), kind });
        }
        let list = match kind {
            Kind::Full | Kind::Develop | Kind::DevelopFull => &mut q.full,
            Kind::Thumb => &mut q.thumbs,
        };
        list.retain(|j| j.idx != idx);
        list.push(Job { epoch, idx, path, kind });
        drop(q);
        self.q.1.notify_all();
    }

    /// Keeps only the queued full-image jobs the viewer still wants. Returns the dropped indices.
    pub fn retain_full(&self, keep: impl Fn(usize) -> bool) -> Vec<usize> {
        let mut q = self.lock();
        let mut dropped = Vec::new();
        q.full.retain(|j| {
            let k = keep(j.idx);
            if !k {
                dropped.push(j.idx);
            }
            k
        });
        dropped
    }

    /// Reads rating and label of every item on a separate thread (cheap: sidecar + file head).
    pub fn scan_meta(&self, epoch: u64, items: Vec<Item>) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let q = self.q.clone();
        std::thread::spawn(move || {
            for (idx, item) in items.iter().enumerate() {
                if q.0.lock().map(|q| q.epoch != epoch).unwrap_or(true) {
                    return;
                }
                let meta::Scanned { meta, date, gps } = meta::read_scan(item);
                if (meta != Meta::default() || date.is_some() || gps.is_some()) && tx.send(Done::Meta { epoch, idx, meta, date, gps }).is_err() {
                    return;
                }
                if idx % 64 == 0 {
                    ctx.request_repaint();
                }
            }
            ctx.request_repaint();
        });
    }
}

fn quick_worker(q: &(Mutex<Queue>, Condvar), tx: &Sender<Done>, ctx: &egui::Context, cache_dir: Option<&std::path::Path>) {
    loop {
        let job = {
            let mut g = q.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = g.quick.pop() {
                    if j.epoch == g.epoch {
                        break j;
                    }
                    continue;
                }
                g = q.1.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        // Already cached thumbnails come quickly anyway: no placeholder needed.
        if cache_dir.is_some_and(|d| crate::cache::key(&job.path).is_some_and(|k| d.join(&k[..2]).join(format!("{k}.lth")).exists())) {
            continue;
        }
        if let Ok(Some(data)) = std::panic::catch_unwind(|| decode::quick_thumb(&job.path)) {
            if tx.send(Done::Placeholder { epoch: job.epoch, idx: job.idx, data }).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}

fn worker(q: &(Mutex<Queue>, Condvar), tx: &Sender<Done>, ctx: &egui::Context, cache_dir: Option<&std::path::Path>) {
    loop {
        let job = {
            let mut g = q.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = g.full.pop().or_else(|| g.thumbs.pop()) {
                    if j.epoch == g.epoch {
                        break j;
                    }
                    continue;
                }
                g = q.1.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Job { epoch, idx, path, kind } = job;
        // A broken file must never take the app down.
        let result = std::panic::catch_unwind(|| match kind {
            Kind::Thumb => crate::cache::thumb(cache_dir, &path).map(|data| Done::Thumb { epoch, idx, data }),
            Kind::Full => decode::full(&path).map(|data| Done::Full { epoch, idx, data: Box::new(data) }),
            Kind::Develop => decode::full_developed(&path, decode::Detail::Screen).map(|data| Done::Full { epoch, idx, data: Box::new(data) }),
            Kind::DevelopFull => decode::full_developed(&path, decode::Detail::Full).map(|data| Done::Full { epoch, idx, data: Box::new(data) }),
        });
        let done = match result {
            Ok(Ok(d)) => d,
            Ok(Err(err)) => Done::Failed { epoch, idx, kind, err },
            Err(_) => Done::Failed { epoch, idx, kind, err: tx!("errore interno del decoder", "internal decoder error").into() },
        };
        if tx.send(done).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
