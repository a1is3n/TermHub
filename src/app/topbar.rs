//! Tab bar, side menu and the quick SSH box.

use super::*;

impl App {
    /// "user@host:port" or "ssh user@host -p port" typed into the search box.
    /// False when it cannot be read or has no user name.
    pub(super) fn quick_connect(&mut self, ctx: &egui::Context, text: &str) -> bool {
        match parse_quick(text) {
            Some((Some(user), host, port)) => {
                self.quick_open(ctx, user, host, port);
                true
            }
            _ => false,
        }
    }

    /// Opens a quick connection and remembers it in the quick list (not as a saved host).
    fn quick_open(&mut self, ctx: &egui::Context, user: String, host: String, port: u16) {
        let entry = if port == store::DEFAULT_PORT { format!("{user}@{host}") } else { format!("{user}@{host}:{port}") };
        self.store.recent.retain(|r| r != &entry);
        self.store.recent.insert(0, entry);
        self.store.recent.truncate(12);
        self.store.save();
        let h = Host { label: format!("{user}@{host}"), address: host, port, username: user, ..Default::default() };
        self.open_ssh(ctx, &h);
    }

    /// The user name to offer when only an address was typed: the one used last.
    fn last_user(&self) -> String {
        self.store
            .recent
            .first()
            .and_then(|r| r.split_once('@').map(|(u, _)| u.to_string()))
            .or_else(|| self.store.hosts.iter().rev().map(|h| h.username.clone()).find(|u| !u.is_empty()))
            .unwrap_or_default()
    }

    /// Quick SSH: type user@host[:port] (or pick a recent one) and connect without saving a host.
    /// With only an address typed, it asks for the user name.
    pub(super) fn quick_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut text, mut error)) = self.quick.take() else { return };
        let mut user = self.quick_user.take();
        let mut go: Option<String> = None;
        let mut close = false;
        let mut clear = false;
        let recent = self.store.recent.clone();
        egui::Modal::new(egui::Id::unique("quick-ssh")).frame(card_frame().inner_margin(Margin::same(20))).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new("Hızlı SSH").size(17.0).strong());
            ui.label(RichText::new("Kaydedilmez; uygulamanın kendi SSH bağlantısıyla açılır.").color(pal().muted));
            ui.add_space(10.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text("kullanıcı@adres  ya da  kullanıcı@adres:2222")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7)),
            );
            if user.is_none() && !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if let Some(u) = &mut user {
                ui.add_space(8.0);
                ui.label("Kullanıcı adı");
                let r = ui.add(
                    egui::TextEdit::singleline(u).hint_text("ör. root").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)),
                );
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if let Some(e) = &error {
                ui.add_space(4.0);
                ui.label(RichText::new(e).color(pal().danger));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(accent_button("BAĞLAN")).clicked() || enter {
                    go = Some(text.clone());
                }
                if ui.button("Vazgeç").clicked() || esc {
                    close = true;
                }
            });
            if !recent.is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Son bağlantılar").color(pal().muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Temizle").color(pal().muted).size(12.0)).frame(false)).clicked() {
                            clear = true;
                        }
                    });
                });
                for r in &recent {
                    if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(format!("⚡  {r}"))).clicked() {
                        go = Some(r.clone());
                    }
                }
            }
        });
        if clear {
            self.store.recent.clear();
            self.store.save();
        }
        if let Some(t) = go {
            match parse_quick(&t) {
                Some((Some(u), host, port)) => return self.quick_open(ctx, u, host, port),
                Some((None, host, port)) => match user.as_deref().map(str::trim) {
                    Some(u) if is_user_name(u) => return self.quick_open(ctx, u.to_string(), host, port),
                    Some(_) => error = Some("Kullanıcı adını yazın.".into()),
                    None => {
                        // Only an address: ask for the user name, offering the last one used.
                        user = Some(self.last_user());
                        error = None;
                    }
                },
                None => error = Some("Şöyle yazın: kullanıcı@adres  (port için sonuna :2222)".into()),
            }
        }
        if !close {
            self.quick = Some((text, error));
            self.quick_user = user;
        }
    }

    // ---------- top bar ----------

    pub(super) fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut close: Option<usize> = None;
        let mut shell_pick: Option<&winsys::Shell> = None;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let home = self.active.is_none();
            if tab_button(ui, "Kasa", home, pal().accent, false, None).0.clicked() {
                self.active = None;
            }
            // Kasa, Terminal, SSH, RDP; the open screens come after them.
            let small = |t: &str| egui::Button::new(RichText::new(t).size(13.0)).min_size(Vec2::new(0.0, 24.0));
            let hint = |what: &str, keys: String| if keys.is_empty() { what.to_string() } else { format!("{what} ({keys})") };
            let (menu, _) = egui::containers::menu::MenuButton::from_button(small("Terminal +")).ui(ui, |ui| {
                ui.label(RichText::new("Ne açılsın?").color(pal().muted).size(12.0));
                for s in &winsys::LOCAL_SHELLS {
                    if ui.add(egui::Button::new(s.label).shortcut_text(self.keys_for(s.id))).clicked() {
                        shell_pick = Some(s);
                        ui.close();
                    }
                }
            });
            menu.on_hover_text("cmd ya da PowerShell; yönetici olanlar için Windows izin sorar");
            if ui.add(small("SSH")).on_hover_text(hint("Kaydetmeden SSH bağlantısı", self.keys_for("ssh"))).clicked() {
                self.quick = Some((String::new(), None));
            }
            if ui.add(small("RDP")).on_hover_text(hint("Kaydetmeden Uzak Masaüstü bağlantısı", self.keys_for("rdp"))).clicked() {
                self.quick_rdp = Some((String::new(), false));
            }
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Colour and font picker, on every screen: opens a side panel that stays open.
                let label = if self.show_appearance { "🎨 Paneli kapat" } else { "🎨 Renk ve yazı tipi" };
                if ui
                    .add(egui::Button::new(RichText::new(label).strong()).selected(self.show_appearance))
                    .on_hover_text("Terminal renk temasını ve yazı tipini değiştir")
                    .clicked()
                {
                    self.show_appearance = !self.show_appearance;
                }
                if let Some(i) = self.active
                    && matches!(self.tabs.get(i).map(|t| &t.kind), Some(TabKind::Term(_))) {
                        let label = if self.show_snippets { "📋 Parçaları gizle" } else { "📋 Komut parçaları" };
                        if ui.button(label).clicked() {
                            self.show_snippets = !self.show_snippets;
                        }
                    }
                // The tabs take what is left between the two, and scroll when there are many.
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.style_mut().always_scroll_the_only_direction = true;
                    egui::ScrollArea::horizontal()
                        .id_salt("tabs")
                        .auto_shrink(false)
                        .scroll_bar_visibility(egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.horizontal_centered(|ui| {
                                close = self.open_tabs(ui);
                            });
                        });
                });
            });
        });
        if let Some(i) = close {
            self.close_tab(i);
        }
        if let Some(shell) = shell_pick {
            self.open_menu_shell(&ctx, shell);
        }
    }

    /// The open screens: click, drag, rename, duplicate, split. Returns the one to close.
    fn open_tabs(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        let ctx = ui.ctx().clone();
        let mut close = None;
        let split_keys = [self.keys_for("split-right"), self.keys_for("split-down")];
        let mut rename_start = None;
        let mut rename_done = None;
        let mut duplicate = None;
        let mut split = None;
        let mut switched = None;
        // Drag a tab sideways to reorder: (index being dragged, pointer x), and every tab's rect.
        let mut dragging: Option<(usize, f32)> = None;
        let mut rects: Vec<egui::Rect> = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let sel = self.active == Some(i);
            if let Some((ri, text)) = &mut self.renaming
                && *ri == i {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(160.0));
                    r.request_focus();
                    let (enter, esc) = ui.input(|inp| (inp.key_pressed(egui::Key::Enter), inp.key_pressed(egui::Key::Escape)));
                    if enter || r.lost_focus() {
                        rename_done = Some(Some(text.trim().to_string()));
                    } else if esc {
                        rename_done = Some(None);
                    }
                    rects.push(r.rect);
                    continue;
                }
            // The id follows the tab (its boxed contents never move), so a drag survives reordering.
            let key = match &tab.kind {
                TabKind::Term(b) => &**b as *const TermTab as usize,
                TabKind::Sftp(b) => &**b as *const SftpTab as usize,
                TabKind::Rdp(b) => &**b as *const RdpTab as usize,
            };
            let (resp, x) = tab_button(ui, &tab.title, sel, tab.color, true, Some(egui::Id::unique(("tab", key))));
            rects.push(resp.rect);
            if sel && self.tab_shown != self.active {
                resp.scroll_to_me(None);
                self.tab_shown = self.active;
            }
            if resp.dragged_by(egui::PointerButton::Primary) {
                if let Some(p) = resp.interact_pointer_pos() {
                    dragging = Some((i, p.x));
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            let is_term = matches!(tab.kind, TabKind::Term(_));
            let resp = resp.on_hover_text("Çift tıkla: yeniden adlandır · sağ tık: çoğalt, böl");
            if x {
                close = Some(i);
            } else if resp.double_clicked() {
                rename_start = Some(i);
            } else if resp.clicked() {
                self.active = Some(i);
                switched = Some(i);
            } else if resp.middle_clicked() {
                close = Some(i);
            }
            resp.context_menu(|ui| {
                if ui.button("✏  Yeniden adlandır").clicked() {
                    rename_start = Some(i);
                    ui.close();
                }
                if is_term {
                    if ui.button("⧉  Çoğalt").clicked() {
                        duplicate = Some(i);
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(egui::Button::new("◨  Sağa böl").shortcut_text(split_keys[0].as_str())).clicked() {
                        split = Some((i, false));
                        ui.close();
                    }
                    if ui.add(egui::Button::new("⬓  Aşağı böl").shortcut_text(split_keys[1].as_str())).clicked() {
                        split = Some((i, true));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("✖  Sekmeyi kapat").clicked() {
                    close = Some(i);
                    ui.close();
                }
            });
        }
        if let Some((i, x)) = dragging {
            let to = if i > 0 && x < rects[i - 1].center().x {
                Some(i - 1)
            } else if i + 1 < rects.len() && x > rects[i + 1].center().x {
                Some(i + 1)
            } else {
                None
            };
            if let Some(j) = to {
                self.tabs.swap(i, j);
                self.active = match self.active {
                    Some(a) if a == i => Some(j),
                    Some(a) if a == j => Some(i),
                    other => other,
                };
                self.renaming = None;
            }
        }
        if let Some(i) = rename_start {
            self.renaming = self.tabs.get(i).map(|t| (i, t.title.clone()));
        }
        if let Some(result) = rename_done {
            if let (Some((i, _)), Some(name)) = (self.renaming.take(), result)
                && let Some(t) = self.tabs.get_mut(i)
                    && !name.is_empty() {
                        t.title = name;
                    }
            self.renaming = None;
        }
        if let Some(i) = duplicate {
            self.duplicate_tab(&ctx, i);
        }
        if let Some((i, right)) = split {
            self.split_tab(i, right);
        }
        if let Some(i) = switched
            && let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.get_mut(i) {
                t.focus_now();
            }
        close
    }

    // ---------- side menu ----------

    pub(super) fn side_menu(&mut self, ui: &mut egui::Ui) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("TermHub").size(18.0).strong().color(pal().text));
        });
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("Kişisel kasa").size(12.0).color(pal().muted));
        });
        ui.add_space(16.0);
        for (sec, icon, name) in SECTIONS {
            if sec == Section::Settings {
                continue;
            }
            if nav_item(ui, icon, name, self.section == sec).clicked() {
                self.section = sec;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(12.0);
            let (sec, icon, name) = SECTIONS[8];
            if nav_item(ui, icon, name, self.section == sec).clicked() {
                self.section = sec;
            }
        });
    }
}

/// A user name typed on its own: no spaces and none of the characters that mean something else here.
fn is_user_name(u: &str) -> bool {
    !u.is_empty() && !u.chars().any(|c| c.is_whitespace() || c == '@' || c == ':')
}

/// Reads "user@host:port", "ssh user@host -p port" or just "host[:port]": (user if typed, host, port).
fn parse_quick(text: &str) -> Option<(Option<String>, String, u16)> {
    let mut t = text.trim();
    if let Some(rest) = t.strip_prefix("ssh ") {
        t = rest.trim();
    }
    let mut port = store::DEFAULT_PORT;
    let mut parts: Vec<&str> = t.split_whitespace().collect();
    if let Some(i) = parts.iter().position(|p| *p == "-p") {
        if let Some(p) = parts.get(i + 1).and_then(|p| p.parse().ok()) {
            port = p;
        }
        let end = (i + 2).min(parts.len());
        parts.drain(i..end);
    }
    if parts.len() != 1 {
        return None;
    }
    let (user, hostport) = match parts[0].split_once('@') {
        Some((u, h)) if is_user_name(u) => (Some(u.to_string()), h),
        Some(_) => return None,
        None => (None, parts[0]),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h, p.parse().unwrap_or(port)),
        _ => (hostport, port),
    };
    if host.is_empty() || host.contains(['@', '/', '\\']) {
        return None;
    }
    Some((user, host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::parse_quick;

    #[test]
    fn quick_target_forms() {
        let p = |s: &str| parse_quick(s);
        assert_eq!(p("root@10.0.0.1"), Some((Some("root".into()), "10.0.0.1".into(), 22)));
        assert_eq!(p("ssh emek@h -p 2222"), Some((Some("emek".into()), "h".into(), 2222)));
        assert_eq!(p("admin@h:2200"), Some((Some("admin".into()), "h".into(), 2200)));
        assert_eq!(p(" 10.43.43.2 "), Some((None, "10.43.43.2".into(), 22)));
        assert_eq!(p("ssh pve2 -p 2022"), Some((None, "pve2".into(), 2022)));
        assert_eq!(p("@h"), None);
        assert_eq!(p("a b"), None);
        assert_eq!(p(""), None);
    }
}
