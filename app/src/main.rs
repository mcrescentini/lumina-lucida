//! Lucida: fast photo culler and metadata tagger for JPEG and RAW files.

mod app;
mod cache;
mod catalog;
mod codes;
mod decode;
mod index;
mod fileops;
mod geo;
mod ingest;
mod iptc;
mod jpegmeta;
mod loader;
mod meta;
mod output;
mod paint;
mod similar;
mod theme;
mod vars;
mod writer;
mod xmp;

use std::path::PathBuf;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli(&args) {
        std::process::exit(code);
    }
    let start: Option<PathBuf> = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lucida")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([800.0, 500.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("Lucida", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, start)))))
}

/// Headless commands. Returns an exit code when the arguments were a command.
fn cli(args: &[String]) -> Option<i32> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["cache", "maintain", path] => {
            let Some(dir) = cache::default_dir() else {
                eprintln!("cartella cache non disponibile");
                return Some(1);
            };
            let n = cache::maintain(&dir, std::path::Path::new(path), |n, p| {
                if n % 50 == 0 {
                    println!("{n}  {}", p.display());
                }
            });
            println!("Miniature create: {n}");
            Some(0)
        }
        ["cache", "clear"] => {
            let r = cache::default_dir().map(|d| cache::clear(&d));
            Some(if matches!(r, Some(Ok(()))) { 0 } else { 1 })
        }
        ["index", path] => {
            let Some(idx) = index::Index::default_path().and_then(|p| index::Index::open(&p).ok()) else {
                eprintln!("indice non disponibile (forse Lucida è aperto)");
                return Some(1);
            };
            let n = idx.index_tree(std::path::Path::new(path), |n| {
                if n % 100 == 0 {
                    println!("{n}");
                }
            });
            println!("Foto indicizzate: {n}");
            Some(0)
        }
        ["--help"] | ["-h"] => {
            println!("lucida [CARTELLA|FILE]\nlucida cache maintain <cartella>\nlucida cache clear\nlucida index <cartella>");
            Some(0)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
