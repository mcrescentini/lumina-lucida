//! Display ICC profiles, so photos are shown in the monitor's colours (not just sRGB).
//! Adapted from PhotoSplice's `monitor_profile.rs` (MIT OR Apache-2.0): on macOS every NSScreen and
//! its `colorSpace.ICCProfileData`, read through `osascript` (AppKit via AppleScriptObjC) so no
//! `unsafe` FFI is needed. Other platforms report no displays yet (sRGB is assumed).

use std::sync::Arc;
use std::sync::mpsc::Receiver;

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub id: u32,
    pub name: String,
    /// `[x, y, width, height]` in OS points, origin top-left of the primary display, y down.
    pub frame: [f64; 4],
    pub profile_name: Option<String>,
    pub icc: Option<Arc<Vec<u8>>>,
}

pub type Detection = Result<Vec<Display>, String>;

/// Starts reading the displays in the background; `None` when the platform has no reader.
pub fn detect_async() -> Option<Receiver<Detection>> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(detect());
        });
        Some(rx)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The display showing most of `rect` (`[x, y, w, h]` in points, like [`Display::frame`]).
pub fn display_for(displays: &[Display], rect: [f64; 4]) -> Option<&Display> {
    let overlap = |d: &Display| {
        let [x, y, w, h] = d.frame;
        let ox = (x + w).min(rect[0] + rect[2]) - x.max(rect[0]);
        let oy = (y + h).min(rect[1] + rect[3]) - y.max(rect[1]);
        ox.max(0.0) * oy.max(0.0)
    };
    displays.iter().filter(|d| overlap(d) > 0.0).max_by(|a, b| overlap(a).total_cmp(&overlap(b))).or(displays.first())
}

#[cfg(target_os = "macos")]
const SCRIPT: &str = r#"use framework "AppKit"
set out to ""
repeat with s in (current application's NSScreen's screens() as list)
  set f to s's frame()
  set n to (((s's deviceDescription()'s objectForKey:"NSScreenNumber")'s stringValue()) as text)
  set icc to ""
  set cs to s's colorSpace()
  set csName to ""
  if cs is not missing value then
    set csName to ((cs's localizedName()) as text)
    set d to cs's ICCProfileData()
    if d is not missing value then set icc to ((d's base64EncodedStringWithOptions:0) as text)
  end if
  set out to out & n & tab & ((item 1 of item 1 of f) as integer) & tab & ((item 2 of item 1 of f) as integer) & tab & ((item 1 of item 2 of f) as integer) & tab & ((item 2 of item 2 of f) as integer) & tab & icc & tab & csName & tab & ((s's localizedName()) as text) & linefeed
end repeat
return out"#;

#[cfg(target_os = "macos")]
fn detect() -> Detection {
    let mut cmd = std::process::Command::new("/usr/bin/osascript");
    cmd.args(["-e", SCRIPT]);
    parse_reply(&run_helper(&mut cmd, HELPER_TIMEOUT)?)
}

/// How long a reading may take before the helper is stopped (it normally takes about 0.4 s).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const HELPER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Run the helper and return its standard output; a helper that fails, or runs longer than
/// `timeout`, is an error (and is killed and reaped), so a hung reading can't block later ones.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn run_helper(cmd: &mut std::process::Command, timeout: std::time::Duration) -> Result<String, String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child =
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("couldn't run the display profile reader: {e}"))?;
    // Drain both pipes while waiting: a reply larger than the pipe buffer would otherwise block
    // the helper until the deadline.
    let drain = |p: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = p {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("reading the display profiles took longer than {} s and was stopped", timeout.as_secs()));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("waiting for the display profile reader failed: {e}"));
            }
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if !status.success() {
        let err = String::from_utf8_lossy(&err);
        let first = err.lines().next().unwrap_or("").trim();
        return Err(format!("reading the display profiles failed ({status}){}", if first.is_empty() { String::new() } else { format!(": {first}") }));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_reply(out: &str) -> Detection {
    let mut displays = Vec::new();
    let mut primary_height = None;
    for line in out.lines().filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.splitn(8, '\t').collect();
        let [id, x, y, w, h, b64, profile_name, name] = f.as_slice() else { continue };
        let num = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let (Some(id), Some(x), Some(y), Some(w), Some(h)) = (display_id(id), num(x), num(y), num(w), num(h)) else { continue };
        // Cocoa frames are relative to the primary screen's bottom-left corner, y up.
        let top = *primary_height.get_or_insert(h) - (y + h);
        let name = name.trim();
        let name = if name.is_empty() { format!("Display {id}") } else { name.to_string() };
        let b64 = b64.trim();
        // An ICC profile starts with its size and carries `acsp` at offset 36; anything else is
        // treated as no profile (the engine then says the display has none).
        let icc = (!b64.is_empty()).then(|| base64_decode(b64)).flatten().filter(|b| b.len() >= 132 && b.get(36..40) == Some(b"acsp"));
        let profile_name = Some(profile_name.trim().to_string()).filter(|n| !n.is_empty());
        displays.push(Display { id, name, frame: [x, top, w, h], profile_name, icc: icc.map(Arc::new) });
    }
    if displays.is_empty() {
        // Only the start of the first field: a display line carries a whole base64 ICC profile,
        // which must not end up in a notice (#1371).
        let first = out.lines().next().unwrap_or("").split('\t').next().unwrap_or("").trim();
        let mut shown: String = first.chars().take(80).collect();
        if shown.len() < first.len() {
            shown.push('…');
        }
        return Err(if shown.is_empty() { "the display reader returned nothing".into() } else { format!("couldn't read the display list: {shown}") });
    }
    Ok(displays)
}

/// A display id: a plain integer, or the scientific notation AppleScript printed for ids above
/// its integer range before the helper asked for `stringValue` (#1371), when it is exact.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn display_id(s: &str) -> Option<u32> {
    let s = s.trim();
    s.parse::<u32>().ok().or_else(|| {
        let v = s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v <= f64::from(u32::MAX))?;
        Some(v as u32)
    })
}

/// Standard base64 (RFC 4648, with padding) → bytes; `None` on any invalid character.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        let mut acc = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            acc |= val(*c)? << (18 - 6 * i);
        }
        let n = match chunk.len() {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => return None,
        };
        out.extend_from_slice(&acc.to_be_bytes()[1..1 + n]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reply_and_picks_display() {
        assert_eq!(base64_decode("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        let reply = "1\t0\t0\t1512\t982\t\tColor LCD\tBuilt-in\n2\t1512\t-200\t2560\t1440\t\tDELL\tDELL U2720Q\n";
        let d = parse_reply(reply).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].frame, [1512.0, 982.0 - (-200.0 + 1440.0), 2560.0, 1440.0]);
        assert_eq!(display_for(&d, [1600.0, -100.0, 800.0, 600.0]).unwrap().id, 2);
        assert_eq!(display_for(&d, [100.0, 100.0, 800.0, 600.0]).unwrap().id, 1);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod live {
    /// Reads this machine's displays (prints them; never fails the suite on headless machines).
    #[test]
    fn reads_this_machines_displays() {
        if let Some(rx) = super::detect_async() {
            match rx.recv_timeout(std::time::Duration::from_secs(15)) {
                Ok(Ok(d)) => {
                    for x in &d {
                        println!("display {} {:?} frame {:?} profile {:?} icc {} bytes", x.id, x.name, x.frame, x.profile_name, x.icc.as_ref().map_or(0, |b| b.len()));
                    }
                    if let Some(icc) = d.first().and_then(|x| x.icc.clone()) {
                        println!("conversion active: {}", crate::decode::set_display_profile(Some(&icc)));
                        crate::decode::set_display_profile(None);
                    }
                }
                other => println!("no displays: {other:?}"),
            }
        }
    }
}
