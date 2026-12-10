//! Dark theme modelled on PhotoSplice's "Slate" palette.

use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals};

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const CHROME: Color32 = rgb(0x363D4D);
pub const PANEL: Color32 = rgb(0x2B3242);
pub const CANVAS: Color32 = rgb(0x1E2534);
pub const FIELD: Color32 = rgb(0x232A38);
pub const HOVER: Color32 = rgb(0x4B5568);
pub const BORDER: Color32 = rgb(0x222939);
pub const TEXT: Color32 = rgb(0xE4E9F2);
pub const TEXT_DIM: Color32 = rgb(0x9AA3B5);
pub const ACCENT: Color32 = rgb(0x5B8DEF);
pub const CELL: Color32 = rgb(0x262D3C);
pub const CELL_SELECTED: Color32 = rgb(0x34466B);
pub const STAR: Color32 = rgb(0xF5C04A);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = CELL;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(6);
    v.striped = false;
    let r = CornerRadius::same(5);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
    w.noninteractive.corner_radius = r;
    for (wv, bg) in [(&mut w.inactive, FIELD), (&mut w.hovered, HOVER), (&mut w.active, ACCENT), (&mut w.open, HOVER)] {
        wv.bg_fill = bg;
        wv.weak_bg_fill = bg;
        wv.bg_stroke = Stroke::new(1.0, BORDER);
        wv.fg_stroke = Stroke::new(1.0, TEXT);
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
