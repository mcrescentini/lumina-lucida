//! File operations on whole groups (RAW + JPEG + XMP move together), with verified copies and
//! enough information to undo.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::catalog::Item;

/// What an operation did, for undo: files moved/renamed (`from` → `to`) and files created by copy.
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub created: Vec<PathBuf>,
}

impl Done {
    pub fn extend(&mut self, other: Done) {
        self.moved.extend(other.moved);
        self.created.extend(other.created);
    }

    pub fn is_empty(&self) -> bool {
        self.moved.is_empty() && self.created.is_empty()
    }
}

fn hash_file(p: &Path) -> io::Result<u64> {
    let mut f = std::fs::File::open(p)?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.digest())
}

/// Copies to a temporary name, checks size and hash, then renames into place.
pub fn copy_verified(src: &Path, dst: &Path) -> io::Result<()> {
    let name = dst.file_name().ok_or_else(|| io::Error::other(tx!("percorso senza nome", "path without a name")))?.to_string_lossy().into_owned();
    let tmp = dst.with_file_name(format!(".{name}.lucida-tmp"));
    let res = (|| {
        std::fs::copy(src, &tmp)?;
        {
            // A writable handle: Windows refuses to flush (fsync) a file opened read-only.
            let f = std::fs::File::options().write(true).open(&tmp)?;
            // Keep the original modification time: photographers sort by it.
            if let Ok(m) = std::fs::metadata(src).and_then(|m| m.modified()) {
                let _ = f.set_modified(m);
            }
            f.sync_all()?;
        }
        if std::fs::metadata(src)?.len() != std::fs::metadata(&tmp)?.len() || hash_file(src)? != hash_file(&tmp)? {
            return Err(io::Error::other(tx!("verifica della copia fallita", "copy verification failed")));
        }
        std::fs::rename(&tmp, dst)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Rename when possible; across volumes copy (verified) and then delete the source.
pub fn move_file(src: &Path, dst: &Path) -> io::Result<()> {
    if dst.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} esiste già", dst.display())));
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            copy_verified(src, dst)?;
            std::fs::remove_file(src)
        }
    }
}

/// A base name free for every extension of the group in `dir` (adds `_1`, `_2`… when needed).
pub fn free_stem(dir: &Path, stem: &str, exts: &[String], ignore: &[PathBuf]) -> String {
    // Case-insensitive disks (macOS, Windows): "A.JPG" and "A.jpg" are the same file.
    let taken = |s: &str| exts.iter().any(|e| {
        let p = dir.join(format!("{s}.{e}"));
        p.exists() && !ignore.iter().any(|i| i == &p || i.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy()))
    });
    if !taken(stem) {
        return stem.to_string();
    }
    (1..).map(|n| format!("{stem}_{n}")).find(|s| !taken(s)).expect("infinite")
}

fn ext_original(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Copies or moves every file of `item` into `dest`, optionally under a new base name.
pub fn transfer(item: &Item, dest: &Path, copy: bool, new_stem: Option<&str>) -> Result<Done, String> {
    transfer_cased(item, dest, copy, new_stem, crate::rename::Case::Keep)
}

/// Like [`transfer`], also changing the case of the extensions (batch rename).
pub fn transfer_cased(item: &Item, dest: &Path, copy: bool, new_stem: Option<&str>, ext_case: crate::rename::Case) -> Result<Done, String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let files = item.files();
    let exts: Vec<String> = files.iter().map(|p| ext_case.apply(&ext_original(p))).collect();
    let wanted = new_stem.unwrap_or(&item.stem);
    // Renaming in place must not collide with the group's own files.
    let ignore = if !copy && dest == item.dir { files.clone() } else { Vec::new() };
    let stem = free_stem(dest, wanted, &exts, &ignore);
    let mut done = Done::default();
    for (src, ext) in files.iter().zip(&exts) {
        let dst = dest.join(format!("{stem}.{ext}"));
        if &dst == src {
            continue;
        }
        let r = if copy { copy_verified(src, &dst).map(|()| done.created.push(dst.clone())) } else { move_file(src, &dst).map(|()| done.moved.push((src.clone(), dst.clone()))) };
        if let Err(e) = r {
            // Roll back what this item already did, so a group is never split.
            undo(&done);
            return Err(format!("{}: {e}", src.display()));
        }
    }
    Ok(done)
}

/// Reverses an operation: moves files back and removes copies.
pub fn undo(done: &Done) -> Vec<String> {
    let mut errors = Vec::new();
    for (from, to) in done.moved.iter().rev() {
        if let Err(e) = move_file(to, from) {
            errors.push(format!("{}: {e}", to.display()));
        }
    }
    for c in &done.created {
        if let Err(e) = std::fs::remove_file(c) {
            errors.push(format!("{}: {e}", c.display()));
        }
    }
    errors
}

pub fn trash_item(item: &Item) -> Result<(), String> {
    trash::delete_all(item.files()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn move_copy_rename_and_undo_groups() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for f in ["DSC1.ARW", "DSC1.JPG", "DSC1.xmp"] {
            std::fs::write(a.path().join(f), f.as_bytes()).unwrap();
        }
        std::fs::write(b.path().join("DSC1.JPG"), b"other").unwrap();
        let item = catalog::scan(a.path()).unwrap().items.remove(0);
        // Copy: the destination already has DSC1.JPG, so the whole group becomes DSC1_1.*
        let d = transfer(&item, b.path(), true, None).unwrap();
        assert_eq!(d.created.len(), 3);
        assert!(b.path().join("DSC1_1.ARW").exists() && b.path().join("DSC1_1.xmp").exists());
        assert_eq!(std::fs::read(b.path().join("DSC1.JPG")).unwrap(), b"other");
        assert!(undo(&d).is_empty());
        assert!(!b.path().join("DSC1_1.ARW").exists());
        // Rename in place.
        let d = transfer(&item, a.path(), false, Some("Matrimonio_001")).unwrap();
        assert!(a.path().join("Matrimonio_001.ARW").exists() && !a.path().join("DSC1.ARW").exists());
        assert_eq!(std::fs::read(a.path().join("Matrimonio_001.xmp")).unwrap(), b"DSC1.xmp");
        assert!(undo(&d).is_empty());
        assert!(a.path().join("DSC1.ARW").exists());
    }
}
