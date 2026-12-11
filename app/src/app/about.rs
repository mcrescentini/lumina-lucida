//! The About window: Lucida, who made it (Rootlabs), licence, credits.

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui, vec2};

use super::App;
use crate::theme;

/// Rootlabs brand colours (from the logo).
const LIME: Color32 = Color32::from_rgb(0xD6, 0xF4, 0x5B);
const INK: Color32 = Color32::from_rgb(0x0C, 0x0D, 0x0B);
const SITE: &str = "https://rootlabs.it/";

/// A PNG bundled in the binary as a texture, decoded once and kept in egui's memory.
fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("about-tex", name));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    let t = ctx.load_texture(name, ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    Some(t)
}

fn open_site() {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(cmd).arg(SITE).spawn();
}

fn dim(s: impl Into<String>) -> RichText {
    RichText::new(s.into()).small().color(theme::TEXT_DIM())
}

impl App {
    pub(super) fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let icon = texture(ctx, "lucida", include_bytes!("../../../assets/icon-256.png"));
        let logo = texture(ctx, "rootlabs", include_bytes!("../../../assets/rootlabs.png"));
        let mut open = true;
        egui::Window::new(tx!("Informazioni su Lucida", "About Lucida"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(vec2(440.0, 0.0))
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(t) = &icon {
                        ui.add(egui::Image::new(t).fit_to_exact_size(vec2(96.0, 96.0)));
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Lucida").size(26.0).strong().color(theme::TEXT()));
                    // Version badge, then the exact build (useful in bug reports).
                    let text = tf!("Versione {}", "Version {}", env!("CARGO_PKG_VERSION"));
                    let galley = ui.painter().layout_no_wrap(text, egui::TextStyle::Button.resolve(ui.style()), Color32::WHITE);
                    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(20.0, 6.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(10), theme::ACCENT());
                    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
                    let commit = env!("LUCIDA_COMMIT");
                    let build = if commit.is_empty() { tf!("compilata il {}", "built on {}", env!("LUCIDA_BUILD_DATE")) } else { tf!("build {commit} · {}", "build {commit} · {}", env!("LUCIDA_BUILD_DATE")) };
                    ui.label(dim(build));
                    ui.add_space(4.0);
                    ui.label(tx!("Visualizzatore, selezione e metadati per foto JPEG, RAW e HEIC.", "Viewer, culling and metadata for JPEG, RAW and HEIC photos."));
                    ui.label(dim(tx!("Interamente in Rust · macOS, Windows, Linux", "Entirely in Rust · macOS, Windows, Linux")));
                });
                ui.add_space(14.0);
                self.maker_card(ui, logo.as_ref());
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tx!("© 2026 Rootlabs · Licenza GNU GPL v3 o successiva", "© 2026 Rootlabs · GNU GPL v3 or later")).strong());
                    ui.label(dim(tx!(
                        "Software libero: puoi usarlo, ridistribuirlo e modificarlo secondo la GPL. È fornito senza alcuna garanzia.",
                        "Free software: you may use, redistribute and modify it under the GPL. It comes with no warranty."
                    )));
                });
                ui.add_space(8.0);
                egui::CollapsingHeader::new(tx!("Riconoscimenti", "Credits")).show(ui, |ui| {
                    for line in [
                        tx!("Decoder RAW, gestione colore, codec e lettore PSD da PhotoSplice (MIT OR Apache-2.0).", "RAW decoder, colour management, codecs and PSD reader from PhotoSplice (MIT OR Apache-2.0)."),
                        tx!("Decoder HEIC: heic-rs (MIT OR Apache-2.0).", "HEIC decoder: heic-rs (MIT OR Apache-2.0)."),
                        tx!("Ispirata al visore Geeqie (nessun codice copiato).", "Inspired by the Geeqie viewer (no code copied)."),
                        tx!("Mappe © OpenStreetMap contributors (ODbL). Geocodifica: Nominatim.", "Maps © OpenStreetMap contributors (ODbL). Geocoding: Nominatim."),
                        tx!("Font Inter e JetBrains Mono (SIL OFL 1.1).", "Inter and JetBrains Mono fonts (SIL OFL 1.1)."),
                        tx!("Elenco completo delle librerie: THIRD-PARTY-NOTICES.md.", "Full list of libraries: THIRD-PARTY-NOTICES.md."),
                        tx!("Adobe, Bridge, Lightroom e Photoshop sono marchi di Adobe Inc.; Photo Mechanic è un marchio di Camera Bits, Inc.; Capture One è un marchio di Capture One A/S. Sono citati solo per indicare la compatibilità dei file: Lucida non è affiliata né approvata da loro.", "Adobe, Bridge, Lightroom and Photoshop are trademarks of Adobe Inc.; Photo Mechanic is a trademark of Camera Bits, Inc.; Capture One is a trademark of Capture One A/S. They are named only to describe file compatibility: Lucida is not affiliated with or endorsed by them."),
                    ] {
                        ui.label(dim(line));
                    }
                    ui.label(dim(tx!("Il nome e il logo Rootlabs sono marchi e non rientrano nella GPL.", "The Rootlabs name and logo are trademarks and are not covered by the GPL.")));
                });
                egui::CollapsingHeader::new(tx!("Sistema e aggiornamenti", "System and updates")).show(ui, |ui| self.about_system(ui));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tx!("Chiudi", "Close")).clicked() {
                        self.about_open = false;
                    }
                });
            });
        if !open {
            self.about_open = false;
        }
    }

    /// "Made by Rootlabs" card, in the brand colours, clickable to the website.
    fn maker_card(&mut self, ui: &mut Ui, logo: Option<&egui::TextureHandle>) {
        let resp = Frame::new()
            .fill(INK)
            .stroke(Stroke::new(1.0, LIME.gamma_multiply(0.35)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if let Some(t) = logo {
                        ui.add(egui::Image::new(t).fit_to_exact_size(vec2(56.0, 56.0)));
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tx!("REALIZZATA DA", "MADE BY")).small().strong().color(LIME.gamma_multiply(0.8)));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.label(RichText::new("root").size(22.0).strong().color(Color32::WHITE));
                            ui.label(RichText::new("labs").size(22.0).strong().color(LIME));
                        });
                        ui.label(RichText::new(tx!("Reti, dati e software che lavorano per la tua azienda", "Networks, data and software that work for your business")).small().color(Color32::from_gray(190)));
                        ui.add_space(2.0);
                        ui.label(RichText::new("rootlabs.it  ↗").color(LIME).underline());
                    });
                });
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(SITE);
        if resp.clicked() {
            open_site();
        }
    }

    fn about_system(&mut self, ui: &mut Ui) {
        if let Some(d) = self.display_now.and_then(|(id, _)| self.displays.iter().find(|d| d.id == id)) {
            ui.label(dim(tf!("Schermo: {} · profilo {}", "Display: {} · profile {}", d.name, d.profile_name.as_deref().unwrap_or(tx!("sconosciuto", "unknown")))));
        } else {
            ui.label(dim(tx!("Schermo: profilo sRGB (gestione colore del monitor non attiva)", "Display: sRGB profile (monitor colour management off)")));
        }
        let mode = if crate::paths::is_portable() { tx!("portabile", "portable") } else { tx!("standard", "standard") };
        ui.label(dim(tf!("Modalità {mode} · impostazioni in {}", "{mode} mode · settings in {}", crate::paths::config_dir().map(|d| d.display().to_string()).unwrap_or_default())));
        ui.add_space(4.0);
        ui.checkbox(&mut self.prefs.check_updates, tx!("Controlla gli aggiornamenti all'avvio", "Check for updates at startup"));
        ui.horizontal(|ui| {
            ui.label(tx!("Indirizzo", "Address"));
            ui.add(egui::TextEdit::singleline(&mut self.prefs.update_url).hint_text("https://…/latest.json").desired_width(240.0));
            if ui.add_enabled(!self.prefs.update_url.trim().is_empty() && self.update_rx.is_none(), egui::Button::new(tx!("Controlla ora", "Check now"))).clicked() {
                self.start_update_check();
            }
        });
        if let Some(r) = &self.update_found {
            ui.label(RichText::new(tf!("Nuova versione {}: {}", "New version {}: {}", r.version, r.notes)).color(theme::ACCENT()));
            if ui.button(tx!("Scarica", "Download")).clicked() {
                let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" }).arg(&r.url).spawn();
            }
        }
    }
}
