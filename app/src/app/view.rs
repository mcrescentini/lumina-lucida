//! Phase 5: compare view, loupe, analysis overlays, slideshow, OSD, histogram, shooting days.

use std::collections::BTreeMap;

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::{App, Full, Mode, ov};
use crate::{paint, theme};

pub const OSD_HELP: &str = "{name} {pos} {camera} {lens} {shutter} {aperture} {iso} {focal} {date} {rating}";

impl App {
    /// Draws a decoded image into `img_rect`, picking the texture level and adding overlays.
    pub(super) fn draw_full(&self, painter: &Painter, idx: usize, full: &Full, img_rect: Rect, ppp: f32) {
        let o = ov(&self.metas, idx, full.orientation);
        // The smallest level that still has at least as many pixels as shown (a mip pick).
        let shown = img_rect.width().max(img_rect.height()) * ppp;
        let long = |t: &egui::TextureHandle| t.size()[0].max(t.size()[1]) as f32;
        let mut tex = full.full.as_ref().filter(|_| shown > long(&full.screen) * 1.02).unwrap_or(&full.screen);
        for l in &full.levels {
            if long(l) >= shown * 0.95 {
                tex = l;
            }
        }
        // Animated GIF/WebP: the frame for the current time, and a repaint when it changes.
        if !full.frames.is_empty() {
            let total: u32 = full.frames.iter().map(|f| f.1).sum::<u32>().max(1);
            let now = (painter.ctx().input(|i| i.time) * 1000.0) as u64 % u64::from(total);
            let mut acc = 0u64;
            for (t, ms) in &full.frames {
                acc += u64::from(*ms);
                if now < acc {
                    tex = t;
                    painter.ctx().request_repaint_after(std::time::Duration::from_millis(acc - now));
                    break;
                }
            }
        }
        paint::image(painter, tex.id(), img_rect, o, Color32::WHITE);
        if self.show_clip {
            paint::image(painter, full.clip.id(), img_rect, o, Color32::WHITE);
        }
        if self.show_peak {
            paint::image(painter, full.peak.id(), img_rect, o, Color32::WHITE);
        }
    }

    /// 100 % magnifier around the pointer.
    pub(super) fn loupe(&self, painter: &Painter, idx: usize, full: &Full, img_rect: Rect, pointer: egui::Pos2, ppp: f32) {
        if !img_rect.contains(pointer) {
            return;
        }
        let o = ov(&self.metas, idx, full.orientation);
        let disp = paint::oriented_size(full.size, o);
        let tex = full.full.as_ref().unwrap_or(&full.screen);
        let side = 280.0;
        // Part of the image (normalised display coords) that fills the loupe at 1 image px per screen px.
        let u = (pointer - img_rect.min) / img_rect.size();
        let half = vec2(side * ppp / disp.x, side * ppp / disp.y) / 2.0;
        let sub = Rect::from_min_max(pos2(u.x - half.x, u.y - half.y), pos2(u.x + half.x, u.y + half.y));
        let clamped = Rect::from_min_max(sub.min.max(pos2(0.0, 0.0)), sub.max.min(pos2(1.0, 1.0)));
        let frame = Rect::from_center_size(pointer + vec2(0.0, -side / 2.0 - 24.0), Vec2::splat(side));
        let frame = frame.translate(vec2(0.0, (painter.clip_rect().top() + 4.0 - frame.top()).max(0.0)));
        // Inner rect proportional to the clamped part.
        let inner = Rect::from_min_max(
            frame.min + (clamped.min - sub.min) / sub.size() * frame.size(),
            frame.min + (clamped.max - sub.min) / sub.size() * frame.size(),
        );
        painter.rect_filled(frame.expand(3.0), CornerRadius::same(8), Color32::from_black_alpha(220));
        paint::image_part(painter, tex.id(), inner, o, clamped, Color32::WHITE);
        painter.rect_stroke(frame.expand(3.0), CornerRadius::same(8), Stroke::new(1.5, theme::ACCENT()), StrokeKind::Outside);
    }

    /// Up to four photos: the selection, or the current photo and the next one.
    pub(super) fn compare_items(&self) -> Vec<usize> {
        let sel: Vec<usize> = self.view.iter().copied().filter(|i| self.selection.contains(i)).take(4).collect();
        if sel.len() >= 2 {
            return sel;
        }
        self.view.iter().skip(self.cursor).take(2).copied().collect()
    }

    pub(super) fn compare(&mut self, ui: &mut Ui) {
        let items = self.compare_items();
        let area = ui.max_rect();
        if items.is_empty() {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let (cols, rows) = if items.len() <= 2 { (items.len(), 1) } else { (2, 2) };
        let cell_size = vec2(area.width() / cols as f32, area.height() / rows as f32);
        let cur = self.current();
        let mut clicked = None;
        let mut zoom_change = 1.0f32;
        let mut pan_change = Vec2::ZERO;
        let mut toggle = false;
        for (n, &idx) in items.iter().enumerate() {
            let cell = Rect::from_min_size(area.min + vec2((n % cols) as f32 * cell_size.x, (n / cols) as f32 * cell_size.y), cell_size).shrink(3.0);
            let resp = ui.interact(cell, ui.id().with(("cmp", n)), Sense::click_and_drag());
            let painter = ui.painter_at(cell);
            painter.rect_filled(cell, CornerRadius::same(4), theme::CANVAS());
            if let Some(full) = self.fulls.get(&idx) {
                let disp = paint::oriented_size(full.size, ov(&self.metas, idx, full.orientation));
                let fit = (cell.width() / disp.x).min(cell.height() / disp.y);
                let size = disp * fit * self.cmp_zoom;
                let center = cell.center() + self.cmp_pan * size;
                self.draw_full(&painter, idx, full, Rect::from_center_size(center, size), ppp);
                if resp.dragged() {
                    pan_change = resp.drag_delta() / size;
                }
            } else if let Some(t) = self.thumbs.get(&idx) {
                let r = paint::fit_rect(cell.shrink(8.0), paint::oriented_size(t.size, ov(&self.metas, idx, t.orientation)));
                paint::image(&painter, t.tex.id(), r, ov(&self.metas, idx, t.orientation), Color32::WHITE);
            }
            if resp.hovered() {
                let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                zoom_change *= pinch * (scroll / 400.0).exp();
            }
            if resp.double_clicked() {
                toggle = true;
            }
            if resp.clicked() {
                clicked = Some(idx);
            }
            let m = self.metas.get(&idx).copied().unwrap_or_default();
            let label = format!("{}  {}", self.items[idx].name, if m.rating > 0 { "★".repeat(m.rating as usize) } else { String::new() });
            let g = painter.layout_no_wrap(label, FontId::proportional(12.0), Color32::WHITE);
            let bg = Rect::from_min_size(cell.left_top() + vec2(8.0, 8.0), g.size() + vec2(14.0, 8.0));
            painter.rect_filled(bg, CornerRadius::same(5), Color32::from_black_alpha(150));
            painter.galley(bg.min + vec2(7.0, 4.0), g, Color32::WHITE);
            if let Some(l) = m.label {
                painter.circle_filled(pos2(bg.right() + 10.0, bg.center().y), 5.0, l.color());
            }
            if Some(idx) == cur {
                painter.rect_stroke(cell, CornerRadius::same(4), Stroke::new(2.0, theme::ACCENT()), StrokeKind::Inside);
            }
        }
        if toggle {
            self.cmp_zoom = if self.cmp_zoom > 1.01 { 1.0 } else { 3.0 };
            self.cmp_pan = Vec2::ZERO;
        }
        self.cmp_zoom = (self.cmp_zoom * zoom_change).clamp(1.0, 12.0);
        self.cmp_pan += pan_change;
        let lim = ((self.cmp_zoom - 1.0) / (2.0 * self.cmp_zoom)).max(0.0);
        self.cmp_pan = self.cmp_pan.clamp(Vec2::splat(-lim), Vec2::splat(lim));
        if let Some(idx) = clicked
            && let Some(pos) = self.view.iter().position(|&i| i == idx)
        {
            self.cursor = pos;
            self.scroll_strip = true;
        }
    }

    pub(super) fn slideshow_tick(&mut self, ctx: &egui::Context) {
        let Some(last) = self.slideshow else { return };
        let now = ctx.input(|i| i.time);
        let period = f64::from(self.prefs.slide_secs.max(0.5));
        if now - last >= period {
            self.slideshow = Some(now);
            if self.view.is_empty() {
                return;
            }
            let next = if self.prefs.slide_random { pseudo_random(now, self.view.len()) } else { (self.cursor + 1) % self.view.len() };
            self.move_cursor(next as isize, false);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((period - (now - last)).max(0.05)));
    }

    pub(super) fn toggle_slideshow(&mut self, ctx: &egui::Context) {
        if self.slideshow.is_some() {
            self.slideshow = None;
            self.status = tx!("Slideshow fermato", "Slideshow stopped").into();
        } else {
            self.slideshow = Some(ctx.input(|i| i.time));
            self.mode = Mode::Viewer;
            self.status = tf!("Slideshow ogni {:.1} s (S per fermare)", "Slideshow every {:.1} s (S to stop)", self.prefs.slide_secs);
        }
    }

    pub(super) fn random_photo(&mut self, ctx: &egui::Context) {
        if !self.view.is_empty() {
            let n = pseudo_random(ctx.input(|i| i.time), self.view.len());
            self.move_cursor(n as isize, false);
        }
    }

    /// OSD text from the template, filled from the decoded image's EXIF.
    pub(super) fn osd_text(&self, idx: usize) -> String {
        let item = &self.items[idx];
        let exif: BTreeMap<&str, &str> = self.fulls.get(&idx).map(|f| f.exif.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()).unwrap_or_default();
        let m = self.metas.get(&idx).copied().unwrap_or_default();
        let get = |k: &str| exif.get(k).copied().unwrap_or("").to_string();
        let tpl = if self.prefs.osd_level >= 2 { &self.prefs.osd_template } else { "{name}   {pos}" };
        tpl.replace("{name}", &item.name)
            .replace("{pos}", &format!("{} / {}", self.cursor + 1, self.view.len()))
            .replace("{camera}", &get("Fotocamera"))
            .replace("{lens}", &get("Obiettivo"))
            .replace("{shutter}", &get("Tempo"))
            .replace("{aperture}", &get("Diaframma"))
            .replace("{iso}", &(if get("ISO").is_empty() { String::new() } else { format!("ISO {}", get("ISO")) }))
            .replace("{focal}", &get("Focale"))
            .replace("{date}", &get("Data scatto"))
            .replace("{rating}", &if m.rating > 0 { "★".repeat(m.rating as usize) } else { String::new() })
    }

    #[allow(clippy::needless_range_loop)]
    pub(super) fn histogram_widget(&self, ui: &mut Ui, full: &Full) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(4), theme::CANVAS());
        let h = &full.hist;
        let max = h[..3].iter().flat_map(|c| c[1..255].iter()).copied().max().unwrap_or(1).max(1) as f32;
        for (c, color) in [(0usize, Color32::from_rgba_unmultiplied(255, 70, 70, 110)), (1, Color32::from_rgba_unmultiplied(70, 220, 90, 110)), (2, Color32::from_rgba_unmultiplied(80, 140, 255, 110))] {
            let mut mesh = egui::Mesh::default();
            for i in 0..256usize {
                let x = rect.left() + i as f32 / 255.0 * rect.width();
                let v = (h[c][i] as f32 / max).sqrt().min(1.0);
                let y = rect.bottom() - v * (rect.height() - 4.0);
                mesh.colored_vertex(pos2(x, rect.bottom()), color);
                mesh.colored_vertex(pos2(x, y), color);
                if i > 0 {
                    let k = (i as u32) * 2;
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k, k + 1);
                }
            }
            p.add(egui::Shape::mesh(mesh));
        }
        let total: u32 = h[3].iter().sum::<u32>().max(1);
        let hi = h[3][250..].iter().sum::<u32>() as f32 / total as f32 * 100.0;
        let lo = h[3][..6].iter().sum::<u32>() as f32 / total as f32 * 100.0;
        p.text(rect.left_top() + vec2(4.0, 2.0), Align2::LEFT_TOP, tf!("ombre {lo:.1}%", "shadows {lo:.1}%"), FontId::proportional(10.0), theme::TEXT_DIM());
        p.text(rect.right_top() + vec2(-4.0, 2.0), Align2::RIGHT_TOP, tf!("luci {hi:.1}%", "highlights {hi:.1}%"), FontId::proportional(10.0), theme::TEXT_DIM());
    }

    /// Shooting days with counts; clicking one filters the view (a simple Pan View / calendar).
    pub(super) fn days_panel(&mut self, ui: &mut Ui) {
        let mut days: BTreeMap<String, usize> = BTreeMap::new();
        for d in self.dates.values() {
            if let Some(day) = d.get(..10) {
                *days.entry(day.replace(':', "-")).or_default() += 1;
            }
        }
        if days.len() < 2 && self.day_filter.is_none() {
            return;
        }
        ui.add_space(14.0);
        ui.label(RichText::new(tx!("GIORNI DI SCATTO", "SHOOTING DAYS")).small().color(theme::TEXT_DIM()));
        let mut pick: Option<Option<String>> = None;
        if ui.selectable_label(self.day_filter.is_none(), tx!("Tutti", "All")).clicked() {
            pick = Some(None);
        }
        for (day, n) in days.iter().rev() {
            let on = self.day_filter.as_deref() == Some(day.as_str());
            if ui.selectable_label(on, format!("{day}   {n}")).clicked() {
                pick = Some(if on { None } else { Some(day.clone()) });
            }
        }
        if let Some(p) = pick {
            self.day_filter = p;
            self.rebuild_view();
            self.select_only_cursor();
            self.scroll_grid = true;
        }
    }
}

fn pseudo_random(seed: f64, n: usize) -> usize {
    let mut x = seed.to_bits() ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    (x % n as u64) as usize
}
