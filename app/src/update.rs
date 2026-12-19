//! Update check at startup (on by default, can be turned off in Settings): one request to
//! GitHub's latest-release API, or to a custom address serving `{"version": "0.2.0", "url":
//! "https://…", "notes": "…"}`. Fetched with the system curl, like the map tiles.

/// Lucida's latest release on GitHub.
pub const DEFAULT_URL: &str = "https://api.github.com/repos/mcrescentini/lumina-lucida/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Release {
    #[serde(alias = "tag_name")]
    pub version: String,
    /// The release page.
    #[serde(alias = "html_url")]
    pub url: String,
    #[serde(default, alias = "body")]
    pub notes: String,
    /// Downloadable files (GitHub's release assets).
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

impl Release {
    /// The version without a leading `v`.
    pub fn number(&self) -> &str {
        self.version.trim().trim_start_matches('v')
    }

    /// The installer for this system (macOS DMG, Windows MSI), else the release page (Linux has
    /// several packages to choose from).
    pub fn download_url(&self) -> &str {
        let ext = if cfg!(target_os = "macos") {
            ".dmg"
        } else if cfg!(target_os = "windows") {
            ".msi"
        } else {
            return &self.url;
        };
        self.assets.iter().find(|a| a.name.to_ascii_lowercase().ends_with(ext)).map_or(&self.url, |a| &a.browser_download_url)
    }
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

/// Asks `url` (empty: [`DEFAULT_URL`]) for the latest release; `Some` when it is newer than this build.
pub fn check(url: &str) -> Result<Option<Release>, String> {
    let url = if url.trim().is_empty() { DEFAULT_URL } else { url.trim() };
    let out = std::process::Command::new("curl")
        .args(["-sSfL", "--max-time", "15", "-A", concat!("Lucida/", env!("CARGO_PKG_VERSION")), "-H", "Accept: application/vnd.github+json"])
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

    #[test]
    fn reads_github_releases() {
        let json = r##"{"tag_name": "v0.3.0", "html_url": "https://example.com/r/v0.3.0", "body": "Changed\n- Faster",
            "assets": [{"name": "Lucida-0.3.0-macos.dmg", "browser_download_url": "https://example.com/a.dmg"},
                       {"name": "Lucida-0.3.0-windows-x64.msi", "browser_download_url": "https://example.com/a.msi"}]}"##;
        let r: Release = serde_json::from_str(json).unwrap();
        assert_eq!(r.number(), "0.3.0");
        assert_eq!(r.notes, "Changed\n- Faster");
        let want = if cfg!(target_os = "macos") {
            "https://example.com/a.dmg"
        } else if cfg!(target_os = "windows") {
            "https://example.com/a.msi"
        } else {
            "https://example.com/r/v0.3.0"
        };
        assert_eq!(r.download_url(), want);
        // The custom format still reads.
        let r: Release = serde_json::from_str(r#"{"version": "0.3.0", "url": "https://example.com/x"}"#).unwrap();
        assert_eq!((r.download_url(), r.assets.len()), ("https://example.com/x", 0));
    }
}
