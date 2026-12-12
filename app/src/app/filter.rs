//! The Filter panel: facets (file type, rating, label, keywords, dates, camera,
//! lens, exposure) with the number of photos for each value. Values of one facet add up (OR),
//! facets narrow each other (AND); keywords can be required all together.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use egui::{RichText, ScrollArea, Ui};

use super::App;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facet {
    Kind,
    Rating,
    Label,
    Keywords,
    Created,
    Modified,
    Camera,
    Lens,
    Iso,
    Focal,
    Aperture,
    Shutter,
    /// Servers the photo was sent to.
    Sent,
}

impl Facet {
    const ALL: [Facet; 13] = [Facet::Kind, Facet::Rating, Facet::Label, Facet::Keywords, Facet::Sent, Facet::Created, Facet::Modified, Facet::Camera, Facet::Lens, Facet::Iso, Facet::Focal, Facet::Aperture, Facet::Shutter];

    pub fn from_id(s: &str) -> Option<Facet> {
        Some(match s {
            "kind" => Facet::Kind,
            "rating" => Facet::Rating,
            "label" => Facet::Label,
            "keywords" => Facet::Keywords,
            "created" => Facet::Created,
            "modified" => Facet::Modified,
            "camera" => Facet::Camera,
            "lens" => Facet::Lens,
            "iso" => Facet::Iso,
            "focal" => Facet::Focal,
            "aperture" => Facet::Aperture,
            "shutter" => Facet::Shutter,
            "sent" => Facet::Sent,
            _ => return None,
        })
    }

    fn title(self) -> &'static str {
        match self {
            Facet::Kind => tx!("Tipo file", "File type"),
            Facet::Rating => tx!("Valutazioni", "Ratings"),
            Facet::Label => tx!("Etichette", "Labels"),
            Facet::Keywords => tx!("Parole chiave", "Keywords"),
            Facet::Created => tx!("Data di creazione", "Date created"),
            Facet::Modified => tx!("Data di modifica", "Date modified"),
            Facet::Camera => tx!("Fotocamera", "Camera"),
            Facet::Lens => tx!("Obiettivo", "Lens"),
            Facet::Iso => "ISO",
            Facet::Focal => tx!("Lunghezza focale", "Focal length"),
            Facet::Aperture => tx!("Diaframma", "Aperture"),
            Facet::Shutter => tx!("Tempo di esposizione", "Exposure time"),
            Facet::Sent => tx!("Invii", "Sent"),
        }
    }
}

#[derive(Default)]
pub struct Facets {
    pub sel: BTreeMap<Facet, BTreeSet<String>>,
    /// Keep the filter when another folder opens (the pin button).
    pub pinned: bool,
    /// All chosen keywords must be present (instead of any of them).
    pub keywords_all: bool,
    cache: Option<(f64, u64, Counts)>,
    expanded: BTreeSet<Facet>,
}

type Counts = BTreeMap<Facet, Vec<(String, usize)>>;

impl Facets {
    pub fn active(&self) -> bool {
        self.sel.values().any(|s| !s.is_empty())
    }

    pub fn clear(&mut self) {
        self.sel.clear();
        self.cache = None;
    }
}

/// UTC day of a file time, "YYYY-MM-DD".
fn day_of(t: std::time::SystemTime) -> Option<String> {
    let secs = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

impl App {
    /// "facet <name> <value>": toggles a value of the Filter panel (scripts, remote control).
    pub(super) fn facet_toggle(&mut self, arg: &str) -> Result<(), String> {
        let (name, value) = arg.split_once(' ').ok_or("facet <kind|rating|label|keywords|sent|created|modified|camera|lens|iso|focal|aperture|shutter> <valore>")?;
        let f = Facet::from_id(name).ok_or_else(|| tf!("filtro sconosciuto: {name}", "unknown facet: {name}"))?;
        let set = self.facets.sel.entry(f).or_default();
        if !set.remove(value) {
            set.insert(value.to_string());
        }
        self.facets.cache = None;
        self.rebuild_view();
        self.select_only_cursor();
        Ok(())
    }

    /// The sent marks changed: recount, and refilter when the view depends on them.
    pub(super) fn facets_dirty(&mut self) {
        self.facets.cache = None;
        if self.facets.sel.get(&Facet::Sent).is_some_and(|s| !s.is_empty()) {
            self.rebuild_view();
        }
    }

    /// The values item `idx` has for facet `f` (several for keywords).
    fn facet_values(&self, idx: usize, f: Facet) -> Vec<String> {
        let it = &self.items[idx];
        let e = self.entries.get(&idx);
        let m = self.metas.get(&idx).copied().unwrap_or_default();
        let one = |s: &str| if s.trim().is_empty() { Vec::new() } else { vec![s.trim().to_string()] };
        match f {
            Facet::Kind => {
                let ext = crate::catalog::ext_of(it.display()).to_uppercase();
                let ext = match ext.as_str() {
                    "JPG" | "JPE" => "JPEG".to_string(),
                    "TIF" => "TIFF".to_string(),
                    "HIF" | "HEIF" => "HEIC".to_string(),
                    _ => ext,
                };
                let mut v = vec![ext];
                if it.raw.is_some() && it.jpeg.is_some() {
                    v.push("RAW + JPEG".into());
                }
                v
            }
            Facet::Rating => vec![match m.rating {
                r if r < 0 => tx!("Scartate", "Rejected").to_string(),
                0 => tx!("Nessuna valutazione", "No rating").to_string(),
                r => "★".repeat(r as usize),
            }],
            Facet::Label => vec![m.label.map_or_else(|| tx!("Nessuna etichetta", "No label").to_string(), |l| l.name().to_string())],
            Facet::Keywords => e.map(|e| e.keywords.clone()).unwrap_or_default(),
            Facet::Created => self.dates.get(&idx).and_then(|d| d.get(..10)).map(|d| vec![d.replace(':', "-")]).unwrap_or_default(),
            Facet::Modified => it.modified.and_then(day_of).map(|d| vec![d]).unwrap_or_default(),
            Facet::Camera => e.map(|e| one(&e.camera)).unwrap_or_default(),
            Facet::Lens => e.map(|e| one(&e.lens)).unwrap_or_default(),
            Facet::Iso => e.map(|e| one(&e.iso)).unwrap_or_default(),
            Facet::Focal => e.map(|e| one(&e.focal)).unwrap_or_default(),
            Facet::Aperture => e.map(|e| one(&e.aperture)).unwrap_or_default(),
            Facet::Shutter => e.map(|e| one(&e.shutter)).unwrap_or_default(),
            Facet::Sent => match self.upload.sent_names(it.display()) {
                v if v.is_empty() => vec![tx!("Non inviata", "Not sent").to_string()],
                v => v.into_iter().map(|n| tf!("Inviata a {n}", "Sent to {n}")).collect(),
            },
        }
    }

    /// True when `idx` matches every facet with a choice, `except` aside (for its counts).
    pub(super) fn facets_pass(&self, idx: usize, except: Option<Facet>) -> bool {
        for (&f, chosen) in &self.facets.sel {
            if chosen.is_empty() || Some(f) == except {
                continue;
            }
            let vals = self.facet_values(idx, f);
            let ok = if f == Facet::Keywords && self.facets.keywords_all { chosen.iter().all(|c| vals.contains(c)) } else { vals.iter().any(|v| chosen.contains(v)) };
            if !ok {
                return false;
            }
        }
        true
    }

    /// Counts for every facet: photos that pass all the other filters, by value.
    fn facet_counts(&self) -> Counts {
        let base: Vec<usize> = (0..self.items.len()).filter(|&i| self.quick_match(i) && (!self.tag_filter || self.metas.get(&i).is_some_and(|m| m.tagged))).collect();
        let rejected = tx!("Scartate", "Rejected");
        let mut out = Counts::new();
        for f in Facet::ALL {
            let mut c: HashMap<String, usize> = HashMap::new();
            for &i in &base {
                if !self.facets_pass(i, Some(f)) {
                    continue;
                }
                for v in self.facet_values(i, f) {
                    *c.entry(v).or_default() += 1;
                }
            }
            let mut v: Vec<(String, usize)> = c.into_iter().collect();
            match f {
                Facet::Created | Facet::Modified => v.sort_by(|a, b| b.0.cmp(&a.0)),
                Facet::Rating => v.sort_by_key(|(k, _)| if k.starts_with('★') { k.chars().count() as i32 } else if k == rejected { -1 } else { 0 }),
                Facet::Label => v.sort_by(|a, b| a.0.cmp(&b.0)),
                _ => v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0))),
            }
            out.insert(f, v);
        }
        out
    }

    pub(super) fn filter_pane(&mut self, ui: &mut Ui) {
        // Counts are refreshed when the choice changes, else twice a second at most.
        let now = ui.input(|i| i.time);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.items.len().hash(&mut h);
            self.entries.len().hash(&mut h);
            self.facets.sel.hash(&mut h);
            self.facets.keywords_all.hash(&mut h);
            self.quick.hash(&mut h);
            self.tag_filter.hash(&mut h);
            h.finish()
        };
        let stale = self.facets.cache.as_ref().is_none_or(|(t, k, _)| *k != key || now - t > 0.5);
        if stale {
            let counts = self.facet_counts();
            self.facets.cache = Some((now, key, counts));
        }
        let counts = self.facets.cache.as_ref().map(|c| c.2.clone()).unwrap_or_default();
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui.add_enabled(self.facets.active() || self.tag_filter, egui::Button::new(tx!("Azzera filtro", "Clear filter"))).clicked() {
                self.facets.clear();
                self.tag_filter = false;
                changed = true;
            }
            ui.checkbox(&mut self.facets.pinned, tx!("Mantieni", "Keep")).on_hover_text(tx!("Mantieni il filtro quando apri un'altra cartella", "Keep the filter when another folder opens"));
        });
        if ui.checkbox(&mut self.tag_filter, tx!("Solo foto con tag", "Tagged photos only")).changed() {
            changed = true;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for f in Facet::ALL {
                let values = counts.get(&f).cloned().unwrap_or_default();
                let chosen = self.facets.sel.get(&f).cloned().unwrap_or_default();
                // A facet with a single value tells nothing, unless it is in use.
                let useful = values.len() > 1 || !chosen.is_empty() || matches!(f, Facet::Rating | Facet::Label);
                if values.is_empty() || !useful {
                    continue;
                }
                let title = if chosen.is_empty() { f.title().to_string() } else { format!("{} ({})", f.title(), chosen.len()) };
                let open_default = matches!(f, Facet::Kind | Facet::Rating | Facet::Label | Facet::Keywords | Facet::Created);
                egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("facet", f)).default_open(open_default).show(ui, |ui| {
                    let all = self.facets.expanded.contains(&f);
                    let limit = if all { usize::MAX } else { 12 };
                    for (v, n) in values.iter().take(limit) {
                        let mut on = chosen.contains(v);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut on, v.as_str()).changed() {
                                let set = self.facets.sel.entry(f).or_default();
                                if on {
                                    set.insert(v.clone());
                                } else {
                                    set.remove(v);
                                }
                                changed = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(n.to_string()).color(theme::TEXT_DIM()));
                            });
                        });
                    }
                    if values.len() > 12 {
                        let label = if all { tx!("Mostra meno", "Show fewer").to_string() } else { tf!("Mostra tutti ({})", "Show all ({})", values.len()) };
                        if ui.small_button(label).clicked() {
                            if all {
                                self.facets.expanded.remove(&f);
                            } else {
                                self.facets.expanded.insert(f);
                            }
                        }
                    }
                    if f == Facet::Keywords && chosen.len() > 1 && ui.checkbox(&mut self.facets.keywords_all, tx!("Tutte le parole chiave scelte (AND)", "All chosen keywords (AND)")).changed() {
                        changed = true;
                    }
                });
            }
            if self.entries.len() < self.items.len() && !self.items.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(tf!("Lettura metadati: {} di {}", "Reading metadata: {} of {}", self.entries.len(), self.items.len())).small().color(theme::TEXT_DIM()));
            }
        });
        if changed {
            self.facets.cache = None;
            self.rebuild_view();
            self.select_only_cursor();
            self.scroll_grid = true;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn days() {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_783_000_000);
        assert_eq!(super::day_of(t).as_deref(), Some("2026-07-02"));
        assert_eq!(super::day_of(std::time::UNIX_EPOCH).as_deref(), Some("1970-01-01"));
    }
}
