//! Small shared widgets: buttons, cards, rows, file list, prompt dialog.

use super::*;

pub(super) fn accent_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(theme::on_fill(pal().accent)).strong()).fill(pal().accent)
}

pub(super) fn card_frame() -> Frame {
    Frame::new().fill(pal().card).corner_radius(10).inner_margin(Margin::same(14))
}

pub(super) fn header(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(20.0).strong());
    ui.label(RichText::new(sub).color(pal().muted));
    ui.add_space(12.0);
}

pub(super) fn field(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(RichText::new(label).color(pal().muted).size(12.0));
    ui.add(egui::TextEdit::singleline(value).hint_text(hint.to_string()).desired_width(f32::INFINITY));
    ui.add_space(6.0);
}

pub(super) fn empty_state(ui: &mut egui::Ui, icon: &str, title: &str, sub: &str) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(42.0).color(pal().muted));
        ui.add_space(8.0);
        ui.label(RichText::new(title).size(17.0).strong());
        ui.label(RichText::new(sub).color(pal().muted));
    });
}

pub(super) fn nav_item(ui: &mut egui::Ui, icon: &str, name: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let fill = if selected {
        pal().card_hover
    } else if resp.hovered() {
        pal().card
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    let color = if selected { pal().text } else { pal().muted };
    ui.painter().text(
        rect.left_center() + Vec2::new(14.0, 0.0),
        egui::Align2::LEFT_CENTER,
        icon,
        FontId::proportional(15.0),
        if selected { pal().accent } else { color },
    );
    ui.painter().text(rect.left_center() + Vec2::new(42.0, 0.0), egui::Align2::LEFT_CENTER, name, FontId::proportional(14.0), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Returns the response and whether its close cross was clicked.
pub(super) fn tab_button(ui: &mut egui::Ui, title: &str, selected: bool, color: Color32, closable: bool, id: Option<egui::Id>) -> (egui::Response, bool) {
    let font = FontId::proportional(13.0);
    let galley = ui.ctx().fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::single_section(
            title.to_string(),
            egui::TextFormat::simple(font.clone(), if selected { pal().text } else { pal().muted }),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(180.0);
        f.layout_job(job)
    });
    let w = galley.size().x + 34.0 + if closable { 22.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
    let resp = match id {
        Some(id) => ui.interact(rect, id, Sense::click_and_drag()),
        None => resp,
    };
    let fill = if selected {
        pal().main
    } else if resp.hovered() {
        pal().card
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().circle_filled(rect.left_center() + Vec2::new(14.0, 0.0), 4.0, color);
    let gh = galley.size().y;
    ui.painter().galley(rect.left_center() + Vec2::new(26.0, -gh / 2.0), galley, pal().text);
    let mut x_clicked = false;
    if closable {
        let xr = egui::Rect::from_center_size(rect.right_center() - Vec2::new(14.0, 0.0), Vec2::splat(18.0));
        let hovered_x = resp.hover_pos().map(|p| xr.contains(p)).unwrap_or(false);
        if hovered_x {
            ui.painter().rect_filled(xr, 4.0, pal().card_hover);
        }
        ui.painter().text(xr.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(14.0), if hovered_x { pal().text } else { pal().muted });
        if resp.clicked() && hovered_x {
            x_clicked = true;
        }
    }
    (resp, x_clicked)
}

/// A server's logo, or the first letter of its name on its colour.
pub(super) fn host_icon(p: &egui::Painter, h: &Host, logo: Option<&egui::TextureHandle>, rect: egui::Rect) {
    if let Some(t) = logo {
        return super::logos::paint_logo(p, t, rect);
    }
    p.rect_filled(rect, 9.0, HOST_COLORS[h.color % HOST_COLORS.len()]);
    let initial: String = h.title().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    p.text(rect.center(), egui::Align2::CENTER_CENTER, initial, FontId::proportional(18.0), Color32::WHITE);
}

/// 0 select, 1 connect, 2 edit, 3 sftp, 4 duplicate, 5 delete.
pub(super) fn host_card(ui: &mut egui::Ui, h: &Host, logo: Option<&egui::TextureHandle>, w: f32, selected: bool) -> Option<u8> {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 66.0), Sense::click());
    let mut action = None;
    let hovered = resp.hovered();
    let fill = if hovered || selected { pal().card_hover } else { pal().card };
    let p = ui.painter().clone();
    p.rect_filled(rect, 10.0, fill);
    if selected {
        p.rect_stroke(rect, 10.0, Stroke::new(1.0, pal().accent), egui::StrokeKind::Inside);
    }
    let icon = egui::Rect::from_min_size(rect.left_top() + Vec2::new(12.0, 13.0), Vec2::splat(40.0));
    host_icon(&p, h, logo, icon);
    let text_x = icon.right() + 12.0;
    let max_w = (rect.right() - text_x - 36.0).max(20.0);
    let mut job = egui::text::LayoutJob::single_section(h.title(), egui::TextFormat::simple(FontId::proportional(14.5), pal().text));
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    let title = p.layout_job(job);
    p.galley(egui::pos2(text_x, rect.top() + 14.0), title, pal().text);
    let user = if h.username.is_empty() && !h.is_rdp() { "root".to_string() } else { h.username.clone() };
    let kind = if h.is_rdp() { "rdp" } else { "ssh" };
    let sub_text = if user.is_empty() { kind.to_string() } else { format!("{kind}, {user}") };
    let mut job = egui::text::LayoutJob::single_section(sub_text, egui::TextFormat::simple(FontId::proportional(12.0), pal().muted));
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    let sub = p.layout_job(job);
    p.galley(egui::pos2(text_x, rect.top() + 36.0), sub, pal().muted);
    if hovered {
        let er = egui::Rect::from_center_size(rect.right_center() - Vec2::new(20.0, 0.0), Vec2::splat(26.0));
        let over = resp.hover_pos().map(|q| er.contains(q)).unwrap_or(false);
        p.rect_filled(er, 6.0, if over { pal().field } else { Color32::TRANSPARENT });
        p.text(er.center(), egui::Align2::CENTER_CENTER, "✏", FontId::proportional(14.0), if over { pal().text } else { pal().muted });
        if resp.clicked() && over {
            return Some(2);
        }
    }
    if resp.double_clicked() {
        action = Some(1);
    } else if resp.clicked() {
        action = Some(0);
    }
    let resp = resp.on_hover_text(format!("{}@{}:{}  ·  çift tıkla: bağlan", user, h.address, h.port));
    resp.context_menu(|ui| {
        if ui.button("🖥  Bağlan").clicked() {
            action = Some(1);
            ui.close();
        }
        if !h.is_rdp() && ui.button("📁  SFTP").clicked() {
            action = Some(3);
            ui.close();
        }
        if ui.button("✏  Düzenle").clicked() {
            action = Some(2);
            ui.close();
        }
        if ui.button("⧉  Çoğalt").clicked() {
            action = Some(4);
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new("🗑  Sil").color(pal().danger)).clicked() {
            action = Some(5);
            ui.close();
        }
    });
    action
}

pub(super) fn list_row(ui: &mut egui::Ui, icon: &str, title: &str, sub: &str, buttons: impl FnOnce(&mut egui::Ui)) {
    Frame::new().fill(pal().card).corner_radius(10).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).size(18.0).color(pal().accent));
            ui.vertical(|ui| {
                ui.label(RichText::new(title).strong());
                ui.label(RichText::new(sub).color(pal().muted).size(12.0));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), buttons);
        });
    });
    ui.add_space(6.0);
}

pub(super) fn file_list(ui: &mut egui::Ui, id: &str, entries: &[Entry], sel: &mut Option<String>, mut open: impl FnMut(&Entry)) {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show_rows(ui, 24.0, entries.len(), |ui, range| {
        for i in range {
            let e = &entries[i];
            let icon = if e.is_dir { "📁" } else { "📄" };
            let size = if e.is_dir { String::new() } else { sftp::human(e.size) };
            let r = ui.add_sized([ui.available_width(), 22.0], egui::Button::selectable(sel.as_deref() == Some(e.name.as_str()), format!("{icon}  {}    {size}", e.name)));
            if r.double_clicked() && e.is_dir {
                open(e);
            } else if r.clicked() {
                *sel = Some(e.name.clone());
            }
        }
    });
}

pub(super) fn prompt_modal(ctx: &egui::Context, p: &Prompt, pw: &mut String) -> Option<Reply> {
    let mut out = None;
    egui::Modal::new(egui::Id::unique("prompt")).frame(card_frame().inner_margin(Margin::same(20))).show(ctx, |ui| {
        ui.set_width(420.0);
        match p {
            Prompt::HostKey { host, key_type, fingerprint, changed } => {
                if *changed {
                    ui.label(RichText::new("⚠ Sunucu anahtarı değişti!").size(17.0).strong().color(pal().danger));
                    ui.label("Bu sunucunun anahtarı daha önce kaydedilenden farklı. Biri araya girmiş olabilir. Emin değilseniz bağlanmayın.");
                } else {
                    ui.label(RichText::new("Yeni sunucu").size(17.0).strong());
                    ui.label("Bu sunucuya ilk kez bağlanıyorsunuz. Parmak izini doğrulayıp devam edin.");
                }
                ui.add_space(8.0);
                ui.label(RichText::new(host.as_str()).strong());
                ui.label(RichText::new(format!("{key_type}\n{fingerprint}")).monospace().color(pal().muted));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(accent_button("Kabul et ve bağlan")).clicked() {
                        out = Some(Reply::Accept(true));
                    }
                    if ui.button("Vazgeç").clicked() {
                        out = Some(Reply::Accept(false));
                    }
                });
            }
            Prompt::Password { who, retry, note } => {
                ui.label(RichText::new("Parola gerekli").size(17.0).strong());
                if let Some(n) = note {
                    ui.label(RichText::new(n.as_str()).color(pal().danger));
                }
                if *retry {
                    ui.label(RichText::new("Parola yanlış, tekrar deneyin.").color(pal().danger));
                }
                ui.label(who.as_str());
                ui.add_space(8.0);
                let r = ui.add(egui::TextEdit::singleline(pw).password(true).desired_width(f32::INFINITY));
                r.request_focus();
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(accent_button("Bağlan")).clicked() || enter {
                        out = Some(Reply::Password(Some(std::mem::take(pw))));
                    }
                    if ui.button("Vazgeç").clicked() {
                        pw.clear();
                        out = Some(Reply::Password(None));
                    }
                });
            }
        }
    });
    out
}

/// A yes/no box for destructive actions: `Some(true)` = confirmed, `Some(false)` = cancelled
/// (button or Escape), `None` = still open.
pub(super) fn confirm_modal(ctx: &egui::Context, id: &str, title: &str, question: &str) -> Option<bool> {
    let mut out = None;
    egui::Modal::new(egui::Id::unique(("confirm", id))).frame(card_frame().inner_margin(Margin::same(20))).show(ctx, |ui| {
        ui.set_width(400.0);
        ui.label(RichText::new(title).size(17.0).strong());
        ui.add_space(6.0);
        ui.label(question);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("🗑 Sil").color(theme::on_fill(pal().danger)).strong()).fill(pal().danger)).clicked() {
                out = Some(true);
            }
            if ui.button("Vazgeç").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                out = Some(false);
            }
        });
    });
    out
}
