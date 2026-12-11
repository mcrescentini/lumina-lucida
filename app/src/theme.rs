//! Themes modelled on PhotoSplice: "Slate" (dark, default) and "Pearl" (light).
//! Colours are functions so the whole interface follows a switch at runtime.
#![allow(non_snake_case)]

use std::sync::atomic::{AtomicBool, Ordering};

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Visuals};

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

/// Inter for the interface and JetBrains Mono for numbers, as in PhotoSplice (both SIL OFL 1.1,
/// licences in `assets/fonts`). Named families `medium` and `semibold` for emphasis.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("Inter", include_bytes!("../../assets/fonts/Inter-Regular.ttf"));
    add("Inter-Medium", include_bytes!("../../assets/fonts/Inter-Medium.ttf"));
    add("Inter-SemiBold", include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"));
    add("JetBrainsMono", include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "Inter".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "JetBrainsMono".into());
    // Named weights fall back to the default stack (emoji, symbols such as ★).
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (fam, primary) in [("medium", "Inter-Medium"), ("semibold", "Inter-SemiBold")] {
        let mut stack = vec![primary.to_string()];
        stack.extend(fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(fam.into()), stack);
    }
    ctx.set_fonts(fonts);
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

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
            (TextStyle::Heading, semibold(15.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size = egui::vec2(24.0, 24.0);
        // Room around the content of dialogs (Rename, Export, Settings…).
        s.spacing.window_margin = egui::Margin::symmetric(20, 16);
    });
}
