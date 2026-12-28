//! A terminal tab: split panes, connection prompts, reconnect bar, snippets panel.

use super::*;

impl App {
    pub(super) fn term_font(&self, ctx: &egui::Context, size: f32) -> FontId {
        let fonts = theme::available_fonts(ctx);
        let name = &self.store.settings.font;
        let family = if fonts.iter().any(|f| f == name) { theme::terminal_family(name) } else { egui::FontFamily::Monospace };
        FontId::new(size, family)
    }

    // ---------- terminal and SFTP tabs ----------

    pub(super) fn term_tab(&mut self, ui: &mut egui::Ui, i: usize) {
        let ctx = ui.ctx().clone();
        let scheme_idx = self.store.settings.scheme;
        // Ctrl + mouse wheel: text size in 1-point steps, within 4..40.
        let zoom = ctx.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            self.zoom_acc *= zoom;
            let mut step = 0.0;
            if self.zoom_acc >= 1.08 {
                step = 1.0;
            } else if self.zoom_acc <= 1.0 / 1.08 {
                step = -1.0;
            }
            if step != 0.0 {
                self.zoom_acc = 1.0;
                let s = &mut self.store.settings;
                let new = (s.font_size + step).clamp(store::MIN_FONT_SIZE, store::MAX_FONT_SIZE);
                if new != s.font_size {
                    s.font_size = new;
                    self.store.save();
                    self.notify(&ctx, format!("Yazı boyutu: {new}"));
                }
            }
        }
        let font_size = self.store.settings.font_size;
        let scheme = &theme::scheme(scheme_idx);
        let term_font = self.term_font(&ctx, font_size);

        if self.show_snippets {
            let mut run = None;
            egui::Panel::right("snips")
                .exact_size(240.0)
                .frame(Frame::new().fill(pal().sidebar).inner_margin(Margin::same(12)))
                .show(ui, |ui| {
                    ui.label(RichText::new("Komut parçaları").strong());
                    ui.add_space(8.0);
                    if self.store.snippets.is_empty() {
                        ui.label(RichText::new("Kasa > Komut Parçaları bölümünden ekleyin.").color(pal().muted));
                    }
                    for s in &self.store.snippets {
                        let r = ui.add_sized([ui.available_width(), 30.0], egui::Button::new(format!("▶  {}", s.name)));
                        if r.on_hover_text(&s.script).clicked() {
                            run = Some(s.script.clone());
                        }
                    }
                });
            if let Some(s) = run {
                self.run_snippet(i, &s);
            }
        }

        // What the panes ask for this frame, applied after drawing.
        let mut reconnect: Option<usize> = None;
        let mut reply: Option<(usize, Reply)> = None;
        let mut close_pane: Option<usize> = None;
        let mut pick: Option<(usize, Option<Host>)> = None;
        let mut focus_to: Option<usize> = None;
        let mut split_pane: Option<(usize, bool)> = None;
        let hosts = {
            // Remote Desktop hosts open their own window, not a pane.
            let mut v: Vec<Host> = self.store.hosts.iter().filter(|h| !h.is_rdp()).cloned().collect();
            v.sort_by_key(|h| h.title().to_lowercase());
            v
        };
        let split_keys = [self.keys_for("split-right"), self.keys_for("split-down")];
        let pw_input = &mut self.pw_input;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i) else { return };
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, scheme.bg);
            let n = tt.panes.len();
            // Pane rectangles from the split tree, with a draggable divider per split.
            let mut rects = Vec::new();
            let mut dividers = Vec::new();
            tt.layout.rects(full, 1, &mut rects, &mut dividers);
            for (divider, down, path) in dividers {
                let d = ui.interact(divider, ui.scope_id().with(("divider", i, path)), Sense::drag());
                if d.dragged()
                    && let Some(p) = d.interact_pointer_pos()
                        && let Some((ratio, down, area)) = tt.layout.node_mut(full, 1, path) {
                            *ratio = if down { (p.y - area.top()) / area.height() } else { (p.x - area.left()) / area.width() }.clamp(0.1, 0.9);
                        }
                let col = if d.hovered() || d.dragged() { pal().accent } else { pal().card_hover };
                let line = if down { Vec2::new(divider.width(), 2.0) } else { Vec2::new(2.0, divider.height()) };
                ui.painter().rect_filled(egui::Rect::from_center_size(divider.center(), line), 0.0, col);
                let _ = d.on_hover_cursor(if down { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::ResizeHorizontal });
            }
            let mut modal_shown = false;
            for (k, rect) in rects.into_iter() {
                if k >= tt.panes.len() {
                    continue;
                }
                let focused_pane = tt.focus == k;
                if n > 1 && ui.input(|inp| (inp.pointer.primary_pressed() || inp.pointer.secondary_pressed()) && inp.pointer.interact_pos().is_some_and(|p| rect.contains(p))) {
                    focus_to = Some(k);
                }
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(("pane", i, k)), |ui| {
                    ui.set_clip_rect(rect);
                    match &mut tt.panes[k] {
                        None => {
                            // Choose where this pane connects.
                            ui.painter().rect_filled(rect, 0.0, pal().main);
                            ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(18.0)), |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Nereye bağlanılsın?").size(16.0).strong());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.button("✖ Bölmeyi kapat").clicked() {
                                            close_pane = Some(k);
                                        }
                                    });
                                });
                                ui.add_space(10.0);
                                if ui.add_sized([ui.available_width(), 32.0], egui::Button::new("🖥  Yerel terminal")).clicked() {
                                    pick = Some((k, None));
                                }
                                ui.add_space(6.0);
                                egui::ScrollArea::vertical().id_salt(("pick", i, k)).show(ui, |ui| {
                                    for h in &hosts {
                                        let user = if h.username.is_empty() { "root" } else { h.username.as_str() };
                                        let label = format!("{}   ·   {}@{}", h.title(), user, h.address);
                                        if ui.add_sized([ui.available_width(), 32.0], egui::Button::new(label)).clicked() {
                                            pick = Some((k, Some(h.clone())));
                                        }
                                    }
                                    if hosts.is_empty() {
                                        ui.label(RichText::new("Kayıtlı sunucu yok; Kasa > Sunucular'dan ekleyin.").color(pal().muted));
                                    }
                                });
                            });
                        }
                        Some(pane) => {
                            let status = pane.session.status();
                            match &status {
                                Status::Connected | Status::Closed(_) => {
                                    pane.view.split_keys.clone_from(&split_keys);
                                    if pane.view.show(ui, &mut pane.session, scheme, term_font.clone()) && n > 1 && !focused_pane {
                                        focus_to = Some(k);
                                    }
                                    if let Some(down) = pane.view.split_request.take() {
                                        split_pane = Some((k, down));
                                    }
                                    if std::mem::take(&mut pane.view.close_request) {
                                        close_pane = Some(k);
                                    }
                                }
                                _ => {
                                    let text = match &pane.target {
                                        Some(t) => format!("{} bağlanıyor…", t.address),
                                        None => "Windows izni bekleniyor…".to_string(),
                                    };
                                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                                        ui.centered_and_justified(|ui| {
                                            ui.label(RichText::new(text).color(pal().muted).size(16.0));
                                        });
                                    });
                                }
                            }
                            if let Status::Closed(msg) = &status {
                                let bar = egui::Rect::from_min_size(rect.left_bottom() - Vec2::new(0.0, 48.0), Vec2::new(rect.width(), 48.0));
                                ui.painter().rect_filled(bar, 0.0, pal().card);
                                ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(Vec2::new(14.0, 8.0))), |ui| {
                                    ui.horizontal_centered(|ui| {
                                        ui.label(RichText::new(format!("⚠ {msg}")).color(pal().text));
                                        let label = if pane.target.is_some() { "↻ Yeniden bağlan" } else { "↻ Yeniden başlat" };
                                        if ui.add(accent_button(label)).clicked() {
                                            reconnect = Some(k);
                                        }
                                        let close_label = if n > 1 { "Bölmeyi kapat" } else { "Sekmeyi kapat" };
                                        if ui.button(close_label).clicked() {
                                            close_pane = Some(k);
                                        }
                                    });
                                });
                            }
                            if let Status::Prompt(p) = &status
                                && !modal_shown {
                                    modal_shown = true;
                                    if let Some(r) = prompt_modal(&ctx, p, pw_input) {
                                        reply = Some((k, r));
                                    }
                                }
                        }
                    }
                    if n > 1 && focused_pane {
                        ui.painter().rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(1.5, pal().accent.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                    }
                });
            }
        });

        if let Some(k) = focus_to
            && let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i) {
                tt.focus = k;
            }
        if let Some((k, down)) = split_pane {
            if let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i) {
                tt.focus = k;
            }
            self.split_tab(i, down);
        }
        if let Some((k, r)) = reply
            && let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i)
                && let Some(Some(p)) = tt.panes.get_mut(k) {
                    p.session.reply(r);
                    p.view.want_focus = true;
                }
        if let Some((k, host)) = pick {
            let pane = match &host {
                Some(h) => self.ssh_pane(&ctx, h),
                None => self.local_pane(&ctx, None),
            };
            if let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i)
                && let Some(slot) = tt.panes.get_mut(k) {
                    *slot = Some(pane);
                    tt.focus = k;
                }
        }
        if let Some(k) = close_pane {
            let mut close_tab = false;
            if let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i) {
                if tt.panes.len() > 1 {
                    tt.panes.remove(k);
                    tt.layout.remove_leaf(k);
                    tt.focus = k.min(tt.panes.len() - 1);
                    tt.focus_now();
                } else {
                    close_tab = true;
                }
            }
            if close_tab {
                self.close_tab(i);
            }
        } else if let Some(k) = reconnect {
            let (hid, target, shell) = match self.tabs.get(i) {
                Some(Tab { kind: TabKind::Term(tt), .. }) => match tt.panes.get(k) {
                    Some(Some(p)) => (p.host_id, p.target.clone(), p.shell.clone()),
                    _ => Default::default(),
                },
                _ => Default::default(),
            };
            let pane = self.pane_like(&ctx, hid, target, shell);
            if let Some(Tab { kind: TabKind::Term(tt), .. }) = self.tabs.get_mut(i)
                && let Some(slot) = tt.panes.get_mut(k) {
                    *slot = Some(pane);
                }
        }
    }
}
