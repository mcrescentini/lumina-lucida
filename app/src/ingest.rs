//! Import from memory cards (Photo Mechanic style): only new files, folders and names from
//! variables, verified copies, optional backup destination and metadata template.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use crossbeam_channel::Sender;

use crate::catalog::{self, Item};
use crate::iptc::Edit;
use crate::{fileops, vars, writer};

#[derive(Clone, Debug)]
pub struct Options {
    pub sources: Vec<PathBuf>,
    pub dest_root: PathBuf,
    /// Subfolder template, e.g. `{date:%Y}/{date:%Y-%m-%d}`.
    pub subfolder: String,
    /// New base name template, e.g. `{date:%Y%m%d}_{seq:4}`; empty keeps the camera name.
    pub rename: String,
    pub backup: Option<PathBuf>,
    pub only_new: bool,
    pub template: Vec<Edit>,
    pub log_path: Option<PathBuf>,
}

pub enum Progress {
    Started { total: usize },
    File { done: usize, total: usize, name: String },
    Finished { copied: usize, skipped: usize, errors: Vec<String>, dest: Option<PathBuf> },
}

/// Mounted volumes with a `DCIM` folder (memory cards, cameras in mass-storage mode).
pub fn find_cards() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        roots.extend(std::fs::read_dir("/Volumes").into_iter().flatten().flatten().map(|e| e.path()));
    } else if cfg!(target_os = "windows") {
        roots.extend((b'D'..=b'Z').map(|c| PathBuf::from(format!("{}:\\", c as char))));
    } else {
        let user = std::env::var("USER").unwrap_or_default();
        for base in [format!("/media/{user}"), format!("/run/media/{user}"), "/media".into(), "/mnt".into()] {
            roots.extend(std::fs::read_dir(base).into_iter().flatten().flatten().map(|e| e.path()));
        }
    }
    roots.into_iter().filter(|r| r.join("DCIM").is_dir()).collect()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn log_key(p: &Path) -> String {
    let m = std::fs::metadata(p).ok();
    let size = m.as_ref().map_or(0, |m| m.len());
    let mtime = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{}|{size}|{mtime}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Characters that are not allowed in file names on any of the three systems.
pub fn sanitize(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c }).collect::<String>().trim().to_string()
}

fn sanitize_rel(s: &str) -> PathBuf {
    s.split('/').map(sanitize).filter(|p| !p.is_empty() && p != "." && p != "..").collect()
}

pub fn run(opts: &Options, tx: &Sender<Progress>, ctx: &egui::Context) {
    let send = |p: Progress| {
        let _ = tx.send(p);
        ctx.request_repaint();
    };
    let mut files = Vec::new();
    for s in &opts.sources {
        let dcim = s.join("DCIM");
        walk(if dcim.is_dir() { &dcim } else { s }, &mut files);
    }
    let imported: HashSet<String> = opts.log_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
    let mut items: Vec<Item> = catalog::group(files);
    let total_before = items.len();
    if opts.only_new {
        items.retain(|i| !imported.contains(&log_key(i.display())));
    }
    let skipped = total_before - items.len();
    // Chronological order so {seq} follows the shooting order across cards.
    let mut dated: Vec<(Option<String>, Item)> = items.into_iter().map(|i| (vars::Context::for_item(&i, 0).date, i)).collect();
    dated.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let total = dated.len();
    send(Progress::Started { total });
    let mut log = opts.log_path.as_ref().and_then(|p| {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::OpenOptions::new().create(true).append(true).open(p).ok()
    });
    let mut errors = Vec::new();
    let mut copied = 0;
    let mut first_dest = None;
    for (n, (_, item)) in dated.iter().enumerate() {
        send(Progress::File { done: n, total, name: item.name.clone() });
        let vctx = vars::Context::for_item(item, n + 1);
        let sub = sanitize_rel(&vars::expand(&opts.subfolder, &vctx));
        let stem = if opts.rename.trim().is_empty() { None } else { Some(sanitize(&vars::expand(&opts.rename, &vctx))) };
        let dest = opts.dest_root.join(&sub);
        let res = fileops::transfer(item, &dest, true, stem.as_deref()).and_then(|done| {
            if let Some(b) = &opts.backup {
                fileops::transfer(item, &b.join(&sub), true, stem.as_deref())?;
            }
            Ok(done)
        });
        match res {
            Ok(done) => {
                copied += 1;
                first_dest.get_or_insert_with(|| dest.clone());
                if !opts.template.is_empty() {
                    // Apply the template to the copy (never to the card).
                    let new_items = catalog::group(done.created.clone());
                    for ni in &new_items {
                        let ctx2 = vars::Context::for_item(ni, n + 1);
                        let edits: Vec<Edit> = opts.template.iter().map(|e| Edit { text: vars::expand(&e.text, &ctx2), ..e.clone() }).collect();
                        for t in ni.write_targets() {
                            if let Err(e) = writer::write_with(&t, &|x| crate::iptc::apply_edits(x, &edits)) {
                                errors.push(format!("{}: {e}", t.display()));
                            }
                        }
                    }
                }
                if let Some(f) = log.as_mut() {
                    let _ = writeln!(f, "{}", log_key(item.display()));
                }
            }
            Err(e) => errors.push(e),
        }
    }
    send(Progress::Finished { copied, skipped, errors, dest: first_dest });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iptc::Mode;

    #[test]
    fn imports_only_new_with_folders_names_backup_and_template() {
        let card = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let backup = tempfile::tempdir().unwrap();
        let dcim = card.path().join("DCIM/100MSDCF");
        std::fs::create_dir_all(&dcim).unwrap();
        for i in 1..=3 {
            let img = image::RgbImage::from_pixel(64, 48, image::Rgb([i * 40, 90, 120]));
            img.save(dcim.join(format!("DSC0000{i}.JPG"))).unwrap();
        }
        let log = dest.path().join("ingest.log");
        let opts = Options {
            sources: vec![card.path().to_path_buf()],
            dest_root: dest.path().to_path_buf(),
            subfolder: "{folder}".into(),
            rename: "evento_{seq:3}".into(),
            backup: Some(backup.path().to_path_buf()),
            only_new: true,
            template: vec![Edit { field: "creator".into(), mode: Mode::Replace, text: "Anna Rossi".into() }],
            log_path: Some(log.clone()),
        };
        let (tx, rx) = crossbeam_channel::unbounded();
        run(&opts, &tx, &egui::Context::default());
        let fin = rx.try_iter().last().unwrap();
        let Progress::Finished { copied, errors, .. } = fin else { panic!() };
        assert_eq!((copied, errors.len()), (3, 0), "{errors:?}");
        let out = dest.path().join("100MSDCF");
        assert!(out.join("evento_001.JPG").exists() && out.join("evento_003.JPG").exists());
        assert!(backup.path().join("100MSDCF/evento_002.JPG").exists());
        let item = &catalog::scan(&out).unwrap().items[0];
        assert_eq!(crate::iptc::read_all(item).get("creator"), Some(&crate::xmp::Value::Seq(vec!["Anna Rossi".into()])));
        // Second run: nothing new.
        run(&opts, &tx, &egui::Context::default());
        let Progress::Finished { copied, skipped, .. } = rx.try_iter().last().unwrap() else { panic!() };
        assert_eq!((copied, skipped), (0, 3));
        // The card is untouched.
        assert_eq!(std::fs::read_dir(&dcim).unwrap().count(), 3);
    }
}
