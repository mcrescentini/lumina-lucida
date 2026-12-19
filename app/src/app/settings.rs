//! Settings window (Cmd+,), "save workspace" dialog and the diagnostic report.

use egui::{Key, RichText};

use super::App;
use crate::theme;

impl App {
    /// Settings (Cmd+,): the options that used to sit inside the View menu.
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if self.workspace.save_open {
            let mut open = true;
            let mut done = false;
            egui::Window::new(tx!("Salva spazio di lavoro", "Save workspace")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.workspace.save_name).hint_text(tx!("nome", "name")));
                r.request_focus();
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (ui.add_enabled(!self.workspace.save_name.trim().is_empty(), egui::Button::new(tx!("Salva", "Save"))).clicked() || enter) && !self.workspace.save_name.trim().is_empty() {
                    let name = self.workspace.save_name.trim().to_string();
                    self.prefs.workspaces.retain(|w| w.name != name);
                    let w = self.current_workspace(name);
                    self.prefs.workspaces.push(w);
                    self.workspace.save_name.clear();
                    done = true;
                }
                if !self.prefs.workspaces.is_empty() && ui.button(tx!("Elimina i miei spazi", "Delete my workspaces")).clicked() {
                    self.prefs.workspaces.clear();
                }
            });
            if !open || done {
                self.workspace.save_open = false;
            }
        }
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new(tx!("Impostazioni", "Settings")).open(&mut open).collapsible(false).default_width(460.0).show(ctx, |ui| {
            ui.heading(tx!("Aspetto", "Appearance"));
            if ui.checkbox(&mut self.prefs.light_theme, tx!("Tema chiaro", "Light theme")).changed() {
                crate::theme::apply_theme(ui.ctx(), self.prefs.light_theme);
            }
            ui.checkbox(&mut self.prefs.monitor_color, tx!("Colori del monitor (profilo ICC)", "Monitor colours (ICC profile)")).on_hover_text(tx!("Converte le foto nel profilo dello schermo su cui si trova la finestra", "Converts photos to the profile of the display the window is on"));
            ui.horizontal(|ui| {
                ui.label(tx!("Lingua", "Language"));
                let before = self.prefs.language.clone();
                ui.radio_value(&mut self.prefs.language, "auto".to_string(), tx!("Automatica", "Automatic"));
                ui.radio_value(&mut self.prefs.language, "it".to_string(), "Italiano");
                ui.radio_value(&mut self.prefs.language, "en".to_string(), "English");
                if before != self.prefs.language {
                    crate::i18n::set_english(match self.prefs.language.as_str() {
                        "en" => true,
                        "it" => false,
                        _ => !crate::i18n::system_is_italian(),
                    });
                }
            });
            ui.separator();
            ui.heading(tx!("Visore", "Viewer"));
            ui.horizontal(|ui| {
                ui.label("Overlay");
                ui.radio_value(&mut self.prefs.osd_level, 0, tx!("Nessuno", "None"));
                ui.radio_value(&mut self.prefs.osd_level, 1, tx!("Nome e posizione", "Name and position"));
                ui.radio_value(&mut self.prefs.osd_level, 2, tx!("Modello", "Template"));
            });
            ui.add(egui::TextEdit::singleline(&mut self.prefs.osd_template).desired_width(f32::INFINITY)).on_hover_text(super::view::OSD_HELP);
            ui.horizontal(|ui| {
                ui.label("Slideshow");
                ui.add(egui::Slider::new(&mut self.prefs.slide_secs, 1.0..=20.0).text(tx!("secondi", "seconds")));
                ui.checkbox(&mut self.prefs.slide_random, tx!("Ordine casuale", "Random order"));
            });
            ui.checkbox(&mut self.prefs.auto_advance, tx!("Dopo stelle/etichetta passa alla foto successiva", "Move to the next photo after a rating/label"));
            ui.separator();
            ui.heading(tx!("Aggiornamenti", "Updates"));
            ui.checkbox(&mut self.prefs.check_updates, tx!("Controlla gli aggiornamenti all'avvio", "Check for updates at startup"));
            ui.horizontal(|ui| {
                ui.label(tx!("Indirizzo", "Address"));
                ui.add(egui::TextEdit::singleline(&mut self.prefs.update_url).hint_text(tx!("GitHub (predefinito)", "GitHub (default)")).desired_width(280.0));
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(tx!("Editor esterni…", "External editors…")).clicked() {
                    self.files.editors_open = true;
                }
                if ui.button(tx!("Scorciatoie da tastiera…", "Keyboard shortcuts…")).clicked() {
                    self.workspace.shortcuts_open = true;
                }
            });
            ui.label(RichText::new(tf!("Impostazioni salvate in {}", "Settings saved in {}", crate::paths::config_dir().map(|d| d.display().to_string()).unwrap_or_default())).small().color(theme::TEXT_DIM()));
        });
        if !open {
            self.settings_open = false;
        }
    }

    /// Text for an issue report: version, system, display, folder size. No paths or personal data.
    pub(super) fn diagnostics(&self) -> String {
        let display = self.display_now.and_then(|(id, _)| self.displays.iter().find(|d| d.id == id)).and_then(|d| d.profile_name.clone()).unwrap_or_else(|| "sRGB".into());
        format!(
            "Lucida {} (build {} {})\nOS: {} {}\nLanguage: {}\nDisplay profile: {display}\nPhotos in folder: {}\nPortable: {}",
            env!("CARGO_PKG_VERSION"),
            env!("LUCIDA_COMMIT"),
            env!("LUCIDA_BUILD_DATE"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.prefs.language,
            self.items.len(),
            crate::paths::is_portable()
        )
    }
}
