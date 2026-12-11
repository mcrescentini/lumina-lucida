//! Where Lucida keeps its files. Normally the OS folders (`~/Library/Application Support/Lucida`,
//! `%APPDATA%\Lucida`, `~/.config/Lucida`…). In portable mode — a file `lucida-portable.toml` next
//! to the executable — everything lives in a `LucidaData` folder beside it instead.

use std::path::PathBuf;

fn portable_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join("lucida-portable.toml").exists().then(|| dir.join("LucidaData"))
}

pub fn is_portable() -> bool {
    portable_root().is_some()
}

pub fn config_dir() -> Option<PathBuf> {
    portable_root().map(|r| r.join("config")).or_else(|| dirs::config_dir().map(|d| d.join("Lucida")))
}

pub fn cache_dir() -> Option<PathBuf> {
    portable_root().map(|r| r.join("cache")).or_else(|| dirs::cache_dir().map(|d| d.join("Lucida")))
}

pub fn data_dir() -> Option<PathBuf> {
    portable_root().map(|r| r.join("data")).or_else(|| dirs::data_dir().map(|d| d.join("Lucida")))
}
