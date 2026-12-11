//! The "Details" and "List" styles of the content area, chosen from the status bar buttons.

use egui::{Align2, Color32, CornerRadius, FontId, Rect, ScrollArea, Sense, Ui, pos2, vec2};

use super::layout::GridStyle;
use super::{App, PhotoDrag, Sort, ov};
use crate::{paint, theme};

fn human_size(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

/// "2026:07:02 10:48:12" → "2026-07-02 10:48".
fn nice_date(d: &str) -> String {
    let d = d.get(..16).unwrap_or(d);
    match d.split_once(' ') {
        Some((day, time)) => format!("{} {time}", day.replace(':', "-")),
        None => d.replace(':', "-"),
    }
}

impl App {
    pub(super) fn list_view(&mut self, ui: &mut Ui, style: GridStyle) {
        let bg = ui.interact(ui.max_rect(), ui.id().with("list-bg"), Sense::click());
        if self.view.is_empty() {
            self.context_menu(&bg, Self::grid_menu);
            self.empty_message(ui);
            return;
        }
        let details = style == GridStyle::Details;
        let row_h = if details { (self.prefs.thumb_size * 0.55).clamp(64.0, 200.0) } else { 24.0 };
        let width = ui.available_width();
        // Columns: x offset of each, as a fraction of the width after the thumbnail.
        let cols: [(&str, f32, Option<Sort>); 6] = [
            (tx!("Nome", "Name"), 0.0, Some(Sort::Name)),
            (tx!("Data scatto", "Capture date"), 0.34, Some(Sort::Captured)),
            (tx!("Valutazione", "Rating"), 0.54, Some(Sort::Rating)),
            (tx!("Etichetta", "Label"), 0.66, Some(Sort::Label)),
            (tx!("Tipo", "Type"), 0.76, None),
            (tx!("Dimensione", "Size"), 0.90, None),
        ];
        let thumb_w = if details { row_h * 1.3 } else { 28.0 };
        let text_x = thumb_w + 10.0;
        let span = (width - text_x - 8.0).max(200.0);
        if !details {
            // Header: click to sort.
            let (hr, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
            ui.painter().rect_filled(hr, CornerRadius::ZERO, theme::CHROME());
            for (name, x, sort) in cols {
                let r = Rect::from_min_size(pos2(hr.left() + text_x + x * span, hr.top()), vec2(span * 0.12, 22.0));
                let resp = ui.interact(r, ui.id().with(("hdr", name)), if sort.is_some() { Sense::click() } else { Sense::hover() });
                let on = sort == Some(self.prefs.sort);
                let label = if on { format!("{name} ↓") } else { name.to_string() };
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, theme::semibold(12.0), if on { theme::TEXT() } else { theme::TEXT_DIM() });
                if resp.clicked()
                    && let Some(s) = sort
                {
                    self.prefs.sort = s;
                    self.rebuild_view();
                }
            }
        }
        let mut clicked: Option<(usize, bool)> = None;
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if self.scroll_grid {
            self.scroll_grid = false;
            let top = self.cursor as f32 * row_h;
            let vh = self.grid_view_h.max(row_h);
            let mut off = self.grid_offset;
            if top < off {
                off = top;
            } else if top + row_h > off + vh {
                off = top + row_h - vh;
            }
            area = area.vertical_scroll_offset(off);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let out = area.show_rows(ui, row_h, self.view.len(), |ui, range| {
            for pos in range {
                let idx = self.view[pos];
                self.want_thumb(idx);
                let (rect, resp) = ui.allocate_exact_size(vec2(width, row_h), Sense::click_and_drag());
                let selected = self.selection.contains(&idx);
                let p = ui.painter();
                let fill = if selected {
                    theme::CELL_SELECTED()
                } else if pos % 2 == 1 {
                    theme::CELL().gamma_multiply(0.6)
                } else {
                    Color32::TRANSPARENT
                };
                p.rect_filled(rect, CornerRadius::ZERO, fill);
                if pos == self.cursor {
                    p.rect_stroke(rect.shrink(0.5), CornerRadius::ZERO, egui::Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Inside);
                }
                let tr = Rect::from_min_size(rect.min + vec2(4.0, 2.0), vec2(thumb_w, row_h - 4.0));
                if let Some(t) = self.thumbs.get(&idx) {
                    let o = ov(&self.metas, idx, t.orientation);
                    paint::image(p, t.tex.id(), paint::fit_rect(tr, paint::oriented_size(t.size, o)), o, Color32::WHITE);
                }
                let item = &self.items[idx];
                let m = self.metas.get(&idx).copied().unwrap_or_default();
                let date = self.dates.get(&idx).map(|d| nice_date(d)).unwrap_or_default();
                let size = std::fs::metadata(item.display()).map(|md| human_size(md.len())).unwrap_or_default();
                let font = FontId::proportional(12.5);
                if details {
                    // Name on top, then the facts a culling pass looks at.
                    let x = rect.left() + text_x;
                    let mut y = rect.top() + 8.0;
                    p.text(pos2(x, y), Align2::LEFT_TOP, &item.name, theme::semibold(13.0), theme::TEXT());
                    y += 18.0;
                    p.text(pos2(x, y), Align2::LEFT_TOP, format!("{date}   ·   {}   ·   {size}", item.kinds()), font.clone(), theme::TEXT_DIM());
                    y += 18.0;
                    let stars = paint::stars(p, pos2(x + 6.0, y + 7.0), 6.0, m.rating.max(0), theme::STAR(), theme::TEXT_DIM(), false);
                    let mut lx = stars.last().map_or(x, |r| r.right()) + 14.0;
                    if m.rating < 0 {
                        p.text(pos2(lx, y), Align2::LEFT_TOP, tx!("Scartata", "Rejected"), font.clone(), Color32::from_rgb(0xE5, 0x48, 0x4D));
                        lx += 70.0;
                    }
                    if let Some(l) = m.label {
                        p.circle_filled(pos2(lx + 5.0, y + 7.0), 5.0, l.color());
                        p.text(pos2(lx + 15.0, y), Align2::LEFT_TOP, l.name(), font.clone(), theme::TEXT_DIM());
                    }
                    if m.tagged {
                        p.text(pos2(rect.right() - 12.0, rect.top() + 8.0), Align2::RIGHT_TOP, "Tag", font.clone(), theme::ACCENT());
                    }
                } else {
                    let cy = rect.center().y;
                    let at = |f: f32| rect.left() + text_x + f * span;
                    p.text(pos2(at(0.0), cy), Align2::LEFT_CENTER, &item.name, font.clone(), theme::TEXT());
                    p.text(pos2(at(0.34), cy), Align2::LEFT_CENTER, &date, font.clone(), theme::TEXT_DIM());
                    if m.rating < 0 {
                        p.text(pos2(at(0.54), cy), Align2::LEFT_CENTER, tx!("Scartata", "Rejected"), font.clone(), Color32::from_rgb(0xE5, 0x48, 0x4D));
                    } else {
                        paint::stars(p, pos2(at(0.54) + 5.0, cy), 5.0, m.rating, theme::STAR(), theme::TEXT_DIM(), false);
                    }
                    if let Some(l) = m.label {
                        p.circle_filled(pos2(at(0.66) + 5.0, cy), 5.0, l.color());
                        p.text(pos2(at(0.66) + 14.0, cy), Align2::LEFT_CENTER, l.name(), font.clone(), theme::TEXT_DIM());
                    }
                    p.text(pos2(at(0.76), cy), Align2::LEFT_CENTER, item.kinds(), font.clone(), theme::TEXT_DIM());
                    p.text(pos2(at(0.90), cy), Align2::LEFT_CENTER, &size, font.clone(), theme::TEXT_DIM());
                }
                if resp.drag_started() && !selected {
                    self.cursor = pos;
                    self.selection = [idx].into();
                }
                resp.dnd_set_drag_payload(PhotoDrag);
                if resp.secondary_clicked() && !selected {
                    self.cursor = pos;
                    self.selection = [idx].into();
                }
                self.context_menu(&resp, Self::photo_menu);
                if resp.double_clicked() {
                    clicked = Some((pos, true));
                } else if resp.clicked() {
                    clicked = Some((pos, false));
                }
            }
        });
        self.grid_offset = out.state.offset.y;
        self.grid_view_h = out.inner_rect.height();
        // Keyboard paging moves by rows here, not by grid rows.
        self.grid_cols = 1;
        self.context_menu(&bg, Self::grid_menu);
        if let Some((pos, double)) = clicked {
            self.click_photo(ui, pos, double);
        }
    }
}
