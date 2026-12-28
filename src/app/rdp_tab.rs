//! A Remote Desktop tab: asks for what is missing, then shows the session inside the window.

use super::*;
use crate::rdp::{self, Px, State, Target, View};

enum Stage {
    /// Asking for the user name and password, with what went wrong last time.
    Ask(Option<String>),
    /// Connect on the next draw, when the size is known.
    Start,
    Live(Box<View>),
    Closed(String),
}

pub(super) struct RdpTab {
    host: Host,
    username: String,
    password: String,
    stage: Stage,
    /// The person clicked in our own interface: the keyboard stays there until they go back.
    ui_focus: bool,
    /// Where the session was drawn on this frame.
    rect: Option<egui::Rect>,
}

impl App {
    pub(super) fn open_rdp(&mut self, host: &Host) {
        let password = store::unprotect(&host.password_enc).unwrap_or_default();
        let username = host.username.trim().to_string();
        let stage = if username.is_empty() || password.is_empty() { Stage::Ask(None) } else { Stage::Start };
        self.store.log(&rdp_name(host), "Uzak Masaüstü başlatıldı");
        self.store.save();
        self.tabs.push(Tab {
            title: host.title(),
            color: HOST_COLORS[host.color % HOST_COLORS.len()],
            kind: TabKind::Rdp(Box::new(RdpTab { host: host.clone(), username, password, stage, ui_focus: false, rect: None })),
        });
        self.active = Some(self.tabs.len() - 1);
    }

    pub(super) fn rdp_tab(&mut self, ui: &mut egui::Ui, i: usize) {
        let ctx = ui.ctx().clone();
        let parent = self.window;
        let mut close = false;
        let mut outside = false;
        let mut log = None;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let Some(Tab { kind: TabKind::Rdp(t), .. }) = self.tabs.get_mut(i) else { return };
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, pal().main);
            if let Stage::Start = t.stage {
                let port = if t.host.port == 0 { store::RDP_PORT } else { t.host.port };
                let target = Target { address: t.host.address.trim(), port, username: &t.username, password: &t.password };
                t.stage = match View::connect(parent, to_px(full, ctx.pixels_per_point()), &target, ctx.clone()) {
                    Ok(v) => Stage::Live(Box::new(v)),
                    Err(e) => Stage::Closed(e),
                };
            }
            if let Stage::Live(v) = &t.stage
                && let State::Closed(code) = v.state()
            {
                let why = v.reason(code);
                log = Some((rdp_name(&t.host), why.clone()));
                t.stage = if rdp::is_login_error(code) {
                    t.password.clear();
                    Stage::Ask(Some(why))
                } else {
                    Stage::Closed(why)
                };
            }
            let mut start = false;
            match &t.stage {
                Stage::Start => {}
                Stage::Live(_) => {
                    t.rect = Some(full);
                    ui.centered_and_justified(|ui| ui.label(RichText::new(format!("{} bağlanıyor…", t.host.title())).color(pal().muted).size(16.0)));
                }
                Stage::Ask(error) => {
                    let error = error.clone();
                    in_middle(ui, |ui| {
                        ui.label(RichText::new(t.host.title()).size(17.0).strong());
                        ui.label(RichText::new(format!("Uzak Masaüstü  ·  {}", t.host.address)).color(pal().muted));
                        if let Some(e) = error {
                            ui.label(RichText::new(e).color(pal().danger));
                        }
                        ui.add_space(8.0);
                        field(ui, "Kullanıcı adı", &mut t.username, "ALAN\\kullanıcı ya da kullanıcı");
                        ui.label(RichText::new("Parola").color(pal().muted).size(12.0));
                        let r = ui.add(egui::TextEdit::singleline(&mut t.password).password(true).desired_width(f32::INFINITY));
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let ready = !t.username.trim().is_empty() && !t.password.is_empty();
                            start = (ui.add_enabled(ready, accent_button("Bağlan")).clicked() || enter) && ready;
                            close = ui.button("Sekmeyi kapat").clicked();
                        });
                    });
                }
                Stage::Closed(why) => {
                    let why = why.clone();
                    in_middle(ui, |ui| {
                        ui.label(RichText::new(t.host.title()).size(17.0).strong());
                        ui.label(why);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            start = ui.add(accent_button("↻ Yeniden bağlan")).clicked();
                            outside = ui.button("Ayrı pencerede aç").on_hover_text("Windows'un Uzak Masaüstü programıyla (mstsc)").clicked();
                            close = ui.button("Sekmeyi kapat").clicked();
                        });
                    });
                }
            }
            if start {
                t.ui_focus = false;
                t.stage = Stage::Start;
                ctx.request_repaint();
            }
        });
        if let Some((who, what)) = log {
            self.store.log(&who, what);
            self.store.save();
        }
        if outside
            && let Some(Tab { kind: TabKind::Rdp(t), .. }) = self.tabs.get(i)
        {
            let port = if t.host.port == 0 { store::RDP_PORT } else { t.host.port };
            let password = Some(t.password.as_str()).filter(|p| !p.is_empty());
            if let Err(e) = winsys::open_rdp(t.host.id, &t.host.address, port, &t.username, password) {
                self.notify(&ctx, e);
            }
        }
        if close {
            self.close_tab(i);
        }
    }

    /// At the end of each frame: moves, shows or hides every session's window, and settles who
    /// has the keyboard.
    pub(super) fn rdp_sync(&mut self, ctx: &egui::Context) {
        if !self.tabs.iter().any(|t| matches!(t.kind, TabKind::Rdp(_))) {
            return;
        }
        let scale = ctx.pixels_per_point();
        let (now, focused, pressed) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(false), i.pointer.any_pressed()));
        let modal = ctx.memory(|m| m.top_modal_layer().is_some());
        let over: Vec<egui::Rect> = ctx.memory(|m| {
            let above = |l: &egui::LayerId| l.order > egui::Order::Background;
            m.areas().visible_layer_ids().into_iter().filter(above).filter_map(|l| m.area_rect(l.id)).collect()
        });
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let TabKind::Rdp(t) = &mut tab.kind else { continue };
            let rect = t.rect.take();
            let Stage::Live(v) = &mut t.stage else { continue };
            let visible = self.active == Some(i) && rect.is_some() && !modal;
            let rect = rect.unwrap_or(egui::Rect::NOTHING);
            let mut holes: Vec<Px> = over.iter().filter(|o| rect.intersects(**o)).map(|o| to_px(o.expand(1.0), scale)).collect();
            holes.sort();
            v.place(to_px(rect, scale), holes, visible, now);
            if !visible {
                t.ui_focus = false;
                continue;
            }
            if v.has_focus() {
                // A click that reached us was outside the session.
                t.ui_focus = pressed;
                if pressed {
                    v.release_focus();
                }
            } else if pressed {
                t.ui_focus = true;
            } else if focused && !t.ui_focus {
                v.focus();
            }
            if v.fit(now, scale) {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
    }
}

fn rdp_name(h: &Host) -> String {
    if h.username.trim().is_empty() { h.address.clone() } else { format!("{}@{}", h.username.trim(), h.address) }
}

/// Reads "user@host:port", "DOMAIN\\user@host" or just "host[:port]": (user or "", host, port).
fn parse_rdp(text: &str) -> Option<(String, String, u16)> {
    let t = text.trim();
    // The last @: a user name may itself be user@domain.
    let (user, rest) = t.rsplit_once('@').unwrap_or(("", t));
    let (host, port) = match rest.split_once(':') {
        Some((h, p)) => (h, p.parse().ok().filter(|p| *p != 0)?),
        None => (rest, store::RDP_PORT),
    };
    if host.is_empty() || host.contains(|c: char| c.is_whitespace() || "/\\".contains(c)) || (t.contains('@') && user.trim().is_empty()) {
        return None;
    }
    Some((user.trim().to_string(), host.to_string(), port))
}

impl App {
    /// Quick RDP: type an address (or pick a saved or recent one) and open it without saving.
    /// The tab itself asks for what is missing.
    pub(super) fn quick_rdp_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut text, mut bad)) = self.quick_rdp.take() else { return };
        let mut go: Option<String> = None;
        let mut saved: Option<Host> = None;
        let mut close = false;
        let mut clear = false;
        let hosts: Vec<Host> = self.filtered_hosts("").into_iter().filter(|h| h.is_rdp()).collect();
        egui::Modal::new(egui::Id::unique("quick-rdp")).frame(card_frame().inner_margin(Margin::same(20))).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new("Hızlı RDP").size(17.0).strong());
            ui.label(RichText::new("Kaydedilmez; Uzak Masaüstü bir sekmede açılır, parola orada sorulur.").color(pal().muted));
            ui.add_space(10.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text("adres  ya da  kullanıcı@adres")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7)),
            );
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if bad {
                ui.add_space(4.0);
                ui.label(RichText::new("Şöyle yazın: adres ya da kullanıcı@adres  (port için sonuna :3390)").color(pal().danger));
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(accent_button("BAĞLAN")).clicked() || enter {
                    go = Some(text.clone());
                }
                close = ui.button("Vazgeç").clicked() || esc;
            });
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                if !hosts.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new("Kasadaki RDP sunucuları").color(pal().muted));
                    for h in &hosts {
                        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(h.title())).clicked() {
                            saved = Some(h.clone());
                        }
                    }
                }
                if !self.store.recent_rdp.is_empty() {
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Son bağlantılar").color(pal().muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            clear = ui.add(egui::Button::new(RichText::new("Temizle").color(pal().muted).size(12.0)).frame(false)).clicked();
                        });
                    });
                    for r in &self.store.recent_rdp {
                        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(r)).clicked() {
                            go = Some(r.clone());
                        }
                    }
                }
            });
        });
        if clear {
            self.store.recent_rdp.clear();
            self.store.save();
        }
        if let Some(h) = saved {
            return self.open_rdp(&h);
        }
        if let Some(t) = go {
            if let Some((username, address, port)) = parse_rdp(&t) {
                let entry = t.trim().to_string();
                self.store.recent_rdp.retain(|r| r != &entry);
                self.store.recent_rdp.insert(0, entry);
                self.store.recent_rdp.truncate(12);
                return self.open_rdp(&Host { address, port, username, kind: HostKind::Rdp, ..Default::default() });
            }
            bad = true;
        }
        if !close {
            self.quick_rdp = Some((text, bad));
        }
    }
}

/// Points to the window's own pixels.
fn to_px(r: egui::Rect, scale: f32) -> Px {
    [r.left(), r.top(), r.right(), r.bottom()].map(|v| (v * scale).round() as i32)
}

fn in_middle(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let r = egui::Rect::from_center_size(ui.max_rect().center(), Vec2::new(420.0, 260.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(380.0);
            add(ui);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::parse_rdp;

    #[test]
    fn quick_rdp_forms() {
        let ok = |t: &str, u: &str, h: &str, p: u16| assert_eq!(parse_rdp(t), Some((u.into(), h.into(), p)), "{t}");
        ok(" 10.0.0.5 ", "", "10.0.0.5", 3389);
        ok("ayse@pc:3390", "ayse", "pc", 3390);
        ok("OFIS\\ayse@pc", "OFIS\\ayse", "pc", 3389);
        ok("ayse@ofis.local@pc", "ayse@ofis.local", "pc", 3389);
        for t in ["", "@pc", "ayse@", "a b", "pc:x", "pc:0"] {
            assert_eq!(parse_rdp(t), None, "{t}");
        }
    }
}
