//! The Filter panel (Bridge's Filter tab): ratings, labels, tag, file kind, stacks, shooting days.

use egui::{Color32, RichText, ScrollArea, Sense, Stroke, Ui, vec2};

use super::{App, KindFilter};
use crate::meta::Label;
use crate::theme;

impl App {
    pub(super) fn filter_pane(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut changed = false;
            ui.label(RichText::new(tx!("VALUTAZIONE", "RATING")).small().color(theme::TEXT_DIM()));
            let mut counts = [0usize; 7];
            for i in 0..self.items.len() {
                let r = self.metas.get(&i).map_or(0, |m| m.rating);
                counts[(r + 1).clamp(0, 6) as usize] += 1;
            }
            let at_least = |r: i8| counts[(r + 1) as usize..].iter().sum::<usize>();
            for (v, txt) in [(0i8, tx!("Tutte", "All")), (1, "★ +"), (2, "★★ +"), (3, "★★★ +"), (4, "★★★★ +"), (5, "★★★★★"), (-1, tx!("Scartate", "Rejected"))] {
                let n = if v < 0 { counts[0] } else if v == 0 { self.items.len() } else { at_least(v) };
                if ui.selectable_label(self.min_rating == v, format!("{txt}   ({n})")).clicked() {
                    self.min_rating = v;
                    changed = true;
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new(tx!("ETICHETTA", "LABEL")).small().color(theme::TEXT_DIM()));
            ui.horizontal_wrapped(|ui| {
                for l in Label::ALL {
                    let on = self.label_filter == Some(l);
                    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    ui.painter().circle_filled(rect.center(), if on { 7.5 } else { 6.0 }, l.color());
                    if on {
                        ui.painter().circle_stroke(rect.center(), 9.0, Stroke::new(1.5, Color32::WHITE));
                    }
                    if resp.on_hover_text(l.name()).clicked() {
                        self.label_filter = if on { None } else { Some(l) };
                        changed = true;
                    }
                }
            });
            if ui.checkbox(&mut self.tag_filter, tx!("Solo foto con tag", "Tagged photos only")).changed() {
                changed = true;
            }
            ui.add_space(8.0);
            ui.label(RichText::new(tx!("TIPO FILE", "FILE TYPE")).small().color(theme::TEXT_DIM()));
            for k in KindFilter::ALL {
                if ui.radio_value(&mut self.kind_filter, k, k.label()).changed() {
                    changed = true;
                }
            }
            if ui.checkbox(&mut self.stacks, tx!("Raggruppa raffiche in pile", "Group bursts into stacks")).changed() {
                changed = true;
            }
            if changed {
                self.rebuild_view();
                self.select_only_cursor();
                self.scroll_grid = true;
            }
            self.days_panel(ui);
        });
    }
}
