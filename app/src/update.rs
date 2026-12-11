//! Optional update check (off by default: Lucida makes no network request unless enabled).
//! The update URL serves a small JSON: `{"version": "0.2.0", "url": "https://…", "notes": "…"}`.
//! Fetched with the system curl, like the map tiles.

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub notes: String,
}

/// `a` newer than `b` (numeric dot-separated versions; a pre-release suffix sorts lower).
pub fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches('v');
        let (core, pre) = v.split_once('-').map_or((v, false), |(c, _)| (c, true));
        (core.split('.').map(|p| p.parse().unwrap_or(0)).collect(), pre)
    };
    let (mut x, xp) = parse(a);
    let (mut y, yp) = parse(b);
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y || (x == y && !xp && yp)
}

pub fn check(url: &str) -> Result<Option<Release>, String> {
    let out = std::process::Command::new("curl")
        .args(["-sSfL", "--max-time", "15", "-A", concat!("Lucida/", env!("CARGO_PKG_VERSION"))])
        .arg(url)
        .output()
        .map_err(|e| tf!("curl non disponibile: {e}", "curl not available: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let r: Release = serde_json::from_slice(&out.stdout).map_err(|e| tf!("risposta non valida: {e}", "invalid response: {e}"))?;
    Ok(newer(&r.version, env!("CARGO_PKG_VERSION")).then_some(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("1.0", "0.9.29"));
        assert!(newer("0.1.0", "0.1.0-rc.1"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("v0.1.0-rc.2", "0.1.0"));
    }
}
