//! The window: tab bar, side menu, sections (hosts, keys, forwarding, snippets, known hosts,
//! logs, settings), terminal tabs and SFTP tabs.

use crate::forward::Tunnel;
use crate::session::{Prompt, Reply, Session, SshTarget, Status};
use crate::sftp::{self, Entry, Job, Sftp};
use crate::store::{self, Forward, Host, HostKind, Snippet, SshKey, Store};
use crate::term::TermView;
use crate::winsys;
use crate::theme::{self, HOST_COLORS, pal};
use egui::{Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod backup_ui;
mod layout;
mod logos;
mod rdp_tab;
mod screenshot;
mod settings;
mod sftp_tab;
mod shortcuts;
mod term_tab;
mod topbar;
mod vault;
mod widgets;

use backup_ui::BackupState;
use layout::Layout2;
use rdp_tab::RdpTab;
use settings::*;
use sftp_tab::SftpTab;
use widgets::*;

#[derive(PartialEq, Clone, Copy)]
enum Section {
    Hosts,
    Keychain,
    Forwarding,
    Snippets,
    Shortcuts,
    KnownHosts,
    Logs,
    Appearance,
    Settings,
}

const SECTIONS: [(Section, &str, &str); 9] = [
    (Section::Hosts, "🖥", "Sunucular"),
    (Section::Keychain, "🔑", "Anahtarlar"),
    (Section::Forwarding, "⇄", "Port Yönlendirme"),
    (Section::Snippets, "📋", "Komut Parçaları"),
    (Section::Shortcuts, "⌨", "Kısayollar"),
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
    Rdp(Box<RdpTab>),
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
    /// The colour scheme the interface is drawn with now (see `sync_theme`).
    applied_scheme: usize,
    renaming: Option<(usize, String)>,
    /// The quick SSH box (connect without saving): what is typed, and an error to show.
    quick: Option<(String, Option<String>)>,
    /// The user name being asked for, when only an address was typed into the quick SSH box.
    quick_user: Option<String>,
    /// The quick Remote Desktop box: what is typed, and whether it could not be read.
    quick_rdp: Option<(String, bool)>,
    /// The action whose new shortcut is being pressed.
    recording: Option<String>,
    /// The start-up work (the local terminal tab) has been done.
    started: bool,
    /// This program runs as administrator: local terminals are administrator ones.
    admin: bool,
    /// A delete waiting for confirmation, with the question to show.
    confirm: Option<(Confirm, String)>,
    /// The backup card and the automatic backup.
    bk: BackupState,
    /// This window's own handle (Windows), for the Remote Desktop views inside it.
    window: isize,
    /// The tab last scrolled into view in the tab bar.
    tab_shown: Option<usize>,
    logos: logos::Logos,
}

/// The window's handle on Windows; 0 elsewhere.
fn window_handle(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>) -> Self {
        theme::fonts(&cc.egui_ctx);
        let store = if screenshot.is_some() { Store::demo() } else { Store::load() };
        let applied_scheme = store.settings.scheme;
        theme::apply(&cc.egui_ctx, applied_scheme);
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
            applied_scheme,
            renaming: None,
            quick: None,
            quick_user: None,
            quick_rdp: None,
            recording: None,
            started: false,
            admin: winsys::is_admin(),
            confirm: None,
            bk: BackupState::default(),
            window: window_handle(cc),
            tab_shown: None,
            logos: Default::default(),
        }
    }

    /// Recolours the interface after the scheme changed anywhere (theme lists, an imported backup).
    fn sync_theme(&mut self, ctx: &egui::Context) {
        if self.applied_scheme != self.store.settings.scheme {
            self.applied_scheme = self.store.settings.scheme;
            theme::apply(ctx, self.applied_scheme);
            ctx.request_repaint();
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

    /// A local terminal: `shell` (a command, or the id of an administrator shell), or the one
    /// chosen in the settings.
    fn local_pane(&self, ctx: &egui::Context, shell: Option<&str>) -> Pane {
        let shell = shell.unwrap_or(&self.store.settings.local_shell).to_string();
        let scrollback = self.store.settings.scrollback;
        let session = match winsys::admin_shell(&shell) {
            Some(s) => Session::admin(s.id, self.window, scrollback, ctx.clone()),
            None => Session::local(&shell, scrollback, ctx.clone()),
        };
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

    /// A saved host: SSH or Remote Desktop, each in a tab.
    fn open_host(&mut self, ctx: &egui::Context, host: &Host) {
        if host.is_rdp() {
            self.open_rdp(host);
        } else {
            self.open_ssh(ctx, host);
        }
    }

    fn open_local(&mut self, ctx: &egui::Context) {
        self.open_shell(ctx, None);
    }

    /// A new local terminal tab with `shell` (None: the one in the settings).
    fn open_shell(&mut self, ctx: &egui::Context, shell: Option<&str>) {
        let pane = self.local_pane(ctx, shell);
        let shell = pane.shell.as_deref().unwrap_or_default();
        let admin = winsys::admin_shell(shell);
        let mut title = winsys::shell_title(admin.map_or(shell, |s| s.command));
        let mut color = pal().muted;
        if self.admin || admin.is_some() {
            title = format!("Yönetici: {title}");
            color = pal().danger;
        }
        self.tabs.push(Tab { title, color, kind: TabKind::Term(TermTab::single(pane)) });
        self.active = Some(self.tabs.len() - 1);
    }

    /// One of the shells in the "Terminal +" menu.
    fn open_menu_shell(&mut self, ctx: &egui::Context, s: &winsys::Shell) {
        // When the whole program runs as administrator, its own terminals already are such.
        self.open_shell(ctx, Some(if s.admin && !self.admin { s.id } else { s.command }));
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
                TabKind::Rdp(_) => {}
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
        self.logo_picked();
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
            ui.label(RichText::new("⚠ Kayıtlı veriler okunamadı").size(17.0).strong().color(pal().danger));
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
        // The Remote Desktop views close while their window is still there.
        self.tabs.retain(|t| !matches!(t.kind, TabKind::Rdp(_)));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.logo_error(&ctx);
        self.backup_tick(&ctx);
        self.screenshot_step(&ctx);
        if !self.started {
            self.started = true;
            // Screenshot runs script their own tabs.
            if self.screenshot.is_none() && self.store.settings.local_on_start && self.tabs.is_empty() {
                self.open_local(&ctx);
            }
        }
        self.shortcut_keys(&ctx);
        self.quick_dialog(&ctx);
        self.quick_rdp_dialog(&ctx);

        egui::Panel::top("tabs")
            .exact_size(42.0)
            .frame(Frame::new().fill(pal().topbar).inner_margin(Margin::symmetric(8, 4)))
            .show(ui, |ui| self.tab_bar(ui));

        if self.show_appearance {
            let mut changed = false;
            let mut close = false;
            let s = &mut self.store.settings;
            egui::Panel::right("appearance-panel")
                .exact_size(290.0)
                .frame(Frame::new().fill(pal().sidebar).inner_margin(Margin::same(12)))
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
                    .frame(Frame::new().fill(pal().sidebar).inner_margin(Margin::symmetric(8, 0)))
                    .show(ui, |ui| self.side_menu(ui));
                if self.section == Section::Hosts && self.host_editor.is_some() {
                    egui::Panel::right("editor")
                        .exact_size(340.0)
                        .frame(Frame::new().fill(pal().sidebar).inner_margin(Margin::symmetric(16, 4)))
                        .show(ui, |ui| self.host_editor_panel(ui));
                }
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(pal().main).inner_margin(Margin::symmetric(24, 18)))
                    .show(ui, |ui| match self.section {
                        Section::Hosts => self.hosts_view(ui),
                        Section::Keychain => self.keychain_view(ui),
                        Section::Forwarding => self.forwarding_view(ui),
                        Section::Snippets => self.snippets_view(ui),
                        Section::Shortcuts => self.shortcuts_view(ui),
                        Section::KnownHosts => self.known_view(ui),
                        Section::Logs => self.logs_view(ui),
                        Section::Appearance => self.appearance_view(ui),
                        Section::Settings => self.settings_view(ui),
                    });
            }
            Some(i) => match self.tabs.get(i).map(|t| &t.kind) {
                Some(TabKind::Term(_)) => self.term_tab(ui, i),
                Some(TabKind::Sftp(_)) => self.sftp_tab(ui, i),
                Some(TabKind::Rdp(_)) => self.rdp_tab(ui, i),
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
                    Frame::new().fill(pal().card).corner_radius(8).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                        ui.label(text);
                    });
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        self.rdp_sync(&ctx);
        // Last, so one frame is never drawn half in the old colours.
        self.sync_theme(&ctx);
    }
}
