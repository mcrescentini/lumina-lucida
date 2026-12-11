//! Phase 8 UI: map with photo markers, geotagging (click or GPX track), capture time correction,
//! EXIF date → file date, place names from GPS.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

use super::App;
use crate::geo::{self, Gps};
use crate::iptc::{Edit, Mode};
use crate::writer::{Change, Job};
use crate::{similar, theme};

type TileKey = (u32, u32, u32);

pub struct MapUi {
    center: (f64, f64),
    zoom: f64,
    fitted_epoch: u64,
    tiles: HashMap<TileKey, egui::TextureHandle>,
    pending: HashSet<TileKey>,
    failed: HashSet<TileKey>,
    req_tx: Sender<TileKey>,
    res_rx: Receiver<(TileKey, Result<egui::ColorImage, String>)>,
    pub gpx_open: bool,
    gpx_path: Option<PathBuf>,
    gpx_offset_h: f32,
    gpx_gap_min: f32,
    pub time_open: bool,
    shift: [i64; 4],
    geocode_rx: Option<Receiver<String>>,
    last_error: Option<String>,
}

impl MapUi {
    pub fn new(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = unbounded::<TileKey>();
        let (res_tx, res_rx) = unbounded();
        for _ in 0..2 {
            let req_rx = req_rx.clone();
            let res_tx = res_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for (z, x, y) in req_rx {
                    let r = geo::tile(z, x, y).and_then(|p| {
                        let img = image::open(&p).map_err(|e| e.to_string())?.to_rgba8();
                        Ok(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
                    });
                    if res_tx.send(((z, x, y), r)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self {
            center: (45.0, 10.0),
            zoom: 4.0,
            fitted_epoch: 0,
            tiles: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            req_tx,
            res_rx,
            gpx_open: false,
            gpx_path: None,
            gpx_offset_h: 0.0,
            gpx_gap_min: 5.0,
            time_open: false,
            shift: [0; 4],
            geocode_rx: None,
            last_error: None,
        }
    }
}

impl App {
    fn write_gps_date(&mut self, idx: usize, date: Option<String>, gps: Option<Option<Gps>>) {
        self.pending_writes += 1;
        self.note_sidecar(idx);
        self.writer.send(Job { epoch: self.epoch, targets: self.items[idx].write_targets(), change: Change::default(), iptc: Vec::new(), item: None, seq: 0, date, gps });
    }

    fn geotag_targets(&mut self, g: Gps) {
        let t = self.edit_targets();
        for &idx in &t {
            self.gps.insert(idx, g);
            self.write_gps_date(idx, None, Some(Some(g)));
        }
        self.status = tf!("Posizione scritta su {} foto", "Location written to {} photos", t.len());
    }

    pub(super) fn map_tab(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        while let Ok((k, r)) = self.map.res_rx.try_recv() {
            self.map.pending.remove(&k);
            match r {
                Ok(img) => {
                    self.map.tiles.insert(k, ctx.load_texture(format!("tile-{k:?}"), img, egui::TextureOptions::LINEAR));
                }
                Err(e) => {
                    self.map.failed.insert(k);
                    self.map.last_error = Some(e);
                }
            }
        }
        // Fit the map to the folder's photos the first time it is shown.
        if self.map.fitted_epoch != self.epoch && !self.gps.is_empty() {
            self.map.fitted_epoch = self.epoch;
            let (mut a, mut b) = ((90.0f64, 180.0f64), (-90.0f64, -180.0f64));
            for g in self.gps.values() {
                a = (a.0.min(g.lat), a.1.min(g.lon));
                b = (b.0.max(g.lat), b.1.max(g.lon));
            }
            self.map.center = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let span = (b.0 - a.0).max(b.1 - a.1).max(0.002);
            self.map.zoom = (360.0 / span).log2().clamp(2.0, 17.0) - 0.5;
        }
        let cur = self.current();
        if let Some(c) = cur
            && let Some(g) = self.gps.get(&c)
        {
            ui.label(RichText::new(format!("{:.5}, {:.5}{}", g.lat, g.lon, g.dir.map(|d| tf!("  ·  direzione {d:.0}°", "  ·  direction {d:.0}°")).unwrap_or_default())).small());
        } else {
            ui.label(RichText::new(tx!("Foto senza posizione · clic destro sulla mappa per geotaggare", "Photo without location · right-click the map to geotag")).small().color(theme::TEXT_DIM()));
        }
        let h = (ui.available_height() - 120.0).max(200.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_gray(40));
        let z = self.map.zoom;
        let zi = z.floor().clamp(0.0, 19.0) as u32;
        let scale = 2f64.powf(z - f64::from(zi));
        let (cx, cy) = geo::to_world(self.map.center.0, self.map.center.1, f64::from(zi));
        let to_screen = |wx: f64, wy: f64| -> Pos2 { pos2(rect.center().x + ((wx - cx) * scale) as f32, rect.center().y + ((wy - cy) * scale) as f32) };
        let tile_px = 256.0 * scale;
        let n = 1u32 << zi;
        let x0 = ((cx - f64::from(rect.width()) / 2.0 / scale) / 256.0).floor() as i64;
        let x1 = ((cx + f64::from(rect.width()) / 2.0 / scale) / 256.0).floor() as i64;
        let y0 = ((cy - f64::from(rect.height()) / 2.0 / scale) / 256.0).floor().max(0.0) as i64;
        let y1 = ((cy + f64::from(rect.height()) / 2.0 / scale) / 256.0).floor().min(f64::from(n) - 1.0) as i64;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let wx = tx.rem_euclid(i64::from(n)) as u32;
                let k = (zi, wx, ty as u32);
                let min = to_screen(tx as f64 * 256.0, ty as f64 * 256.0);
                let r = Rect::from_min_size(min, vec2(tile_px as f32, tile_px as f32));
                if let Some(t) = self.map.tiles.get(&k) {
                    painter.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                } else if !self.map.failed.contains(&k) && self.map.pending.insert(k) {
                    let _ = self.map.req_tx.send(k);
                }
            }
        }
        // Markers.
        let mut hit: Option<(usize, f32)> = None;
        let pointer = resp.hover_pos();
        for (&idx, g) in &self.gps {
            let (wx, wy) = geo::to_world(g.lat, g.lon, f64::from(zi));
            let p = to_screen(wx, wy);
            if !rect.contains(p) {
                continue;
            }
            let is_cur = Some(idx) == cur;
            if is_cur {
                if let Some(d) = g.dir {
                    let a = (d - 90.0).to_radians();
                    painter.line_segment([p, p + vec2(a.cos(), a.sin()) * 26.0], Stroke::new(2.5, theme::ACCENT()));
                }
                painter.circle(p, 7.0, theme::ACCENT(), Stroke::new(2.0, Color32::WHITE));
            } else {
                let sel = self.selection.contains(&idx);
                painter.circle(p, 4.5, if sel { theme::STAR() } else { Color32::from_rgb(230, 80, 60) }, Stroke::new(1.0, Color32::WHITE));
            }
            if let Some(pp) = pointer {
                let d = pp.distance(p);
                if d < 9.0 && hit.is_none_or(|(_, bd)| d < bd) {
                    hit = Some((idx, d));
                }
            }
        }
        painter.text(rect.right_bottom() + vec2(-4.0, -2.0), Align2::RIGHT_BOTTOM, "© OpenStreetMap", FontId::proportional(9.0), Color32::from_black_alpha(200));
        // Interaction.
        if resp.dragged() {
            let d = resp.drag_delta();
            let (lat, lon) = geo::from_world(cx - f64::from(d.x) / scale, cy - f64::from(d.y) / scale, f64::from(zi));
            self.map.center = (lat, lon);
        }
        if resp.hovered() {
            let s = ui.input(|i| i.smooth_scroll_delta.y + (i.zoom_delta() - 1.0) * 200.0);
            if s.abs() > 0.1 {
                self.map.zoom = (self.map.zoom + f64::from(s) / 200.0).clamp(1.0, 19.0);
            }
        }
        if let Some((idx, _)) = hit {
            resp.clone().on_hover_text(&self.items[idx].name);
            if resp.clicked()
                && let Some(pos) = self.view.iter().position(|&i| i == idx)
            {
                self.move_cursor(pos as isize, false);
            }
        }
        let n_targets = self.edit_targets().len();
        let click_world = resp.interact_pointer_pos().map(|p| geo::from_world(cx + f64::from(p.x - rect.center().x) / scale, cy + f64::from(p.y - rect.center().y) / scale, f64::from(zi)));
        resp.context_menu(|ui| {
            if let Some((lat, lon)) = click_world {
                if ui.button(tf!("Geotagga qui {n_targets} foto", "Geotag {n_targets} photos here")).clicked() {
                    self.geotag_targets(Gps { lat, lon, dir: None });
                    ui.close();
                }
                if ui.button(tx!("Centra qui", "Centre here")).clicked() {
                    self.map.center = (lat, lon);
                    ui.close();
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(tx!("Traccia GPX…", "GPX track…")).clicked() {
                self.map.gpx_open = true;
            }
            if ui.button(tx!("Correggi ora…", "Fix time…")).clicked() {
                self.map.time_open = true;
            }
            if ui.add_enabled(self.map.geocode_rx.is_none(), egui::Button::new(tx!("Luogo da GPS", "Place from GPS"))).on_hover_text(tx!("Compila città, regione e paese (OpenStreetMap Nominatim)", "Fill in city, region and country (OpenStreetMap Nominatim)")).clicked() {
                self.geocode_targets();
            }
            if ui.button(tx!("Rimuovi posizione", "Remove location")).clicked() {
                for idx in self.edit_targets() {
                    self.gps.remove(&idx);
                    self.write_gps_date(idx, None, Some(None));
                }
            }
        });
        if let Some(e) = &self.map.last_error {
            ui.label(RichText::new(tf!("Mappa non disponibile: {e}", "Map not available: {e}")).small().color(theme::TEXT_DIM()));
        }
        if let Some(rx) = &self.map.geocode_rx {
            while let Ok(msg) = rx.try_recv() {
                self.status = msg;
            }
            if rx.is_empty() && self.status.starts_with("Luogo compilato") {
                self.map.geocode_rx = None;
            }
        }
    }

    fn geocode_targets(&mut self) {
        let jobs: Vec<(usize, Gps)> = self.edit_targets().into_iter().filter_map(|i| self.gps.get(&i).map(|g| (i, *g))).collect();
        if jobs.is_empty() {
            self.status = tx!("Nessuna foto selezionata con posizione GPS", "No selected photo with a GPS location").into();
            return;
        }
        let (tx, rx) = unbounded();
        self.map.geocode_rx = Some(rx);
        let items: Vec<_> = jobs.iter().map(|(i, _)| self.items[*i].clone()).collect();
        let writer_jobs = self.writer_handle();
        let epoch = self.epoch;
        let ctx = self.ctx.clone();
        self.pending_writes += jobs.len();
        std::thread::spawn(move || {
            let mut cache: HashMap<(i64, i64), geo::Place> = HashMap::new();
            for ((_, g), item) in jobs.iter().zip(items) {
                let key = ((g.lat * 1000.0) as i64, (g.lon * 1000.0) as i64);
                let place = match cache.get(&key) {
                    Some(p) => Ok(p.clone()),
                    None => {
                        std::thread::sleep(std::time::Duration::from_millis(1100));
                        geo::reverse(g.lat, g.lon)
                    }
                };
                match place {
                    Ok(p) => {
                        cache.insert(key, p.clone());
                        let edits = [("sublocation", &p.sublocation), ("city", &p.city), ("state", &p.state), ("country", &p.country), ("country_code", &p.country_code)]
                            .into_iter()
                            .filter(|(_, v)| !v.is_empty())
                            .map(|(f, v)| Edit { field: f.into(), mode: Mode::Replace, text: v.clone() })
                            .collect();
                        let _ = writer_jobs.send(Job { epoch, targets: item.write_targets(), change: Change::default(), iptc: edits, item: None, seq: 0, date: None, gps: None });
                        let _ = tx.send(tf!("Luogo: {} {}", "Place: {} {}", p.city, p.country));
                    }
                    Err(e) => {
                        let _ = tx.send(tf!("Geocodifica non riuscita: {e}", "Geocoding failed: {e}"));
                    }
                }
                ctx.request_repaint();
            }
            let _ = tx.send(tf!("Luogo compilato per {} foto", "Place filled in for {} photos", jobs.len()));
            ctx.request_repaint();
        });
    }

    pub(super) fn geo_windows(&mut self, ctx: &egui::Context) {
        self.gpx_window(ctx);
        self.time_window(ctx);
    }

    fn gpx_window(&mut self, ctx: &egui::Context) {
        if !self.map.gpx_open {
            return;
        }
        let mut open = true;
        let mut apply = false;
        egui::Window::new(tx!("Geotag da traccia GPX", "Geotag from GPX track")).open(&mut open).default_width(440.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(self.map.gpx_path.as_ref().map_or(tx!("Nessun file", "No file").to_string(), |p| p.display().to_string()));
                if ui.button(tx!("Scegli GPX…", "Choose GPX…")).clicked() {
                    self.map.gpx_path = rfd::FileDialog::new().add_filter("GPX", &["gpx"]).pick_file();
                }
            });
            ui.add(egui::Slider::new(&mut self.map.gpx_offset_h, -14.0..=14.0).step_by(0.5).text(tx!("ore: orologio fotocamera rispetto a UTC", "hours: camera clock relative to UTC")));
            ui.label(RichText::new(tx!("Esempio: fotocamera regolata sull'ora italiana estiva = +2", "Example: camera set to Central European Summer Time = +2")).small().color(theme::TEXT_DIM()));
            ui.add(egui::Slider::new(&mut self.map.gpx_gap_min, 1.0..=60.0).text(tx!("minuti massimi tra due punti", "maximum minutes between two points")));
            let n = self.edit_targets().len();
            if ui.add_enabled(self.map.gpx_path.is_some(), egui::Button::new(tf!("Applica a {n} foto", "Apply to {n} photos")).fill(theme::ACCENT())).clicked() {
                apply = true;
            }
        });
        if apply && let Some(p) = self.map.gpx_path.clone() {
            match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| geo::parse_gpx(&t)) {
                Ok(track) => {
                    let offset = (self.map.gpx_offset_h * 3600.0) as i64;
                    let gap = (self.map.gpx_gap_min * 60.0) as i64;
                    let (mut ok, mut miss) = (0, 0);
                    for idx in self.edit_targets() {
                        let pos = self.dates.get(&idx).and_then(|d| similar::date_secs(d)).and_then(|t| geo::locate(&track, t - offset, gap));
                        match pos {
                            Some((lat, lon)) => {
                                let g = Gps { lat, lon, dir: None };
                                self.gps.insert(idx, g);
                                self.write_gps_date(idx, None, Some(Some(g)));
                                ok += 1;
                            }
                            None => miss += 1,
                        }
                    }
                    self.status = tf!("Geotag: {ok} foto posizionate, {miss} fuori dalla traccia", "Geotag: {ok} photos placed, {miss} outside the track");
                    self.map.fitted_epoch = 0;
                }
                Err(e) => self.status = format!("GPX: {e}"),
            }
        }
        if !open {
            self.map.gpx_open = false;
        }
    }

    fn time_window(&mut self, ctx: &egui::Context) {
        if !self.map.time_open {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut to_file = false;
        let targets = self.edit_targets();
        let first = targets.first().and_then(|i| self.dates.get(i)).cloned();
        let delta = self.map.shift[0] * 86_400 + self.map.shift[1] * 3600 + self.map.shift[2] * 60 + self.map.shift[3];
        egui::Window::new(tx!("Correggi data e ora di scatto", "Fix capture date and time")).open(&mut open).default_width(420.0).show(ctx, |ui| {
            ui.label(tf!("{} foto selezionate", "{} photos selected", targets.len()));
            egui::Grid::new("shift").num_columns(2).show(ui, |ui| {
                for (i, l) in [tx!("Giorni", "Days"), tx!("Ore", "Hours"), tx!("Minuti", "Minutes"), tx!("Secondi", "Seconds")].iter().enumerate() {
                    ui.label(*l);
                    ui.add(egui::DragValue::new(&mut self.map.shift[i]).range(-9999..=9999));
                    ui.end_row();
                }
            });
            if let Some(d) = &first {
                ui.label(format!("{d}  →  {}", shifted(d, delta).unwrap_or_default()));
            }
            ui.label(RichText::new(tx!("Scrive l'XMP (sidecar o JPEG) e aggiorna anche l'EXIF dei JPEG.", "Writes the XMP (sidecar or JPEG) and also updates the EXIF of JPEGs.")).small().color(theme::TEXT_DIM()));
            ui.horizontal(|ui| {
                if ui.add_enabled(delta != 0, egui::Button::new(tx!("Applica", "Apply")).fill(theme::ACCENT())).clicked() {
                    apply = true;
                }
                if ui.button(tx!("Data di scatto → data del file", "Capture date → file date")).clicked() {
                    to_file = true;
                }
            });
        });
        if apply {
            let mut n = 0;
            for idx in targets.clone() {
                if let Some(new) = self.dates.get(&idx).and_then(|d| shifted(d, delta)) {
                    self.dates.insert(idx, new.clone());
                    self.write_gps_date(idx, Some(new), None);
                    n += 1;
                }
            }
            self.status = tf!("Ora corretta su {n} foto", "Time fixed on {n} photos");
        }
        if to_file {
            let mut n = 0;
            for idx in &targets {
                let Some(t) = self.dates.get(idx).and_then(|d| similar::date_secs(d)) else { continue };
                let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(t.max(0) as u64);
                for f in self.items[*idx].files() {
                    if std::fs::File::options().write(true).open(&f).and_then(|h| h.set_modified(when)).is_ok() {
                        n += 1;
                    }
                }
            }
            self.status = tf!("Data aggiornata su {n} file", "Date updated on {n} files");
        }
        if !open {
            self.map.time_open = false;
        }
    }
}

/// An EXIF date moved by `delta` seconds.
pub fn shifted(d: &str, delta: i64) -> Option<String> {
    let t = similar::date_secs(d)? + delta;
    let days = t.div_euclid(86_400);
    let s = t.rem_euclid(86_400);
    let (y, m, dd) = crate::vars::civil(days);
    Some(format!("{y:04}:{m:02}:{dd:02} {:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60))
}

#[cfg(test)]
mod tests {
    #[test]
    fn shifts_dates_across_midnight_and_years() {
        assert_eq!(super::shifted("2025:12:31 23:30:00", 3600).as_deref(), Some("2026:01:01 00:30:00"));
        assert_eq!(super::shifted("2024:03:01 00:00:10", -20).as_deref(), Some("2024:02:29 23:59:50"));
    }
}
