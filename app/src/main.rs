//! Lucida: fast photo culler and metadata tagger for JPEG and RAW files.

#[macro_use]
mod i18n;

mod app;
mod cache;
mod catalog;
mod codes;
mod decode;
mod display;
mod index;
mod fileops;
mod geo;
mod ingest;
mod iim;
mod iptc;
mod keywords;
mod jpegmeta;
mod loader;
mod meta;
mod output;
mod paint;
mod paths;
mod remote;
mod rename;
mod renderer;
mod script;
mod similar;
mod theme;
mod update;
mod upload;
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
    // `--new` starts a separate window even when Lucida is already running.
    let start: Option<PathBuf> = std::env::args_os().skip(1).find(|a| a != "--new").map(PathBuf::from);
    let icon = image::load_from_memory(include_bytes!("../../assets/icon-256.png")).ok().map(|i| {
        let i = i.to_rgba8();
        let (width, height) = i.dimensions();
        std::sync::Arc::new(egui::IconData { rgba: i.into_raw(), width, height })
    });
    let native_options = |renderer: eframe::Renderer| {
        let mut viewport = egui::ViewportBuilder::default();
        if let Some(i) = icon.clone() {
            viewport = viewport.with_icon(i);
        }
        eframe::NativeOptions {
            renderer,
            // Portable mode keeps the window/UI state next to the executable too.
            persistence_path: paths::is_portable().then(|| paths::config_dir().map(|d| d.join("app.ron"))).flatten(),
            viewport: viewport
                .with_title("Lucida")
                .with_inner_size([1440.0, 900.0])
                .with_min_inner_size([800.0, 500.0])
                .with_drag_and_drop(true),
            ..Default::default()
        }
    };
    let run = |renderer: eframe::Renderer| {
        renderer::starting(renderer);
        let start = start.clone();
        eframe::run_native(
            "Lucida",
            native_options(renderer),
            Box::new(move |cc| {
                #[allow(unused_mut)]
                let mut app = app::App::new(cc, start);
                // The NSApp exists inside this callback: the menu bar can go up now.
                #[cfg(target_os = "macos")]
                if std::env::var_os("LUCIDA_NO_NATIVE_MENU").is_none() {
                    app.install_native_menu();
                }
                Ok(Box::new(app))
            }),
        )
    };
    let renderer = renderer::choose();
    match run(renderer) {
        // wgpu couldn't start here (old GPU or driver): the same window with OpenGL.
        Err(e) if renderer == eframe::Renderer::Wgpu => {
            log::error!("wgpu failed to start ({e}): falling back to OpenGL");
            renderer::remember_gl();
            run(eframe::Renderer::Glow)
        }
        r => r,
    }
}

/// Headless commands. Returns an exit code when the arguments were a command.
fn cli(args: &[String]) -> Option<i32> {
    // Messages in the system language (LUCIDA_LANG=it|en overrides), as in the app.
    crate::i18n::set_english(match std::env::var("LUCIDA_LANG").as_deref() {
        Ok("en") => true,
        Ok("it") => false,
        _ => !crate::i18n::system_is_italian(),
    });
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["cache", "maintain", path] => {
            let Some(dir) = cache::default_dir() else {
                eprintln!("{}", tx!("cartella cache non disponibile", "cache folder not available"));
                return Some(1);
            };
            let n = cache::maintain(&dir, std::path::Path::new(path), |n, p| {
                if n % 50 == 0 {
                    println!("{n}  {}", p.display());
                }
            });
            println!("{}", tf!("Miniature create: {n}", "Thumbnails created: {n}"));
            Some(0)
        }
        ["cache", "clear"] => {
            let r = cache::default_dir().map(|d| cache::clear(&d));
            Some(if matches!(r, Some(Ok(()))) { 0 } else { 1 })
        }
        ["index", path] => {
            let Some(idx) = index::Index::default_path().and_then(|p| index::Index::open(&p).ok()) else {
                eprintln!("{}", tx!("indice non disponibile (forse Lucida è aperto)", "index not available (is Lucida running?)"));
                return Some(1);
            };
            let n = idx.index_tree(std::path::Path::new(path), |n| {
                if n % 100 == 0 {
                    println!("{n}");
                }
            });
            println!("{}", tf!("Foto indicizzate: {n}", "Photos indexed: {n}"));
            Some(0)
        }
        ["--remote", rest @ ..] if !rest.is_empty() => match remote::send(&[rest.join(" ")]) {
            Some(answers) => {
                for a in answers {
                    println!("{a}");
                }
                Some(0)
            }
            None => {
                eprintln!("{}", tx!("Lucida non è in esecuzione", "Lucida is not running"));
                Some(1)
            }
        },
        ["convert", rest @ ..] => {
            let rest: Vec<String> = rest.iter().map(|s| (*s).to_string()).collect();
            match output::convert_cli(&rest) {
                Ok(msg) => {
                    println!("{msg}");
                    Some(0)
                }
                Err(e) => {
                    eprintln!("{e}");
                    Some(1)
                }
            }
        }
        ["completions", shell] => {
            print!("{}", completions(shell));
            Some(0)
        }
        ["--help"] | ["-h"] => {
            println!("{}", tx!("lucida [--new] [CARTELLA|FILE]\nlucida --remote <azione> [argomenti]   (es. --remote rating.set 3, --remote list)\nlucida cache maintain <cartella>\nlucida cache clear\nlucida index <cartella>\nlucida convert --to jpg|png|tif [--quality 0-12] [--long-side PX] [--out CARTELLA] FILE|CARTELLA…\nlucida completions bash|zsh", "lucida [--new] [FOLDER|FILE]\nlucida --remote <action> [arguments]   (e.g. --remote rating.set 3, --remote list)\nlucida cache maintain <folder>\nlucida cache clear\nlucida index <folder>\nlucida convert --to jpg|png|tif [--quality 0-12] [--long-side PX] [--out FOLDER] FILE|FOLDER…\nlucida completions bash|zsh"));
            Some(0)
        }
        ["--new", ..] => None,
        [path] if !path.starts_with('-') => {
            // Single instance: hand the folder to the running Lucida.
            let p = std::fs::canonicalize(path).ok()?;
            remote::send(&[format!("open {}", p.display())]).map(|_| 0)
        }
        _ => None,
    }
}

fn completions(shell: &str) -> String {
    let words = "cache index convert completions --remote --help";
    match shell {
        "zsh" => format!("#compdef lucida\n_arguments '1: :({words})' '*:file:_files'\n"),
        _ => format!("_lucida() {{ local cur=${{COMP_WORDS[COMP_CWORD]}}; if [ $COMP_CWORD -eq 1 ]; then COMPREPLY=( $(compgen -W \"{words}\" -- \"$cur\") $(compgen -f -- \"$cur\") ); else COMPREPLY=( $(compgen -f -- \"$cur\") ); fi; }}\ncomplete -F _lucida lucida\n"),
    }
}

#[cfg(test)]
mod tests;
