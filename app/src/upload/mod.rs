//! Sending photos to servers: profiles (FTP, FTPS, SFTP), passwords in the system keychain, a
//! queue that survives a restart and a log of what went where.
//!
//! One background thread sends, one photo at a time, reusing the connection while the profile
//! stays the same. Every file goes to `.<name>.part` first and is renamed when complete, so a
//! server that imports automatically never sees half a file under its final name.

pub mod transport;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use redb::{Database, ReadableDatabase, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::iptc::Edit;
use crate::output::ExportOptions;
use transport::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Protocol {
    #[default]
    Ftp,
    Ftps,
    Sftp,
}

impl Protocol {
    pub const ALL: [Protocol; 3] = [Protocol::Ftp, Protocol::Ftps, Protocol::Sftp];

    pub fn default_port(self) -> u16 {
        match self {
            Protocol::Ftp | Protocol::Ftps => 21,
            Protocol::Sftp => 22,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Protocol::Ftp => tx!("FTP (non cifrato)", "FTP (not encrypted)"),
            Protocol::Ftps => "FTPS (TLS)",
            Protocol::Sftp => "SFTP (SSH)",
        }
    }
}

/// How SFTP logs in (FTP always uses the password).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Auth {
    #[default]
    Password,
    /// Private key file; the stored secret is its passphrase (empty for none).
    Key(PathBuf),
}

/// What is sent for each photo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Payload {
    /// The file shown (the camera JPEG of a RAW+JPEG pair), optionally the RAW and the XMP sidecar.
    Original { raw: bool, sidecar: bool },
    /// A copy made with the export preset of this name (resize, sharpening, metadata…).
    Export(String),
}

impl Default for Payload {
    fn default() -> Self {
        Payload::Original { raw: false, sidecar: true }
    }
}

/// A file with the same name already on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Conflict {
    #[default]
    Overwrite,
    Skip,
    /// Adds `_1`, `_2`… to the name.
    Rename,
}

impl Conflict {
    pub const ALL: [Conflict; 3] = [Conflict::Overwrite, Conflict::Skip, Conflict::Rename];
    pub fn label(self) -> &'static str {
        match self {
            Conflict::Overwrite => tx!("Sovrascrivi", "Overwrite"),
            Conflict::Skip => tx!("Salta", "Skip"),
            Conflict::Rename => tx!("Aggiungi _1, _2…", "Add _1, _2…"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// Folder on the server; variables (`{date:%Y-%m-%d}`, `{city}`…) are expanded per photo.
    pub remote_dir: String,
    pub payload: Payload,
    /// New base name (variables allowed); empty keeps the file's name.
    pub rename: String,
    pub conflict: Conflict,
    /// SFTP: the server key fingerprint the user confirmed (`SHA256:…`).
    pub host_key: Option<String>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: String::new(),
            protocol: Protocol::Ftp,
            host: String::new(),
            port: 21,
            user: String::new(),
            auth: Auth::Password,
            remote_dir: String::new(),
            payload: Payload::default(),
            rename: String::new(),
            conflict: Conflict::Overwrite,
            host_key: None,
        }
    }
}

fn new_id() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("{:016x}", xxhash_rust::xxh3::xxh3_64(format!("{t}-{n}-{}", std::process::id()).as_bytes()))
}

pub fn profiles_path() -> Option<PathBuf> {
    crate::paths::config_dir().map(|d| d.join("upload-profiles.json"))
}

pub fn load_profiles(path: &Path) -> Vec<Profile> {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_profiles(path: &Path, p: &[Profile]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    crate::writer::atomic_write(path, serde_json::to_string_pretty(p).map_err(|e| e.to_string())?.as_bytes())
}

/// Joins remote path parts with `/`.
pub fn join(dir: &str, name: &str) -> String {
    let d = dir.trim_end_matches('/');
    if d.is_empty() && !dir.starts_with('/') { name.to_string() } else { format!("{d}/{name}") }
}

// ---------------------------------------------------------------- passwords

/// Passwords and passphrases live in the system keychain (macOS Keychain, Windows Credential
/// Manager, Secret Service on Linux), never in Lucida's files. Where there is no keychain they are
/// kept in memory until Lucida quits. `LUCIDA_NO_KEYRING` forces memory only (tests).
static MEMORY: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn keyring_on() -> bool {
    std::env::var_os("LUCIDA_NO_KEYRING").is_none()
}

fn entry(id: &str) -> Option<keyring::Entry> {
    keyring_on().then(|| keyring::Entry::new("Lucida", &format!("upload {id}")).ok()).flatten()
}

pub fn secret(id: &str) -> Option<String> {
    if let Some(s) = MEMORY.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(id).cloned())) {
        return Some(s);
    }
    let s = entry(id)?.get_password().ok()?;
    if let Ok(mut m) = MEMORY.lock() {
        m.get_or_insert_with(HashMap::new).insert(id.to_string(), s.clone());
    }
    Some(s)
}

/// Stores a secret; `Ok(false)` when only memory could keep it (no keychain).
pub fn set_secret(id: &str, s: &str) -> Result<bool, String> {
    if let Ok(mut m) = MEMORY.lock() {
        m.get_or_insert_with(HashMap::new).insert(id.to_string(), s.to_string());
    }
    match entry(id) {
        Some(e) => match e.set_password(s) {
            Ok(()) => Ok(true),
            Err(err) => {
                log::warn!("keychain: {err}");
                Ok(false)
            }
        },
        None => Ok(false),
    }
}

pub fn forget_secret(id: &str) {
    if let Ok(mut m) = MEMORY.lock()
        && let Some(m) = m.as_mut()
    {
        m.remove(id);
    }
    if let Some(e) = entry(id) {
        let _ = e.delete_credential();
    }
}

// ---------------------------------------------------------------- sent log

const SENT: TableDefinition<&str, &[u8]> = TableDefinition::new("sent");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub profile: String,
    /// Seconds since 1970.
    pub time: u64,
    pub remote: Vec<String>,
}

/// Which photo went to which profile, kept apart from the search index (which can be rebuilt).
pub struct SentLog {
    db: Database,
}

impl SentLog {
    pub fn default_path() -> Option<PathBuf> {
        crate::paths::data_dir().map(|d| d.join("sent.redb"))
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let db = Database::create(path).map_err(|e| e.to_string())?;
        let w = db.begin_write().map_err(|e| e.to_string())?;
        w.open_table(SENT).map_err(|e| e.to_string())?;
        w.commit().map_err(|e| e.to_string())?;
        Ok(Self { db })
    }

    fn key(photo: &Path, profile: &str) -> String {
        format!("{}\u{0}{profile}", photo.to_string_lossy())
    }

    pub fn record(&self, photo: &Path, r: &Record) -> Result<(), String> {
        let w = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut t = w.open_table(SENT).map_err(|e| e.to_string())?;
            let v = serde_json::to_vec(r).map_err(|e| e.to_string())?;
            t.insert(Self::key(photo, &r.profile).as_str(), v.as_slice()).map_err(|e| e.to_string())?;
        }
        w.commit().map_err(|e| e.to_string())
    }

    /// Every send of `photo`, any profile.
    pub fn of(&self, photo: &Path) -> Vec<Record> {
        let Ok(r) = self.db.begin_read() else { return Vec::new() };
        let Ok(t) = r.open_table(SENT) else { return Vec::new() };
        let p = photo.to_string_lossy();
        let (from, to) = (format!("{p}\u{0}"), format!("{p}\u{1}"));
        let Ok(range) = redb::ReadableTable::range(&t, from.as_str()..to.as_str()) else { return Vec::new() };
        range.flatten().filter_map(|(_, v)| serde_json::from_slice(v.value()).ok()).collect()
    }
}

// ---------------------------------------------------------------- queue

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Waiting,
    Sending,
    Done,
    /// Already on the server and the profile says skip.
    Skipped,
    Failed(String),
}

/// One photo to send to one profile.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub profile: String,
    /// The photo's files, to rebuild it (RAW, JPEG, sidecar…).
    pub files: Vec<PathBuf>,
    /// The photo in the sent log (its displayed file).
    pub key: PathBuf,
    pub name: String,
    /// Position in the batch, for `{seq}`.
    pub seq: usize,
    pub state: State,
    pub tries: u32,
    /// Export settings taken when the photo was queued (the preset may change later).
    pub export: Option<ExportOptions>,
    pub export_edits: Vec<Edit>,
}

pub enum Cmd {
    Add(Vec<Task>),
    Profiles(Vec<Profile>),
    Pause(bool),
    /// Removes waiting tasks (all when empty).
    Cancel(Vec<u64>),
    RetryFailed,
    ClearFinished,
}

pub enum Event {
    Changed(Box<Task>),
    Removed(Vec<u64>),
    Progress { id: u64, sent: u64, total: u64 },
    Sent { key: PathBuf, record: Record },
    Paused(bool),
}

const RETRY_WAIT: [u64; 3] = [2, 10, 30];

pub struct Worker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
    /// Stops the file being sent now.
    pub stop_current: Arc<AtomicBool>,
}

pub fn queue_path() -> Option<PathBuf> {
    crate::paths::data_dir().map(|d| d.join("upload-queue.json"))
}

pub fn load_queue(path: &Path) -> Vec<Task> {
    let mut q: Vec<Task> = std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for t in &mut q {
        if t.state == State::Sending {
            t.state = State::Waiting;
        }
    }
    q
}

impl Worker {
    /// Starts the sending thread with the queue left by the last session; it starts paused when
    /// that queue still has photos to send, so nothing leaves without the user seeing it.
    pub fn start(queue: Vec<Task>, queue_file: Option<PathBuf>, profiles: Vec<Profile>, log: Option<Arc<SentLog>>, ctx: egui::Context) -> Self {
        let (tx, cmd_rx) = unbounded();
        let (ev_tx, rx) = unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = queue.iter().any(|t| t.state == State::Waiting);
        let mut w = Run { queue, queue_file, profiles, log, ctx, ev: ev_tx, cmd: cmd_rx, stop: stop.clone(), paused, conn: None };
        std::thread::Builder::new()
            .name("upload".into())
            .spawn(move || {
                w.emit(Event::Paused(w.paused));
                w.run();
            })
            .expect("upload thread");
        Self { tx, rx, stop_current: stop }
    }
}

struct Run {
    queue: Vec<Task>,
    queue_file: Option<PathBuf>,
    profiles: Vec<Profile>,
    log: Option<Arc<SentLog>>,
    ctx: egui::Context,
    ev: Sender<Event>,
    cmd: Receiver<Cmd>,
    stop: Arc<AtomicBool>,
    paused: bool,
    conn: Option<(String, Box<dyn transport::Transport>)>,
}

impl Run {
    fn emit(&self, e: Event) {
        let _ = self.ev.send(e);
        self.ctx.request_repaint();
    }

    fn save(&self) {
        if let Some(p) = &self.queue_file {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Ok(s) = serde_json::to_vec(&self.queue) {
                let _ = crate::writer::atomic_write(p, &s);
            }
        }
    }

    fn set_state(&mut self, i: usize, s: State) {
        self.queue[i].state = s;
        self.save();
        self.emit(Event::Changed(Box::new(self.queue[i].clone())));
    }

    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Add(tasks) => {
                for t in tasks {
                    self.emit(Event::Changed(Box::new(t.clone())));
                    self.queue.push(t);
                }
                self.save();
            }
            Cmd::Profiles(p) => {
                self.profiles = p;
                self.conn = None;
            }
            Cmd::Pause(p) => {
                self.paused = p;
                if !p {
                    self.conn = None;
                }
                self.emit(Event::Paused(p));
            }
            Cmd::Cancel(ids) => {
                let gone: Vec<u64> = self.queue.iter().filter(|t| t.state == State::Waiting && (ids.is_empty() || ids.contains(&t.id))).map(|t| t.id).collect();
                self.queue.retain(|t| !gone.contains(&t.id));
                self.save();
                self.emit(Event::Removed(gone));
            }
            Cmd::RetryFailed => {
                for i in 0..self.queue.len() {
                    if matches!(self.queue[i].state, State::Failed(_)) {
                        self.queue[i].tries = 0;
                        self.set_state(i, State::Waiting);
                    }
                }
            }
            Cmd::ClearFinished => {
                let gone: Vec<u64> = self.queue.iter().filter(|t| matches!(t.state, State::Done | State::Skipped)).map(|t| t.id).collect();
                self.queue.retain(|t| !gone.contains(&t.id));
                self.save();
                self.emit(Event::Removed(gone));
            }
        }
    }

    fn run(&mut self) {
        loop {
            while let Ok(c) = self.cmd.try_recv() {
                self.handle(c);
            }
            let next = if self.paused { None } else { self.queue.iter().position(|t| t.state == State::Waiting) };
            let Some(i) = next else {
                // Nothing to do: close the connection and wait for the next command.
                self.conn = None;
                match self.cmd.recv() {
                    Ok(c) => self.handle(c),
                    Err(_) => return,
                }
                continue;
            };
            self.stop.store(false, Ordering::Relaxed);
            self.set_state(i, State::Sending);
            let task = self.queue[i].clone();
            let result = self.send(&task);
            let Some(i) = self.queue.iter().position(|t| t.id == task.id) else { continue };
            match result {
                Ok(Some(remote)) => {
                    let record = Record { profile: task.profile.clone(), time: now(), remote };
                    if let Some(log) = &self.log {
                        let _ = log.record(&task.key, &record);
                    }
                    self.set_state(i, State::Done);
                    self.emit(Event::Sent { key: task.key.clone(), record });
                }
                Ok(None) => self.set_state(i, State::Skipped),
                Err(e) => {
                    self.conn = None;
                    self.queue[i].tries += 1;
                    let tries = self.queue[i].tries;
                    if e.retriable() && tries < RETRY_WAIT.len() as u32 + 1 {
                        self.set_state(i, State::Failed(tf!("{e}: nuovo tentativo tra poco", "{e}: retrying shortly")));
                        // Wait, but keep answering the user (pause, cancel…).
                        let until = std::time::Instant::now() + Duration::from_secs(RETRY_WAIT[(tries - 1) as usize]);
                        loop {
                            let left = until.saturating_duration_since(std::time::Instant::now());
                            if left.is_zero() {
                                break;
                            }
                            match self.cmd.recv_timeout(left) {
                                Ok(c) => self.handle(c),
                                Err(RecvTimeoutError::Timeout) => break,
                                Err(RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        if let Some(i) = self.queue.iter().position(|t| t.id == task.id)
                            && matches!(self.queue[i].state, State::Failed(_))
                        {
                            self.set_state(i, State::Waiting);
                        }
                    } else {
                        let msg = e.to_string();
                        self.set_state(i, State::Failed(msg.clone()));
                        // Login, certificate or server key refused: the same for every photo of
                        // that server, so don't knock on its door once per photo.
                        if matches!(e, Error::Auth(_) | Error::Certificate(_) | Error::HostKeyUnknown(_) | Error::HostKeyChanged { .. }) {
                            for j in 0..self.queue.len() {
                                if self.queue[j].profile == task.profile && self.queue[j].state == State::Waiting {
                                    self.set_state(j, State::Failed(msg.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Sends one photo; the remote paths written, or `None` when skipped.
    fn send(&mut self, task: &Task) -> Result<Option<Vec<String>>, Error> {
        let p = self.profiles.iter().find(|p| p.id == task.profile).cloned().ok_or_else(|| Error::Setup(tx!("profilo eliminato", "profile deleted").into()))?;
        let item = crate::catalog::group(task.files.iter().cloned()).into_iter().next().ok_or_else(|| Error::Setup(tx!("foto non più disponibile", "photo no longer available").into()))?;
        // Files to send: (local path, remote base name, extension).
        let tmp = std::env::temp_dir().join(format!("lucida-upload-{}-{}", std::process::id(), task.id));
        let _cleanup = Cleanup(tmp.clone());
        let ctx = crate::vars::Context::for_item(&item, task.seq);
        let stem = if p.rename.trim().is_empty() { item.stem.clone() } else { crate::ingest::sanitize(&crate::vars::expand(&p.rename, &ctx)) };
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        match (&p.payload, &task.export) {
            (Payload::Export(_), Some(o)) => {
                let mut o = o.clone();
                o.template_edits = task.export_edits.clone();
                o.rename = String::new();
                o.conflict = crate::output::Conflict::Overwrite;
                let out = crate::output::export_item(&item, task.seq, &tmp, &o).map_err(|e| Error::Other(tf!("export: {e}", "export: {e}")))?;
                files.push((out.clone(), format!("{stem}.{}", crate::catalog::ext_of(&out))));
            }
            (Payload::Export(name), None) => return Err(Error::Setup(tf!("preset di export \"{name}\" non trovato", "export preset \"{name}\" not found"))),
            (Payload::Original { raw, sidecar }, _) => {
                let mut add = |f: &Path| {
                    let ext = f.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                    let name = if ext.is_empty() { stem.clone() } else { format!("{stem}.{ext}") };
                    if !files.iter().any(|(p, _)| p == f) {
                        files.push((f.to_path_buf(), name));
                    }
                };
                add(item.display());
                if *raw && let Some(r) = &item.raw {
                    add(r);
                }
                if *sidecar && let Some(s) = item.current_sidecar() {
                    add(&s);
                }
            }
        }
        let total: u64 = files.iter().map(|(f, _)| std::fs::metadata(f).map_or(0, |m| m.len())).sum();
        let dir = crate::vars::expand(&p.remote_dir, &ctx);
        let dir: String = dir.split('/').map(|s| if s.is_empty() { String::new() } else { crate::ingest::sanitize(s) }).collect::<Vec<_>>().join("/");
        if self.conn.as_ref().is_none_or(|(id, _)| *id != p.id) {
            self.conn = None;
            let secret = secret(&p.id).unwrap_or_default();
            self.conn = Some((p.id.clone(), transport::connect(&p, &secret)?));
        }
        let (_, t) = self.conn.as_mut().expect("connected");
        if !dir.is_empty() {
            t.mkdir_all(&dir)?;
        }
        let mut written = Vec::new();
        let mut done = 0u64;
        // The main file decides about conflicts for the whole photo, so RAW and sidecar keep its name.
        let mut base = None;
        for (local, name) in &files {
            let (stem_part, ext) = name.rsplit_once('.').map_or((name.as_str(), ""), |(s, e)| (s, e));
            let stem_now = base.clone().unwrap_or_else(|| stem_part.to_string());
            let name = if ext.is_empty() { stem_now.clone() } else { format!("{stem_now}.{ext}") };
            let mut target = join(&dir, &name);
            if base.is_none() && t.exists(&target)? {
                match p.conflict {
                    Conflict::Overwrite => {}
                    Conflict::Skip => return Ok(None),
                    Conflict::Rename => {
                        let mut n = 1;
                        loop {
                            let candidate = format!("{stem_now}_{n}");
                            let c = join(&dir, &if ext.is_empty() { candidate.clone() } else { format!("{candidate}.{ext}") });
                            if !t.exists(&c)? {
                                target = c;
                                base = Some(candidate);
                                break;
                            }
                            n += 1;
                        }
                    }
                }
            }
            if base.is_none() {
                base = Some(stem_now.clone());
            }
            let final_name = target.rsplit('/').next().unwrap_or(&target).to_string();
            let part = join(&dir, &format!(".{final_name}.part"));
            let stop = self.stop.clone();
            let ev = self.ev.clone();
            let ctx = self.ctx.clone();
            let id = task.id;
            let mut last = std::time::Instant::now();
            t.put(local, &part, &mut |n| {
                if last.elapsed() > Duration::from_millis(150) {
                    last = std::time::Instant::now();
                    let _ = ev.send(Event::Progress { id, sent: done + n, total });
                    ctx.request_repaint();
                }
                !stop.load(Ordering::Relaxed)
            })?;
            if t.exists(&target)? {
                t.remove(&target)?;
            }
            t.rename(&part, &target)?;
            done += std::fs::metadata(local).map_or(0, |m| m.len());
            let _ = self.ev.send(Event::Progress { id, sent: done, total });
            written.push(target);
        }
        Ok(Some(written))
    }
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The tasks for sending `items` to profile `p`.
pub fn tasks_for(items: &[crate::catalog::Item], p: &Profile, export: Option<(ExportOptions, Vec<Edit>)>) -> Vec<Task> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let base = now() << 20;
    items
        .iter()
        .enumerate()
        .map(|(n, it)| Task {
            id: base + NEXT.fetch_add(1, Ordering::Relaxed),
            profile: p.id.clone(),
            files: it.files(),
            key: it.display().to_path_buf(),
            name: it.name.clone(),
            seq: n + 1,
            state: State::Waiting,
            tries: 0,
            export: export.as_ref().map(|(o, _)| o.clone()),
            export_edits: export.as_ref().map(|(_, e)| e.clone()).unwrap_or_default(),
        })
        .collect()
}
