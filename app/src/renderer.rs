//! Which renderer draws the window: wgpu (Metal, DirectX, Vulkan) normally, OpenGL (glow) when
//! wgpu can't start on this machine. Old GPUs (e.g. the Intel Iris Pro of a 2015 MacBook Pro) may
//! fail inside wgpu with an error, a panic or a crash in the driver, so a start is remembered:
//!
//! - `renderer-probe` in the config folder exists while a wgpu start has not drawn yet. Found at
//!   the next launch, it means that start died: OpenGL from then on.
//! - `renderer` holding `gl` keeps the choice. Deleting it (or `LUCIDA_RENDERER=wgpu`, once it
//!   draws) goes back to wgpu, e.g. after a system update.
//! - `LUCIDA_RENDERER=gl` / `=wgpu` picks one for this run.

use eframe::Renderer;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const PROBE: &str = "renderer-probe";
const CHOICE: &str = "renderer";
/// Set on a process relaunched after a wgpu panic, so it can't relaunch again.
const RELAUNCHED: &str = "LUCIDA_RENDERER_RELAUNCHED";

fn file(name: &str) -> Option<PathBuf> {
    crate::paths::config_dir().map(|d| d.join(name))
}

fn forced() -> Option<Renderer> {
    match std::env::var("LUCIDA_RENDERER").ok()?.to_ascii_lowercase().as_str() {
        "gl" | "glow" | "opengl" => Some(Renderer::Glow),
        "wgpu" | "metal" | "vulkan" | "dx12" => Some(Renderer::Wgpu),
        _ => None,
    }
}

/// The renderer for this launch.
pub fn choose() -> Renderer {
    if let Some(r) = forced() {
        return r;
    }
    if file(CHOICE).and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|s| s.trim() == "gl") {
        return Renderer::Glow;
    }
    if file(PROBE).is_some_and(|p| p.exists()) {
        log::warn!("the last start with wgpu did not draw: using OpenGL");
        remember_gl();
        return Renderer::Glow;
    }
    Renderer::Wgpu
}

/// Call just before starting with `r`.
pub fn starting(r: Renderer) {
    WGPU.store(r == Renderer::Wgpu, Ordering::Relaxed);
    if r != Renderer::Wgpu {
        return;
    }
    if let Some(p) = file(PROBE) {
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(p, "");
    }
    // A panic while wgpu is starting: remember OpenGL and start again with it, instead of
    // leaving the user with a window that closes by itself.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        // Only the main thread draws; decoder panics on worker threads are caught where they run.
        let main = std::thread::current().name() == Some("main");
        if main && DRAWN.load(Ordering::Relaxed) < DRAWN_OK && std::env::var_os(RELAUNCHED).is_none() && forced().is_none() {
            remember_gl();
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(RELAUNCHED, "1").spawn();
                std::process::exit(1);
            }
        }
    }));
}

/// wgpu failed to start, or died: use OpenGL from now on.
pub fn remember_gl() {
    if let Some(p) = file(CHOICE) {
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(p, "gl\n");
    }
    if let Some(p) = file(PROBE) {
        let _ = std::fs::remove_file(p);
    }
}

static WGPU: AtomicBool = AtomicBool::new(false);
static DRAWN: AtomicU32 = AtomicU32::new(0);
/// Frames built before a start counts as good: `ui` of frame n runs after frame n-1 is on screen.
const DRAWN_OK: u32 = 3;

/// Call once per frame: after the first frames are on screen, the renderer works.
pub fn frame() {
    if DRAWN.load(Ordering::Relaxed) >= DRAWN_OK {
        return;
    }
    if DRAWN.fetch_add(1, Ordering::Relaxed) + 1 == DRAWN_OK && WGPU.load(Ordering::Relaxed) {
        for name in [PROBE, CHOICE] {
            if let Some(p) = file(name) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}
