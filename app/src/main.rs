//! Lucida: fast photo culler and metadata tagger for JPEG and RAW files.

mod app;
mod catalog;
mod codes;
mod decode;
mod fileops;
mod ingest;
mod iptc;
mod jpegmeta;
mod loader;
mod meta;
mod paint;
mod theme;
mod vars;
mod writer;
mod xmp;

use std::path::PathBuf;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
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

#[cfg(test)]
mod tests;
