//! The window: tab bar, side menu, sections (hosts, keys, forwarding, snippets, known hosts,
//! logs, settings), terminal tabs and SFTP tabs.

use crate::forward::Tunnel;
use crate::session::{Prompt, Reply, Session, SshTarget, Status};
use crate::sftp::{self, Entry, Job, Sftp};
use crate::store::{self, Forward, Host, HostKind, Snippet, SshKey, Store};
use crate::term::TermView;
use crate::winsys;
use crate::theme::{self, ACCENT, CARD, CARD_HOVER, DANGER, HOST_COLORS, MUTED, SIDEBAR, TEXT, TOPBAR};
use egui::{Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod backup_ui;
mod layout;
mod screenshot;
mod settings;
mod sftp_tab;
mod term_tab;
mod topbar;
mod vault;
mod widgets;

use backup_ui::BackupState;
use layout::Layout2;
use settings::*;
use sftp_tab::SftpTab;
use widgets::*;

#[derive(PartialEq, Clone, Copy)]
enum Section {
    Hosts,
    Keychain,
    Forwarding,
    Snippets,
    KnownHosts,
    Logs,
    Appearance,
    Settings,
}

const SECTIONS: [(Section, &str, &str); 8] = [
    (Section::Hosts, "🖥", "Sunucular"),
    (Section::Keychain, "🔑", "Anahtarlar"),
    (Section::Forwarding, "⇄", "Port Yönlendirme"),
    (Section::Snippets, "📋", "Komut Parçaları"),
    (Section::KnownHosts, "🛡", "Bilinen Sunucular"),
    (Section::Logs, "📜", "Kayıtlar"),
    (Section::Appearance, "🎨", "Görünüm ve Renkler"),
    (Section::Settings, "⚙", "Ayarlar"),
];

/// Something waiting for "are you sure?" before it is deleted.
enum Confirm {
    Host(u64),
    Key(u64),
    Forward(u64),
    Snippet(u64),
    Known(String),
}

/// One terminal in a tab.
struct Pane {
    session: Session,
    view: TermView,
    host_id: Option<u64>,
    target: Option<SshTarget>,
    /// The shell of a local pane (None: an SSH pane), so a copy or reconnect opens the same one.
    shell: Option<String>,
}

/// A terminal tab: one pane, or several split right/down. `None` is a pane still choosing where to connect.
struct TermTab {
    panes: Vec<Option<Pane>>,
    focus: usize,
    layout: Layout2,
}

impl TermTab {
    fn single(p: Pane) -> Box<Self> {
        Box::new(TermTab { panes: vec![Some(p)], focus: 0, layout: Layout2::Leaf(0) })
    }
    fn focused(&self) -> Option<&Pane> {
        self.panes.get(self.focus).and_then(|p| p.as_ref())
    }
    fn focus_now(&mut self) {
        if let Some(Some(p)) = self.panes.get_mut(self.focus) {
            p.view.want_focus = true;
        }
    }
}

enum TabKind {
    Term(Box<TermTab>),
    Sftp(Box<SftpTab>),
}

struct Tab {
    title: String,
    color: Color32,
    kind: TabKind,
}

pub struct App {
    store: Store,
    section: Section,
    tabs: Vec<Tab>,
    active: Option<usize>,
    search: String,
    selected_host: Option<u64>,
    host_editor: Option<(Host, String)>,
    key_editor: Option<(SshKey, String)>,
    snippet_editor: Option<Snippet>,
    fwd_editor: Option<Forward>,
    tunnels: HashMap<u64, Tunnel>,
    pw_input: String,
    show_snippets: bool,
    screenshot: Option<PathBuf>,
    frame: u64,
    shot_requested: bool,
    shot_done: Arc<AtomicBool>,
    message: Option<(String, f64)>,
    zoom_acc: f32,
    show_appearance: bool,
    renaming: Option<(usize, String)>,
    /// The quick SSH box (connect without saving): what is typed, and an error to show.
    quick: Option<(String, Option<String>)>,
    /// The user name being asked for, when only an address was typed into the quick SSH box.
    quick_user: Option<String>,
    /// The start-up work (the local terminal tab) has been done.
    started: bool,
    /// This program runs as administrator: local terminals are administrator ones.
    admin: bool,
    /// Opened as an administrator window for this shell; the vault is not saved here.
    admin_shell: Option<String>,
    /// A delete waiting for confirmation, with the question to show.
    confirm: Option<(Confirm, String)>,
    /// The backup card and the automatic backup.
    bk: BackupState,
}

impl App {
    /// `admin_shell`: this window was opened as administrator from another one, to run that shell.
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>, admin_shell: Option<String>) -> Self {
        theme::fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        let mut store = if screenshot.is_some() { Store::demo() } else { Store::load() };
        if admin_shell.is_some() {
            // The first window keeps saving the vault; two windows writing it would undo each other.
            store.set_read_only();
        }
        App {
            store,
            section: Section::Hosts,
            tabs: Vec::new(),
            active: None,
            search: String::new(),
            selected_host: None,
            host_editor: None,
            key_editor: None,
            snippet_editor: None,
            fwd_editor: None,
            tunnels: HashMap::new(),
            pw_input: String::new(),
            show_snippets: false,
            screenshot,
            frame: 0,
            shot_requested: false,
            shot_done: Arc::new(AtomicBool::new(false)),
            message: None,
            zoom_acc: 1.0,
            show_appearance: false,
            renaming: None,
            quick: None,
            quick_user: None,
            started: false,
            admin: winsys::is_admin(),
            admin_shell,
            confirm: None,
            bk: BackupState::default(),
        }
    }

    fn notify(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        self.message = Some((text.into(), ctx.input(|i| i.time) + 4.0));
    }

    fn target_for(&self, h: &Host) -> SshTarget {
        let key = h.key_id.and_then(|id| self.store.key(id));
        SshTarget {
            address: h.address.trim().to_string(),
            port: if h.port == 0 { store::DEFAULT_PORT } else { h.port },
            username: if h.username.trim().is_empty() { "root".into() } else { h.username.trim().to_string() },
            password: store::unprotect(&h.password_enc),
            key_path: key.map(|k| k.path.clone()),
            key_pass: key.and_then(|k| store::unprotect(&k.passphrase_enc)),
            keepalive: self.store.settings.keepalive,
            known: self.store.known_hosts.clone(),
        }
    }

    fn ssh_pane(&mut self, ctx: &egui::Context, host: &Host) -> Pane {
        let target = self.target_for(host);
        let session = Session::ssh(target.clone(), self.store.settings.scrollback, ctx.clone());
        self.store.log(&format!("{}@{}", target.username, target.address), "Bağlantı başlatıldı");
        self.store.save();
        self.pw_input.clear();
        Pane { session, view: TermView::default(), host_id: Some(host.id).filter(|id| *id != 0), target: Some(target), shell: None }
    }

    /// A local terminal: `shell`, or the one chosen in the settings.
    fn local_pane(&self, ctx: &egui::Context, shell: Option<&str>) -> Pane {
        let shell = shell.unwrap_or(&self.store.settings.local_shell).to_string();
        let session = Session::local(&shell, self.store.settings.scrollback, ctx.clone());
        Pane { session, view: TermView::default(), host_id: None, target: None, shell: Some(shell) }
    }

    /// A new pane connected like an existing one (same server, or a new local shell).
    fn pane_like(&mut self, ctx: &egui::Context, host_id: Option<u64>, target: Option<SshTarget>, shell: Option<String>) -> Pane {
        if let Some(h) = host_id.and_then(|id| self.store.host(id)).cloned() {
            return self.ssh_pane(ctx, &h);
        }
        match target {
            Some(mut t) => {
                t.known = self.store.known_hosts.clone();
                let session = Session::ssh(t.clone(), self.store.settings.scrollback, ctx.clone());
                Pane { session, view: TermView::default(), host_id: None, target: Some(t), shell: None }
            }
            None => self.local_pane(ctx, shell.as_deref()),
        }
    }

    fn open_ssh(&mut self, ctx: &egui::Context, host: &Host) {
        let pane = self.ssh_pane(ctx, host);
        self.tabs.push(Tab {
            title: host.title(),
            color: HOST_COLORS[host.color % HOST_COLORS.len()],
            kind: TabKind::Term(TermTab::single(pane)),
        });
        self.active = Some(self.tabs.len() - 1);
    }

    /// A saved host: SSH in a tab, or Remote Desktop in its own window.
    fn open_host(&mut self, ctx: &egui::Context, host: &Host) {
        if host.is_rdp() {
            self.open_rdp(ctx, host);
        } else {
            self.open_ssh(ctx, host);
        }
    }

    fn open_rdp(&mut self, ctx: &egui::Context, host: &Host) {
        let password = store::unprotect(&host.password_enc);
        let port = if host.port == 0 { store::RDP_PORT } else { host.port };
        match winsys::open_rdp(host.id, &host.address, port, &host.username, password.as_deref()) {
            Ok(()) => {
                let who = if host.username.trim().is_empty() { host.address.clone() } else { format!("{}@{}", host.username.trim(), host.address) };
                self.store.log(&who, "Uzak Masaüstü başlatıldı");
                self.store.save();
                self.notify(ctx, format!("Uzak Masaüstü açılıyor: {}", host.title()));
            }
            Err(e) => self.notify(ctx, e),
        }
    }

    fn open_local(&mut self, ctx: &egui::Context) {
        self.open_shell(ctx, None);
    }

    /// A new local terminal tab with `shell` (None: the one in the settings).
    fn open_shell(&mut self, ctx: &egui::Context, shell: Option<&str>) {
        let pane = self.local_pane(ctx, shell);
        let mut title = winsys::shell_title(pane.shell.as_deref().unwrap_or_default());
        let mut color = MUTED;
        if self.admin {
            title = format!("Yönetici: {title}");
            color = DANGER;
        }
        self.tabs.push(Tab { title, color, kind: TabKind::Term(TermTab::single(pane)) });
        self.active = Some(self.tabs.len() - 1);
    }

    /// "Yönetici olarak": a new window as administrator (Windows asks), with `shell` open in it.
    fn open_admin(&mut self, ctx: &egui::Context, shell: &str) {
        match winsys::open_admin_window(shell) {
            Ok(()) => self.notify(ctx, "Yönetici penceresi açılıyor"),
            Err(e) => self.notify(ctx, e),
        }
    }

    /// Right-click "Çoğalt": a new tab next to it, connected the same way.
    fn duplicate_tab(&mut self, ctx: &egui::Context, i: usize) {
        let Some(Tab { title, color, kind: TabKind::Term(t) }) = self.tabs.get(i) else { return };
        let (title, color) = (title.clone(), *color);
        let (hid, target, shell) = t.focused().map(|p| (p.host_id, p.target.clone(), p.shell.clone())).unwrap_or_default();
        let pane = self.pane_like(ctx, hid, target, shell);
        self.tabs.insert(i + 1, Tab { title, color, kind: TabKind::Term(TermTab::single(pane)) });
        self.active = Some(i + 1);
    }

    /// "Sağa böl" / "Aşağı böl": the focused pane makes room for a new one that asks where to connect.
    /// Any number of splits, in any mix of directions.
    fn split_tab(&mut self, i: usize, down: bool) {
        if let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.get_mut(i) {
            if t.panes.len() >= 16 {
                return;
            }
            let new = t.panes.len();
            let k = t.focus.min(new.saturating_sub(1));
            if t.layout.split_leaf(k, new, down) {
                t.panes.push(None);
                t.focus = new;
            }
        }
        self.active = Some(i);
    }

    fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tabs.remove(i);
        }
        self.active = match self.active {
            Some(a) if a == i => {
                if self.tabs.is_empty() { None } else { Some(i.min(self.tabs.len() - 1)) }
            }
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
        // The terminal that comes into view takes the keyboard right away.
        if let Some(Tab { kind: TabKind::Term(t), .. }) = self.active.and_then(|a| self.tabs.get_mut(a)) {
            t.focus_now();
        }
    }

    /// Collect host keys learned and events from background threads.
    fn poll(&mut self) {
        let mut changed = false;
        let mut known = Vec::new();
        let mut events = Vec::new();
        for tab in &self.tabs {
            match &tab.kind {
                TabKind::Term(t) => {
                    for p in t.panes.iter().flatten() {
                        if let Ok(mut s) = p.session.shared.lock() {
                            known.append(&mut s.new_known);
                            events.append(&mut s.events);
                        }
                    }
                }
                TabKind::Sftp(t) => {
                    if let Ok(mut s) = t.sftp.shared.lock() {
                        known.append(&mut s.new_known);
                    }
                }
            }
        }
        for t in self.tunnels.values() {
            if let Ok(mut s) = t.shared.lock() {
                known.append(&mut s.new_known);
            }
        }
        for k in known {
            self.store.known_hosts.retain(|x| x.host != k.host);
            self.store.log(&k.host, format!("Sunucu anahtarı kaydedildi ({})", k.key_type));
            self.store.known_hosts.push(k);
            changed = true;
        }
        for e in events {
            let (who, msg) = e.split_once(": ").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), e));
            self.store.log(&who, msg);
            changed = true;
        }
        if changed {
            self.store.save();
        }
        self.close_exited();
    }

    /// Panes whose shell ended by itself (`exit`) close; a tab with no panes left closes too.
    fn close_exited(&mut self) {
        let mut empty = Vec::new();
        for (ti, tab) in self.tabs.iter_mut().enumerate() {
            let TabKind::Term(t) = &mut tab.kind else { continue };
            loop {
                let gone = t.panes.iter().position(|p| {
                    p.as_ref().is_some_and(|p| p.session.shared.lock().map(|s| s.exited).unwrap_or(false))
                });
                let Some(k) = gone else { break };
                if t.panes.len() > 1 {
                    t.panes.remove(k);
                    t.layout.remove_leaf(k);
                    if t.focus > k || t.focus >= t.panes.len() {
                        t.focus = t.focus.saturating_sub(1);
                    }
                    t.focus_now();
                } else {
                    empty.push(ti);
                    break;
                }
            }
        }
        for ti in empty.into_iter().rev() {
            self.close_tab(ti);
        }
    }

    /// `data.json` could not be read at start: say so until the person has seen it.
    fn load_warning(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.store.load_error.clone() else { return };
        egui::Modal::new(egui::Id::unique("load-warning")).frame(card_frame().inner_margin(Margin::same(20))).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new("⚠ Kayıtlı veriler okunamadı").size(17.0).strong().color(DANGER));
            ui.add_space(6.0);
            ui.label(msg);
            ui.add_space(12.0);
            if ui.add(accent_button("Tamam")).clicked() {
                self.store.load_error = None;
            }
        });
    }

    fn tunnel_prompts(&mut self, ctx: &egui::Context) {
        let mut answer = None;
        for (id, t) in &self.tunnels {
            let p = t.shared.lock().ok().and_then(|s| s.prompt.clone());
            if let Some(p) = p {
                if let Some(r) = prompt_modal(ctx, &p, &mut self.pw_input) {
                    answer = Some((*id, r));
                }
                break;
            }
        }
        if let Some((id, r)) = answer
            && let Some(t) = self.tunnels.get(&id) {
                t.reply(r);
            }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.screenshot.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.backup_on_exit();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.backup_tick(&ctx);
        self.screenshot_step(&ctx);
        if !self.started {
            self.started = true;
            // Screenshot runs script their own tabs.
            if let Some(shell) = self.admin_shell.clone() {
                self.open_shell(&ctx, Some(&shell));
                self.notify(&ctx, "Yönetici penceresi: kasadaki değişiklikler bu pencerede kaydedilmez");
            } else if self.screenshot.is_none() && self.store.settings.local_on_start && self.tabs.is_empty() {
                self.open_local(&ctx);
            }
        }
        // Ctrl+Shift+T: new local terminal, Ctrl+Shift+W: close tab (plain Ctrl stays with the shell).
        // Ctrl+Shift+D: split right, Ctrl+Shift+E: split down.
        let (new_t, close_t, split_r, split_d) = ctx.input(|i| {
            let cs = i.modifiers.ctrl && i.modifiers.shift;
            (
                cs && i.key_pressed(egui::Key::T),
                cs && i.key_pressed(egui::Key::W),
                cs && i.key_pressed(egui::Key::D),
                cs && i.key_pressed(egui::Key::E),
            )
        });
        if (split_r || split_d)
            && let Some(i) = self.active
                && matches!(self.tabs.get(i).map(|t| &t.kind), Some(TabKind::Term(_))) {
                    self.split_tab(i, split_d);
                }
        if new_t {
            self.open_local(&ctx);
        }
        if ctx.input(|i| i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::S)) {
            self.quick = Some((String::new(), None));
        }
        self.quick_dialog(&ctx);
        if close_t
            && let Some(i) = self.active {
                self.close_tab(i);
            }

        egui::Panel::top("tabs")
            .exact_size(42.0)
            .frame(Frame::new().fill(TOPBAR).inner_margin(Margin::symmetric(8, 4)))
            .show(ui, |ui| self.tab_bar(ui));

        if self.show_appearance {
            let mut changed = false;
            let mut close = false;
            let s = &mut self.store.settings;
            egui::Panel::right("appearance-panel")
                .exact_size(290.0)
                .frame(Frame::new().fill(SIDEBAR).inner_margin(Margin::same(12)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Renk ve yazı tipi").size(15.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("✖").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    changed |= appearance_panel(ui, s);
                });
            if changed {
                self.store.save();
            }
            if close {
                self.show_appearance = false;
            }
        }

        match self.active {
            None => {
                egui::Panel::left("nav")
                    .exact_size(220.0)
                    .frame(Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(8, 0)))
                    .show(ui, |ui| self.side_menu(ui));
                if self.section == Section::Hosts && self.host_editor.is_some() {
                    egui::Panel::right("editor")
                        .exact_size(340.0)
                        .frame(Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(16, 4)))
                        .show(ui, |ui| self.host_editor_panel(ui));
                }
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(theme::MAIN).inner_margin(Margin::symmetric(24, 18)))
                    .show(ui, |ui| match self.section {
                        Section::Hosts => self.hosts_view(ui),
                        Section::Keychain => self.keychain_view(ui),
                        Section::Forwarding => self.forwarding_view(ui),
                        Section::Snippets => self.snippets_view(ui),
                        Section::KnownHosts => self.known_view(ui),
                        Section::Logs => self.logs_view(ui),
                        Section::Appearance => self.appearance_view(ui),
                        Section::Settings => self.settings_view(ui),
                    });
            }
            Some(i) => match self.tabs.get(i).map(|t| matches!(t.kind, TabKind::Term(_))) {
                Some(true) => self.term_tab(ui, i),
                Some(false) => self.sftp_tab(ui, i),
                None => self.active = None,
            },
        }

        self.tunnel_prompts(&ctx);
        self.confirm_dialog(&ctx);
        self.load_warning(&ctx);

        if let Some((text, until)) = self.message.clone() {
            if ctx.input(|i| i.time) > until {
                self.message = None;
            } else {
                egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0)).show(&ctx, |ui| {
                    Frame::new().fill(CARD).corner_radius(8).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                        ui.label(text);
                    });
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
    }
}
