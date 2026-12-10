//! Remote control: a local TCP endpoint (127.0.0.1 only, random port, secret token) that accepts
//! one command per line and answers one line. `lucida --remote <command>` is the client; a second
//! `lucida <folder>` forwards to the running instance (single instance).

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
    pid: u32,
}

/// A command for the UI thread and the channel its answer goes back on.
pub struct Request {
    pub command: String,
    pub reply: Sender<String>,
}

fn endpoint_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Lucida").join("remote.json"))
}

fn token() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    h.update(&t.to_le_bytes());
    h.update(&std::process::id().to_le_bytes());
    if let Ok(exe) = std::env::current_exe() {
        h.update(exe.to_string_lossy().as_bytes());
    }
    format!("{:016x}{:016x}", h.digest(), h.digest128() as u64)
}

/// Starts the server; requests arrive on the returned channel (handled by the UI each frame).
pub fn serve(ctx: egui::Context) -> Option<Receiver<Request>> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let tok = token();
    let file = endpoint_file()?;
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let json = serde_json::to_string(&Endpoint { port, token: tok.clone(), pid: std::process::id() }).ok()?;
    crate::writer::atomic_write(&file, json.as_bytes()).or_else(|_| std::fs::write(&file, &json).map_err(|e| e.to_string())).ok()?;
    let (tx, rx) = unbounded::<Request>();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            let tok = tok.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || handle(stream, &tok, &tx, &ctx));
        }
    });
    Some(rx)
}

fn handle(stream: TcpStream, tok: &str, tx: &Sender<Request>, ctx: &egui::Context) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() || first.trim() != tok {
        let _ = writeln!(out, "ERR token");
        return;
    }
    for line in reader.lines() {
        let Ok(line) = line else { return };
        let (reply_tx, reply_rx) = bounded(1);
        if tx.send(Request { command: line, reply: reply_tx }).is_err() {
            return;
        }
        ctx.request_repaint();
        let answer = reply_rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| "ERR timeout".into());
        if writeln!(out, "{}", answer.replace('\n', "\\n")).is_err() {
            return;
        }
    }
}

/// Sends commands to a running instance; `None` when there is none.
pub fn send(commands: &[String]) -> Option<Vec<String>> {
    let ep: Endpoint = serde_json::from_str(&std::fs::read_to_string(endpoint_file()?).ok()?).ok()?;
    let stream = TcpStream::connect_timeout(&([127, 0, 0, 1], ep.port).into(), Duration::from_millis(500)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut out = stream.try_clone().ok()?;
    writeln!(out, "{}", ep.token).ok()?;
    let mut reader = BufReader::new(stream);
    let mut answers = Vec::new();
    for c in commands {
        writeln!(out, "{c}").ok()?;
        let mut a = String::new();
        reader.read_line(&mut a).ok()?;
        answers.push(a.trim_end().replace("\\n", "\n"));
    }
    Some(answers)
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_is_long_and_varies() {
        let a = super::token();
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert_eq!(a.len(), 32);
        assert_ne!(a, super::token());
    }
}
