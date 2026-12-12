//! Sending photos to servers: the Upload servers window (profiles, password, connection test,
//! SFTP server key), the queue window and the "already sent" confirmation.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::Receiver;
use egui::{RichText, ScrollArea, Ui};

use super::App;
use crate::theme;
use crate::upload::{self, Auth, Cmd, Conflict, Event, Payload, Profile, Protocol, SentLog, State, Task, Worker, transport};

/// Photos about to be sent where some already went to the same server.
struct Confirm {
    profile: usize,
    idxs: Vec<usize>,
    already: usize,
}

pub struct UploadUi {
    pub profiles: Vec<Profile>,
    worker: Option<Worker>,
    /// The queue as the worker reported it, in order.
    pub tasks: Vec<Task>,
    progress: HashMap<u64, (u64, u64)>,
    pub paused: bool,
    log: Option<Arc<SentLog>>,
    queue_file: Option<PathBuf>,
    /// Profiles each photo of the folder went to, by displayed file.
    pub sent: HashMap<PathBuf, Vec<String>>,
    sent_epoch: Option<u64>,
    pub servers_open: bool,
    pub queue_open: bool,
    selected: usize,
    password: String,
    /// Which profiles have a password in the keychain (asked once per profile, not every frame).
    has_secret: HashMap<String, bool>,
    test_rx: Option<Receiver<Result<String, transport::Error>>>,
    test_result: Option<Result<String, transport::Error>>,
    confirm: Option<Confirm>,
    /// Profile used last, for the repeat command.
    pub last: Option<String>,
    busy: bool,
}

impl UploadUi {
    pub fn new(ctx: &egui::Context) -> Self {
        // Tests never see the user's servers, queue or log.
        let real = !cfg!(test);
        let profiles = upload::profiles_path().filter(|_| real).map(|p| upload::load_profiles(&p)).unwrap_or_default();
        let log = SentLog::default_path().filter(|_| real).and_then(|p| SentLog::open(&p).map_err(|e| log::warn!("sent log: {e}")).ok()).map(Arc::new);
        let queue_file = upload::queue_path().filter(|_| real);
        let queue = queue_file.as_ref().map(|p| upload::load_queue(p)).unwrap_or_default();
        let mut ui = Self {
            profiles,
            worker: None,
            tasks: Vec::new(),
            progress: HashMap::new(),
            paused: false,
            log,
            queue_file,
            sent: HashMap::new(),
            sent_epoch: None,
            servers_open: false,
            queue_open: false,
            selected: 0,
            password: String::new(),
            has_secret: HashMap::new(),
            test_rx: None,
            test_result: None,
            confirm: None,
            last: None,
            busy: false,
        };
        // Photos left in the queue last time: shown, and sent only when the user resumes.
        if !queue.is_empty() {
            ui.tasks = queue.clone();
            ui.paused = queue.iter().any(|t| t.state == State::Waiting);
            ui.start(ctx, queue);
        }
        ui
    }

    fn start(&mut self, ctx: &egui::Context, queue: Vec<Task>) {
        self.worker = Some(Worker::start(queue, self.queue_file.clone(), self.profiles.clone(), self.log.clone(), ctx.clone()));
    }

    fn send(&mut self, ctx: &egui::Context, c: Cmd) {
        if self.worker.is_none() {
            self.start(ctx, Vec::new());
        }
        if let Some(w) = &self.worker {
            let _ = w.tx.send(c);
        }
    }

    fn save_profiles(&mut self) -> Result<(), String> {
        if let Some(w) = &self.worker {
            let _ = w.tx.send(Cmd::Profiles(self.profiles.clone()));
        }
        if cfg!(test) {
            return Ok(());
        }
        match upload::profiles_path() {
            Some(p) => upload::save_profiles(&p, &self.profiles),
            None => Err(tx!("cartella di configurazione non disponibile", "configuration folder not available").into()),
        }
    }

    fn profile_name(&self, id: &str) -> String {
        self.profiles.iter().find(|p| p.id == id).map_or_else(|| tx!("(profilo eliminato)", "(deleted profile)").to_string(), |p| p.name.clone())
    }

    pub fn waiting(&self) -> usize {
        self.tasks.iter().filter(|t| matches!(t.state, State::Waiting | State::Sending)).count()
    }

    /// Names of the servers a photo was sent to.
    pub fn sent_names(&self, path: &std::path::Path) -> Vec<String> {
        self.sent.get(path).map(|ids| ids.iter().map(|id| self.profile_name(id)).collect()).unwrap_or_default()
    }
}

fn state_text(s: &State) -> (String, egui::Color32) {
    match s {
        State::Waiting => (tx!("In attesa", "Waiting").into(), theme::TEXT_DIM()),
        State::Sending => (tx!("Invio…", "Sending…").into(), theme::ACCENT()),
        State::Done => (tx!("Inviata", "Sent").into(), egui::Color32::from_rgb(0x3F, 0xB9, 0x50)),
        State::Skipped => (tx!("Già sul server: saltata", "Already on the server: skipped").into(), theme::TEXT_DIM()),
        State::Failed(e) => (tf!("Non riuscita: {e}", "Failed: {e}"), egui::Color32::from_rgb(0xE5, 0x48, 0x4D)),
    }
}

impl App {
    /// Worker events, the folder's sent marks and the end-of-batch message.
    pub(super) fn upload_tick(&mut self) {
        if self.upload.sent_epoch != Some(self.epoch) {
            self.upload.sent_epoch = Some(self.epoch);
            self.upload.sent.clear();
            if let Some(log) = &self.upload.log {
                for it in &self.items {
                    let recs = log.of(it.display());
                    if !recs.is_empty() {
                        self.upload.sent.insert(it.display().to_path_buf(), recs.into_iter().map(|r| r.profile).collect());
                    }
                }
            }
        }
        let events: Vec<Event> = self.upload.worker.as_ref().map(|w| w.rx.try_iter().collect()).unwrap_or_default();
        let mut sent_any = false;
        for e in events {
            match e {
                Event::Changed(t) => {
                    if t.state != State::Sending {
                        self.upload.progress.remove(&t.id);
                    }
                    match self.upload.tasks.iter_mut().find(|x| x.id == t.id) {
                        Some(x) => *x = *t,
                        None => self.upload.tasks.push(*t),
                    }
                }
                Event::Removed(ids) => self.upload.tasks.retain(|t| !ids.contains(&t.id)),
                Event::Progress { id, sent, total } => {
                    self.upload.progress.insert(id, (sent, total));
                }
                Event::Sent { key, record } => {
                    let v = self.upload.sent.entry(key).or_default();
                    if !v.contains(&record.profile) {
                        v.push(record.profile);
                    }
                    sent_any = true;
                }
                Event::Paused(p) => self.upload.paused = p,
            }
        }
        if sent_any {
            self.facets_dirty();
        }
        let busy = self.upload.waiting() > 0 && !self.upload.paused;
        if busy {
            let done = self.upload.tasks.iter().filter(|t| matches!(t.state, State::Done | State::Skipped)).count();
            let total = self.upload.tasks.len();
            self.status = tf!("Invio in corso: {done} di {total}", "Sending: {done} of {total}");
        } else if self.upload.busy {
            let ok = self.upload.tasks.iter().filter(|t| t.state == State::Done).count();
            let failed = self.upload.tasks.iter().filter(|t| matches!(t.state, State::Failed(_))).count();
            self.status = if failed == 0 {
                tf!("Invio completato: {ok} foto inviate", "Sending complete: {ok} photos sent")
            } else {
                tf!("Invio terminato: {ok} inviate, {failed} non riuscite (Coda di invio)", "Sending finished: {ok} sent, {failed} failed (Upload queue)")
            };
        }
        self.upload.busy = busy;
    }

    /// "upload.send N": the target photos to profile N, asking first when some already went there.
    pub(super) fn upload_send(&mut self, n: usize) -> Result<(), String> {
        let p = self.upload.profiles.get(n).ok_or(tx!("server di invio inesistente", "no such upload server"))?;
        let idxs = self.edit_targets();
        if idxs.is_empty() {
            return Err(tx!("nessuna foto selezionata", "no photo selected").into());
        }
        let already = idxs.iter().filter(|&&i| self.upload.sent.get(self.items[i].display()).is_some_and(|v| v.contains(&p.id))).count();
        if already > 0 {
            self.upload.confirm = Some(Confirm { profile: n, idxs, already });
            return Ok(());
        }
        self.upload_enqueue(n, idxs)
    }

    fn upload_enqueue(&mut self, n: usize, idxs: Vec<usize>) -> Result<(), String> {
        let p = self.upload.profiles.get(n).cloned().ok_or(tx!("server di invio inesistente", "no such upload server"))?;
        if p.host.trim().is_empty() {
            self.upload.servers_open = true;
            self.upload.selected = n;
            return Err(tf!("indica il server di \"{}\"", "set the server of \"{}\"", p.name));
        }
        let export = match &p.payload {
            Payload::Export(name) => {
                let mut o = self.all_export_presets().into_iter().find(|x| &x.name == name).map(|x| x.opts).ok_or_else(|| tf!("preset di export \"{name}\" non trovato", "export preset \"{name}\" not found"))?;
                let edits = if o.template.is_empty() { Vec::new() } else { self.metaui.templates.iter().find(|t| t.name == o.template).map(|t| t.edits.clone()).unwrap_or_default() };
                o.template_edits.clear();
                Some((o, edits))
            }
            Payload::Original { .. } => None,
        };
        let items: Vec<crate::catalog::Item> = idxs.iter().map(|&i| self.items[i].clone()).collect();
        let tasks = upload::tasks_for(&items, &p, export);
        let n_tasks = tasks.len();
        let ctx = self.ctx.clone();
        self.upload.send(&ctx, Cmd::Add(tasks));
        if self.upload.paused {
            self.upload.send(&ctx, Cmd::Pause(false));
        }
        self.upload.last = Some(p.id.clone());
        self.status = tf!("{n_tasks} foto in coda per {}", "{n_tasks} photos queued for {}", p.name);
        Ok(())
    }

    /// Menu entries: one per profile, then the windows.
    pub(super) fn upload_menu(&self, has: bool) -> Vec<super::menu::Node> {
        use super::menu::{Node, item};
        let mut v: Vec<Node> = self.upload.profiles.iter().enumerate().map(|(n, p)| item(format!("upload.send {n}"), p.name.clone(), None, has)).collect();
        if !v.is_empty() {
            v.push(Node::Sep);
        }
        v.push(item("upload.servers", tx!("Server di invio…", "Upload servers…"), None, true));
        v
    }

    /// The command line actions ("upload.…").
    pub(super) fn upload_action(&mut self, id: &str, arg: &str) -> Result<(), String> {
        let ctx = self.ctx.clone();
        match id {
            "upload.send" => self.upload_send(arg.parse().map_err(|_| "upload.send N")?)?,
            "upload.last" => {
                let id = self.upload.last.clone().ok_or(tx!("nessun invio in questa sessione", "nothing sent in this session"))?;
                let n = self.upload.profiles.iter().position(|p| p.id == id).ok_or(tx!("server di invio inesistente", "no such upload server"))?;
                self.upload_send(n)?;
            }
            "upload.servers" => self.upload.servers_open = true,
            "upload.queue" => self.upload.queue_open = true,
            "upload.pause" => self.upload.send(&ctx, Cmd::Pause(true)),
            "upload.resume" => self.upload.send(&ctx, Cmd::Pause(false)),
            "upload.retry" => {
                self.upload.send(&ctx, Cmd::RetryFailed);
                self.upload.send(&ctx, Cmd::Pause(false));
            }
            "upload.clear" => self.upload.send(&ctx, Cmd::ClearFinished),
            "upload.cancel" => self.upload.send(&ctx, Cmd::Cancel(Vec::new())),
            _ => return Err(tf!("azione sconosciuta: {id}", "unknown action: {id}")),
        }
        Ok(())
    }

    pub(super) fn upload_windows(&mut self, ctx: &egui::Context) {
        self.upload_confirm_window(ctx);
        self.upload_queue_window(ctx);
        self.upload_servers_window(ctx);
    }

    fn upload_confirm_window(&mut self, ctx: &egui::Context) {
        let Some(c) = self.upload.confirm.take() else { return };
        let name = self.upload.profiles.get(c.profile).map(|p| p.name.clone()).unwrap_or_default();
        let mut choice = None;
        let mut open = true;
        let mut cancel = false;
        egui::Window::new(tx!("Foto già inviate", "Photos already sent")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label(tf!(
                "{} delle {} foto sono già state inviate a \"{name}\".",
                "{} of the {} photos were already sent to \"{name}\".",
                c.already,
                c.idxs.len()
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tx!("Invia tutte", "Send all")).clicked() {
                    choice = Some(true);
                }
                if c.already < c.idxs.len() && ui.add(egui::Button::new(tx!("Solo quelle non inviate", "Only the ones not sent")).fill(theme::ACCENT())).clicked() {
                    choice = Some(false);
                }
                if ui.button(tx!("Annulla", "Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        let open = open && !cancel;
        match choice {
            Some(all) => {
                let id = self.upload.profiles.get(c.profile).map(|p| p.id.clone()).unwrap_or_default();
                let idxs: Vec<usize> = if all { c.idxs } else { c.idxs.into_iter().filter(|&i| !self.upload.sent.get(self.items[i].display()).is_some_and(|v| v.contains(&id))).collect() };
                if let Err(e) = self.upload_enqueue(c.profile, idxs) {
                    self.status = e;
                }
            }
            None if open => self.upload.confirm = Some(c),
            None => {}
        }
    }

    fn upload_queue_window(&mut self, ctx: &egui::Context) {
        if !self.upload.queue_open {
            return;
        }
        let mut open = true;
        let mut cmds = Vec::new();
        let names: HashMap<String, String> = self.upload.profiles.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
        egui::Window::new(tx!("Coda di invio", "Upload queue")).open(&mut open).default_size([620.0, 420.0]).show(ctx, |ui| {
            let u = &self.upload;
            let waiting = u.tasks.iter().filter(|t| t.state == State::Waiting).count();
            let failed = u.tasks.iter().filter(|t| matches!(t.state, State::Failed(_))).count();
            let finished = u.tasks.iter().filter(|t| matches!(t.state, State::Done | State::Skipped)).count();
            ui.horizontal(|ui| {
                if u.paused {
                    if ui.add_enabled(waiting > 0, egui::Button::new(tx!("Riprendi", "Resume")).fill(theme::ACCENT())).clicked() {
                        cmds.push(Cmd::Pause(false));
                    }
                } else if ui.add_enabled(waiting > 0, egui::Button::new(tx!("Pausa", "Pause"))).clicked() {
                    cmds.push(Cmd::Pause(true));
                }
                if ui.add_enabled(failed > 0, egui::Button::new(tf!("Riprova non riuscite ({failed})", "Retry failed ({failed})"))).clicked() {
                    cmds.push(Cmd::RetryFailed);
                    cmds.push(Cmd::Pause(false));
                }
                if ui.add_enabled(waiting > 0, egui::Button::new(tf!("Annulla in attesa ({waiting})", "Cancel waiting ({waiting})"))).clicked() {
                    cmds.push(Cmd::Cancel(Vec::new()));
                }
                if ui.add_enabled(u.tasks.iter().any(|t| t.state == State::Sending), egui::Button::new(tx!("Ferma foto corrente", "Stop current photo"))).clicked()
                    && let Some(w) = &u.worker
                {
                    w.stop_current.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                if ui.add_enabled(finished > 0, egui::Button::new(tx!("Pulisci completate", "Clear finished"))).clicked() {
                    cmds.push(Cmd::ClearFinished);
                }
            });
            if u.paused && waiting > 0 {
                ui.colored_label(theme::STAR(), tf!("In pausa: {waiting} foto in attesa.", "Paused: {waiting} photos waiting."));
            }
            ui.separator();
            if u.tasks.is_empty() {
                ui.label(RichText::new(tx!("Nessuna foto in coda. Seleziona delle foto e usa File → Invia a.", "Nothing queued. Select photos and use File → Send to.")).color(theme::TEXT_DIM()));
            }
            ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("upload-queue").num_columns(3).striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
                    for t in &u.tasks {
                        ui.label(&t.name);
                        ui.label(RichText::new(names.get(&t.profile).cloned().unwrap_or_default()).color(theme::TEXT_DIM()));
                        let (text, color) = state_text(&t.state);
                        if t.state == State::Sending
                            && let Some(&(sent, total)) = u.progress.get(&t.id)
                        {
                            ui.add(egui::ProgressBar::new(if total > 0 { sent as f32 / total as f32 } else { 0.0 }).desired_width(220.0).text(format!("{:.1} / {:.1} MB", sent as f64 / 1e6, total as f64 / 1e6)));
                        } else {
                            ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
                        }
                        ui.end_row();
                    }
                });
            });
        });
        for c in cmds {
            self.upload.send(ctx, c);
        }
        if !open {
            self.upload.queue_open = false;
        }
    }

    fn upload_servers_window(&mut self, ctx: &egui::Context) {
        if !self.upload.servers_open {
            return;
        }
        if let Some(rx) = &self.upload.test_rx
            && let Ok(r) = rx.try_recv()
        {
            self.upload.test_result = Some(r);
            self.upload.test_rx = None;
        }
        let presets: Vec<String> = self.all_export_presets().into_iter().map(|p| p.name).collect();
        let mut open = true;
        let mut changed = false;
        let mut test = false;
        let mut select: Option<usize> = None;
        let u = &mut self.upload;
        egui::Window::new(tx!("Server di invio", "Upload servers")).open(&mut open).default_size([760.0, 560.0]).show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                // The list.
                ui.vertical(|ui| {
                    ui.set_width(180.0);
                    for (i, p) in u.profiles.iter().enumerate() {
                        let name = if p.name.trim().is_empty() { tx!("(senza nome)", "(no name)").to_string() } else { p.name.clone() };
                        if ui.selectable_label(i == u.selected, name).clicked() && i != u.selected {
                            select = Some(i);
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(tx!("Nuovo", "New")).clicked() {
                            u.profiles.push(Profile { name: tf!("Server {}", "Server {}", u.profiles.len() + 1), ..Default::default() });
                            select = Some(u.profiles.len() - 1);
                            changed = true;
                        }
                        if ui.add_enabled(u.selected < u.profiles.len(), egui::Button::new(tx!("Duplica", "Duplicate"))).clicked() {
                            let mut p = u.profiles[u.selected].clone();
                            p.id = Profile::default().id;
                            p.name = tf!("{} (copia)", "{} (copy)", p.name);
                            u.profiles.push(p);
                            select = Some(u.profiles.len() - 1);
                            changed = true;
                        }
                        if ui.add_enabled(u.selected < u.profiles.len(), egui::Button::new(tx!("Elimina", "Delete"))).clicked() {
                            let p = u.profiles.remove(u.selected);
                            upload::forget_secret(&p.id);
                            select = Some(u.selected.saturating_sub(1));
                            changed = true;
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    let Some(p) = u.profiles.get_mut(u.selected) else {
                        ui.label(RichText::new(tx!("Aggiungi un server con \"Nuovo\".", "Add a server with \"New\".")).color(theme::TEXT_DIM()));
                        return;
                    };
                    changed |= profile_form(ui, p, &presets);
                    ui.separator();
                    // Password: straight to the keychain, never in Lucida's files.
                    let key_auth = p.protocol == Protocol::Sftp && matches!(p.auth, Auth::Key(_));
                    ui.horizontal(|ui| {
                        ui.label(if key_auth { tx!("Passphrase della chiave", "Key passphrase") } else { tx!("Password", "Password") });
                        ui.add(egui::TextEdit::singleline(&mut u.password).password(true).desired_width(200.0));
                        if ui.add_enabled(!u.password.is_empty() || key_auth, egui::Button::new(tx!("Salva", "Save"))).clicked() {
                            match upload::set_secret(&p.id, &u.password) {
                                Ok(true) => u.test_result = Some(Ok(tx!("password salvata nel portachiavi", "password saved in the keychain").into())),
                                Ok(false) => u.test_result = Some(Ok(tx!("portachiavi non disponibile: password tenuta solo fino alla chiusura di Lucida", "no keychain: password kept only until Lucida quits").into())),
                                Err(e) => u.test_result = Some(Err(transport::Error::Setup(e))),
                            }
                            u.has_secret.insert(p.id.clone(), true);
                            u.password.clear();
                        }
                    });
                    let stored = *u.has_secret.entry(p.id.clone()).or_insert_with(|| upload::secret(&p.id).is_some());
                    ui.label(RichText::new(if stored { tx!("Password memorizzata.", "Password stored.") } else { tx!("Nessuna password memorizzata.", "No password stored.") }).small().color(theme::TEXT_DIM()));
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.add_enabled(u.test_rx.is_none() && !p.host.trim().is_empty(), egui::Button::new(tx!("Prova connessione", "Test connection"))).clicked() {
                            test = true;
                        }
                        if u.test_rx.is_some() {
                            ui.spinner();
                        }
                    });
                    match &u.test_result {
                        Some(Ok(m)) => {
                            ui.colored_label(egui::Color32::from_rgb(0x3F, 0xB9, 0x50), tf!("Riuscita ({m})", "Succeeded ({m})"));
                        }
                        Some(Err(transport::Error::HostKeyUnknown(fp))) => {
                            let fp = fp.clone();
                            ui.label(tx!("Primo collegamento a questo server SFTP. Controlla che l'impronta della sua chiave sia quella giusta (chiedila a chi gestisce il server):", "First connection to this SFTP server. Check that its key fingerprint is the right one (ask whoever runs the server):"));
                            ui.monospace(&fp);
                            if ui.button(tx!("È giusta: fidati di questo server", "It's right: trust this server")).clicked() {
                                p.host_key = Some(fp);
                                changed = true;
                                test = true;
                            }
                        }
                        Some(Err(transport::Error::HostKeyChanged { expected, got })) => {
                            let got = got.clone();
                            ui.colored_label(egui::Color32::from_rgb(0xE5, 0x48, 0x4D), tf!(
                                "Attenzione: la chiave del server è cambiata ({expected} → {got}). Potrebbe essere un server falso. Accetta la nuova chiave solo se chi gestisce il server te l'ha confermata.",
                                "Warning: the server key changed ({expected} → {got}). It may be a fake server. Accept the new key only if whoever runs the server confirmed it."
                            ));
                            if ui.button(tx!("Accetta la nuova chiave", "Accept the new key")).clicked() {
                                p.host_key = Some(got);
                                changed = true;
                                test = true;
                            }
                        }
                        Some(Err(e)) => {
                            ui.colored_label(egui::Color32::from_rgb(0xE5, 0x48, 0x4D), e.to_string());
                        }
                        None => {}
                    }
                });
            });
        });
        if let Some(i) = select {
            u.selected = i;
            u.password.clear();
            u.test_result = None;
        }
        if test && let Some(p) = u.profiles.get(u.selected).cloned() {
            let secret = if u.password.is_empty() { upload::secret(&p.id).unwrap_or_default() } else { u.password.clone() };
            let (tx, rx) = crossbeam_channel::bounded(1);
            let c = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(transport::test(&p, &secret));
                c.request_repaint();
            });
            u.test_rx = Some(rx);
            u.test_result = None;
        }
        if changed && let Err(e) = self.upload.save_profiles() {
            self.status = tf!("Server di invio non salvati: {e}", "Upload servers not saved: {e}");
        }
        if !open {
            self.upload.servers_open = false;
            self.upload.password.clear();
        }
    }
}

/// The fields of one profile; true when something changed.
fn profile_form(ui: &mut Ui, p: &mut Profile, presets: &[String]) -> bool {
    let mut changed = false;
    egui::Grid::new("upload-profile").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label(tx!("Nome", "Name"));
        changed |= ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(320.0)).changed();
        ui.end_row();

        ui.label(tx!("Protocollo", "Protocol"));
        let before = p.protocol;
        egui::ComboBox::from_id_salt("upload-proto").selected_text(p.protocol.label()).show_ui(ui, |ui| {
            for pr in Protocol::ALL {
                changed |= ui.selectable_value(&mut p.protocol, pr, pr.label()).changed();
            }
        });
        if p.protocol != before && p.port == before.default_port() {
            p.port = p.protocol.default_port();
        }
        ui.end_row();
        if p.protocol == Protocol::Ftp {
            ui.label("");
            ui.label(RichText::new(tx!("FTP manda password e foto in chiaro: usa FTPS o SFTP se il server li offre.", "FTP sends password and photos unencrypted: use FTPS or SFTP if the server offers them.")).small().color(theme::STAR()));
            ui.end_row();
        }

        ui.label(tx!("Server", "Server"));
        ui.horizontal(|ui| {
            changed |= ui.add(egui::TextEdit::singleline(&mut p.host).hint_text("ftp.agenzia.it").desired_width(230.0)).changed();
            ui.label(tx!("porta", "port"));
            changed |= ui.add(egui::DragValue::new(&mut p.port).range(1..=65535)).changed();
        });
        ui.end_row();

        ui.label(tx!("Utente", "User"));
        changed |= ui.add(egui::TextEdit::singleline(&mut p.user).desired_width(320.0)).changed();
        ui.end_row();

        if p.protocol == Protocol::Sftp {
            ui.label(tx!("Accesso", "Login"));
            ui.horizontal(|ui| {
                let mut key = matches!(p.auth, Auth::Key(_));
                changed |= ui.radio_value(&mut key, false, tx!("Password", "Password")).changed();
                changed |= ui.radio_value(&mut key, true, tx!("Chiave SSH", "SSH key")).changed();
                if key && !matches!(p.auth, Auth::Key(_)) {
                    p.auth = Auth::Key(dirs::home_dir().map(|h| h.join(".ssh/id_ed25519")).unwrap_or_default());
                } else if !key {
                    p.auth = Auth::Password;
                }
            });
            ui.end_row();
            if let Auth::Key(path) = &mut p.auth {
                ui.label(tx!("File della chiave", "Key file"));
                ui.horizontal(|ui| {
                    let mut s = path.to_string_lossy().into_owned();
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(250.0)).changed() {
                        *path = PathBuf::from(s);
                        changed = true;
                    }
                    if ui.button(tx!("Scegli…", "Choose…")).clicked() {
                        let mut d = rfd::FileDialog::new();
                        if let Some(h) = dirs::home_dir() {
                            d = d.set_directory(h.join(".ssh"));
                        }
                        if let Some(f) = d.pick_file() {
                            *path = f;
                            changed = true;
                        }
                    }
                });
                ui.end_row();
            }
            ui.label(tx!("Chiave del server", "Server key"));
            ui.horizontal(|ui| match &p.host_key {
                Some(fp) => {
                    ui.monospace(fp.as_str());
                    if ui.small_button(tx!("Dimentica", "Forget")).clicked() {
                        p.host_key = None;
                        changed = true;
                    }
                }
                None => {
                    ui.label(RichText::new(tx!("non ancora confermata: usa Prova connessione", "not confirmed yet: use Test connection")).color(theme::TEXT_DIM()));
                }
            });
            ui.end_row();
        }

        ui.label(tx!("Cartella sul server", "Folder on the server"));
        changed |= ui.add(egui::TextEdit::singleline(&mut p.remote_dir).hint_text("/in/{date:%Y-%m-%d}").desired_width(320.0)).changed();
        ui.end_row();

        ui.label(tx!("Cosa inviare", "What to send"));
        ui.vertical(|ui| {
            let mut export = matches!(p.payload, Payload::Export(_));
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut export, false, tx!("Originale", "Original")).changed();
                changed |= ui.radio_value(&mut export, true, tx!("Copia esportata", "Exported copy")).changed();
            });
            if export && !matches!(p.payload, Payload::Export(_)) {
                p.payload = Payload::Export(presets.first().cloned().unwrap_or_default());
            } else if !export && !matches!(p.payload, Payload::Original { .. }) {
                p.payload = Payload::default();
            }
            match &mut p.payload {
                Payload::Original { raw, sidecar } => {
                    changed |= ui.checkbox(raw, tx!("Anche il RAW (se c'è anche il JPEG)", "The RAW too (when there is a JPEG as well)")).changed();
                    changed |= ui.checkbox(sidecar, tx!("Anche il file XMP affiancato", "The XMP sidecar too")).changed();
                }
                Payload::Export(name) => {
                    egui::ComboBox::from_id_salt("upload-preset").selected_text(name.as_str()).show_ui(ui, |ui| {
                        for n in presets {
                            changed |= ui.selectable_value(name, n.clone(), n).changed();
                        }
                    });
                    ui.label(RichText::new(tx!("Preset di Esporta: dimensioni, nitidezza, metadati, filigrana.", "Export preset: size, sharpening, metadata, watermark.")).small().color(theme::TEXT_DIM()));
                }
            }
        });
        ui.end_row();

        ui.label(tx!("Rinomina", "Rename"));
        changed |= ui.add(egui::TextEdit::singleline(&mut p.rename).hint_text(tx!("vuoto = nome originale, es. {date:%Y%m%d}_{seq:3}", "empty = original name, e.g. {date:%Y%m%d}_{seq:3}")).desired_width(320.0)).changed();
        ui.end_row();

        ui.label(tx!("Se esiste già", "If it already exists"));
        egui::ComboBox::from_id_salt("upload-conflict").selected_text(p.conflict.label()).show_ui(ui, |ui| {
            for c in Conflict::ALL {
                changed |= ui.selectable_value(&mut p.conflict, c, c.label()).changed();
            }
        });
        ui.end_row();
    });
    ui.label(RichText::new(crate::vars::help()).small().color(theme::TEXT_DIM()));
    changed
}

#[cfg(test)]
impl App {
    /// Tests: one profile and a send log of their own.
    pub(crate) fn upload_test_setup(&mut self, p: Profile, log: Arc<SentLog>) {
        self.upload.profiles = vec![p];
        self.upload.log = Some(log);
        self.upload.sent_epoch = None;
    }

    /// Tests: the queue's states, the photos marked as sent, a confirmation waiting.
    pub(crate) fn upload_test_state(&self) -> (Vec<State>, usize, bool) {
        (self.upload.tasks.iter().map(|t| t.state.clone()).collect(), self.upload.sent.len(), self.upload.confirm.is_some())
    }

    pub(crate) fn upload_test_confirm(&mut self, all: bool) {
        if let Some(c) = self.upload.confirm.take() {
            let id = self.upload.profiles[c.profile].id.clone();
            let idxs: Vec<usize> = if all { c.idxs } else { c.idxs.into_iter().filter(|&i| !self.upload.sent.get(self.items[i].display()).is_some_and(|v| v.contains(&id))).collect() };
            self.upload_enqueue(c.profile, idxs).unwrap();
        }
    }
}
