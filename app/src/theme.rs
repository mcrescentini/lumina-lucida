//! Themes modelled on PhotoSplice: "Slate" (dark, default) and "Pearl" (light).
//! Colours are functions so the whole interface follows a switch at runtime.
#![allow(non_snake_case)]

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals};

static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

macro_rules! token {
    ($name:ident, $dark:expr, $light:expr) => {
        pub fn $name() -> Color32 {
            if is_light() { rgb($light) } else { rgb($dark) }
        }
    };
}

token!(CHROME, 0x363D4D, 0xF2F2F7);
token!(PANEL, 0x2B3242, 0xE9E9EE);
token!(CANVAS, 0x1E2534, 0xCBCBD2);
token!(FIELD, 0x232A38, 0xFFFFFF);
token!(HOVER, 0x4B5568, 0xDCDCE3);
token!(BORDER, 0x222939, 0xD2D2D8);
token!(TEXT, 0xE4E9F2, 0x1C1C1E);
token!(TEXT_DIM, 0x9AA3B5, 0x5C5F66);
token!(ACCENT, 0x5B8DEF, 0x007AFF);
token!(CELL, 0x262D3C, 0xF7F7FA);
token!(CELL_SELECTED, 0x34466B, 0xC9DBFF);
token!(STAR, 0xF5C04A, 0xE0A100);

pub fn apply_theme(ctx: &egui::Context, light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
    ctx.set_theme(if light { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
    let mut v = if light { Visuals::light() } else { Visuals::dark() };
    v.panel_fill = PANEL();
    v.window_fill = PANEL();
    v.window_stroke = Stroke::new(1.0, BORDER());
    v.extreme_bg_color = FIELD();
    v.faint_bg_color = CELL();
    v.override_text_color = Some(TEXT());
    v.hyperlink_color = ACCENT();
    v.selection.bg_fill = ACCENT();
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(6);
    v.striped = false;
    let r = CornerRadius::same(5);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL();
    w.noninteractive.weak_bg_fill = PANEL();
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER());
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM());
    w.noninteractive.corner_radius = r;
    for (wv, bg) in [(&mut w.inactive, FIELD()), (&mut w.hovered, HOVER()), (&mut w.active, ACCENT()), (&mut w.open, HOVER())] {
        wv.bg_fill = bg;
        wv.weak_bg_fill = bg;
        wv.bg_stroke = Stroke::new(1.0, BORDER());
        wv.fg_stroke = Stroke::new(1.0, TEXT());
        wv.corner_radius = r;
        wv.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(10.5)),
            (TextStyle::Body, FontId::proportional(12.5)),
            (TextStyle::Button, FontId::proportional(12.5)),
            (TextStyle::Heading, FontId::proportional(16.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size = egui::vec2(24.0, 24.0);
    });
}
