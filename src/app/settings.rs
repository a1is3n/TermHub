//! Appearance and settings screens, and the colour/font side panel.

use super::*;

impl App {
    pub(super) fn appearance_view(&mut self, ui: &mut egui::Ui) {
        header(ui, "Görünüm ve Renkler", "Bir temaya tıklayın; terminaller ve bütün arayüz hemen değişir.");
        let mut changed = false;
        {
            let s = &mut self.store.settings;
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                changed |= appearance_ui(ui, s, "page");
            });
        }
        ui.add_space(12.0);
        let schemes = theme::schemes();
        let fonts = theme::available_fonts(ui.ctx());
        let family = if fonts.contains(&self.store.settings.font) {
            theme::terminal_family(&self.store.settings.font)
        } else {
            egui::FontFamily::Monospace
        };
        let font = FontId::new(13.0, family);
        let current = self.store.settings.scheme;
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let avail = ui.available_width();
            let per_row = ((avail + 12.0) / 252.0).floor().max(1.0) as usize;
            let w = (avail - 12.0 * (per_row as f32 - 1.0)) / per_row as f32;
            for (row_i, row) in schemes.chunks(per_row).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for (k, sc) in row.iter().enumerate() {
                        let idx = row_i * per_row + k;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 92.0), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(rect, 10.0, sc.bg);
                        let sel = idx == current;
                        let stroke = if sel {
                            Stroke::new(2.5, pal().accent)
                        } else if resp.hovered() {
                            Stroke::new(1.0, pal().text)
                        } else {
                            Stroke::new(1.0, pal().card_hover)
                        };
                        p.rect_stroke(rect, 10.0, stroke, egui::StrokeKind::Inside);
                        let x = rect.left() + 12.0;
                        p.text(egui::pos2(x, rect.top() + 10.0), egui::Align2::LEFT_TOP, sc.name, FontId::proportional(13.0), sc.fg);
                        let mut job = egui::text::LayoutJob::default();
                        let mut put = |t: &str, c: Color32| job.append(t, 0.0, egui::TextFormat::simple(font.clone(), c));
                        put("kullanici@sunucu", sc.ansi[10]);
                        put(":~$ ", sc.fg);
                        put("ls", sc.fg);
                        let g = p.layout_job(job);
                        p.galley(egui::pos2(x, rect.top() + 34.0), g, sc.fg);
                        for (j, c) in sc.ansi[..8].iter().enumerate() {
                            let r = egui::Rect::from_min_size(egui::pos2(x + j as f32 * 16.0, rect.top() + 62.0), Vec2::splat(12.0));
                            p.rect_filled(r, 3.0, *c);
                        }
                        if sel {
                            p.text(rect.right_top() + Vec2::new(-12.0, 10.0), egui::Align2::RIGHT_TOP, "✔", FontId::proportional(14.0), pal().accent);
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            pick = Some(idx);
                        }
                    }
                });
                ui.add_space(12.0);
            }
        });
        if let Some(i) = pick {
            self.store.settings.scheme = i;
            changed = true;
        }
        if changed {
            self.store.save();
        }
    }

    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui) {
        header(ui, "Ayarlar", "Terminal görünümü, bağlantı seçenekleri ve yedekleme.");
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if self.screenshot.is_some() && std::env::var("TERMHUB_SHOT_BACKUP").is_ok() {
            area = area.vertical_scroll_offset(470.0); // screenshot test: show the backup card
        }
        area.show(ui, |ui| self.settings_body(ui));
    }

    fn settings_body(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let s = &mut self.store.settings;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Terminal").strong());
            ui.add_space(6.0);
            changed |= appearance_ui(ui, s, "settings");
            ui.add_space(8.0);
            preview(ui, s);
            ui.add_space(8.0);
            egui::Grid::new("settings").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                ui.label("Geçmiş (satır)");
                changed |= ui.add(egui::DragValue::new(&mut s.scrollback).range(100..=200_000).speed(100)).changed();
                ui.end_row();
                ui.label("Yerel kabuk");
                changed |= ui.text_edit_singleline(&mut s.local_shell).changed();
                ui.end_row();
                ui.label("Açılışta yerel terminal");
                changed |= ui.checkbox(&mut s.local_on_start, "Program açılınca bir sekme aç").changed();
                ui.end_row();
            });
        });
        ui.add_space(12.0);
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("SSH").strong());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Bağlantıyı canlı tut (saniye, 0 = kapalı)");
                changed |= ui.add(egui::DragValue::new(&mut s.keepalive).range(0..=3600)).changed();
            });
            ui.label(RichText::new("Yeni geçmiş boyutu yeni açılan sekmelerde geçerli olur.").color(pal().muted).size(12.0));
        });
        if changed {
            self.store.save();
        }
        ui.add_space(12.0);
        self.backup_card(ui);
        ui.add_space(12.0);
        ui.label(RichText::new(format!("Veriler: {}", store::data_path().display())).color(pal().muted).size(12.0));
        ui.label(RichText::new("Parolalar Windows'un kullanıcıya özel şifrelemesiyle (DPAPI) saklanır.").color(pal().muted).size(12.0));
    }
}

/// The side panel: size, font list and theme list, all plain clickable rows so nothing closes.
pub(super) fn appearance_panel(ui: &mut egui::Ui, s: &mut store::Settings) -> bool {
    let mut changed = false;
    ui.label(RichText::new("Yazı boyutu").color(pal().muted).size(12.0));
    changed |= ui
        .add(egui::Slider::new(&mut s.font_size, store::MIN_FONT_SIZE..=store::MAX_FONT_SIZE).step_by(1.0))
        .on_hover_text("Terminalde Ctrl + fare tekerleği ile de değişir")
        .changed();
    ui.add_space(8.0);
    ui.label(RichText::new("Yazı tipi").color(pal().muted).size(12.0));
    for f in theme::available_fonts(ui.ctx()) {
        let sel = s.font == f;
        let r = ui.add_sized(
            [ui.available_width(), 24.0],
            egui::Button::selectable(sel, RichText::new(f.as_str()).family(theme::terminal_family(&f))),
        );
        if r.clicked() && !sel {
            s.font = f.clone();
            changed = true;
        }
    }
    ui.add_space(8.0);
    ui.label(RichText::new("Renk teması").color(pal().muted).size(12.0));
    egui::ScrollArea::vertical().id_salt("theme-list").auto_shrink(false).show(ui, |ui| {
        for (i, sc) in theme::schemes().iter().enumerate() {
            let sel = s.scheme == i;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(rect, 6.0, sc.bg);
            let stroke = if sel {
                Stroke::new(2.0, pal().accent)
            } else if resp.hovered() {
                Stroke::new(1.0, pal().text)
            } else {
                Stroke::new(1.0, pal().card_hover)
            };
            p.rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
            p.text(rect.left_center() + Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER, sc.name, FontId::proportional(13.0), sc.fg);
            for (j, c) in sc.ansi[1..7].iter().enumerate() {
                let r = egui::Rect::from_center_size(rect.right_center() - Vec2::new(14.0 + j as f32 * 12.0, 0.0), Vec2::splat(9.0));
                p.rect_filled(r, 2.0, *c);
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !sel {
                s.scheme = i;
                changed = true;
            }
            ui.add_space(4.0);
        }
    });
    changed
}

// ---------- small widgets ----------

/// Colour scheme, font and size pickers (settings page and the terminal's "Görünüm" menu).
pub(super) fn appearance_ui(ui: &mut egui::Ui, s: &mut store::Settings, id: &str) -> bool {
    let mut changed = false;
    let schemes = theme::schemes();
    let fonts = theme::available_fonts(ui.ctx());
    egui::Grid::new(("appearance", id)).num_columns(2).spacing([20.0, 10.0]).show(ui, |ui| {
        ui.label("Renk teması");
        let cur = s.scheme.min(schemes.len() - 1);
        egui::ComboBox::from_id_salt(("scheme", id)).selected_text(schemes[cur].name).height(420.0).width(200.0).show_ui(ui, |ui| {
            for (i, sc) in schemes.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(46.0, 16.0), Sense::hover());
                    ui.painter().rect_filled(r, 3.0, sc.bg);
                    for (k, c) in [sc.fg, sc.ansi[1], sc.ansi[2], sc.ansi[4]].iter().enumerate() {
                        let dot = egui::Rect::from_min_size(r.min + Vec2::new(5.0 + k as f32 * 10.0, 4.0), Vec2::splat(8.0));
                        ui.painter().rect_filled(dot, 2.0, *c);
                    }
                    changed |= ui.selectable_value(&mut s.scheme, i, sc.name).changed();
                });
            }
        });
        ui.end_row();
        ui.label("Yazı tipi");
        egui::ComboBox::from_id_salt(("font", id)).selected_text(s.font.clone()).width(200.0).show_ui(ui, |ui| {
            for f in &fonts {
                let r = ui.selectable_value(&mut s.font, f.clone(), RichText::new(f).family(theme::terminal_family(f)));
                changed |= r.changed();
            }
        });
        ui.end_row();
        ui.label("Yazı boyutu");
        changed |= ui
            .add(egui::Slider::new(&mut s.font_size, store::MIN_FONT_SIZE..=store::MAX_FONT_SIZE).step_by(1.0))
            .on_hover_text("Terminalde Ctrl + fare tekerleği ile de değişir")
            .changed();
        ui.end_row();
    });
    changed
}

/// A small terminal sample in the chosen scheme and font.
pub(super) fn preview(ui: &mut egui::Ui, s: &store::Settings) {
    let sc = theme::scheme(s.scheme);
    let fonts = theme::available_fonts(ui.ctx());
    let family = if fonts.contains(&s.font) { theme::terminal_family(&s.font) } else { egui::FontFamily::Monospace };
    let font = FontId::new(s.font_size.min(20.0), family);
    Frame::new().fill(sc.bg).corner_radius(8).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut job = egui::text::LayoutJob::default();
        let mut put = |t: &str, c: Color32| job.append(t, 0.0, egui::TextFormat::simple(font.clone(), c));
        put("kullanici@sunucu", sc.ansi[10]);
        put(":", sc.fg);
        put("~/projeler", sc.ansi[12]);
        put("$ ls -la
", sc.fg);
        put("drwxr-xr-x  ", sc.fg);
        put("uygulama", sc.ansi[4]);
        put("   ", sc.fg);
        put("baslat.sh", sc.ansi[2]);
        put("   ", sc.fg);
        put("hata.log
", sc.ansi[1]);
        put("Kalın ve renkli: ", sc.fg);
        put("sarı ", sc.ansi[3]);
        put("mor ", sc.ansi[5]);
        put("camgöbeği", sc.ansi[6]);
        ui.label(job);
    });
}
