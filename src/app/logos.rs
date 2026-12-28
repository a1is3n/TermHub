//! Logos (PNG) on the headings and cards of the host list, chosen by the person.

use super::shortcuts::host_action;
use super::*;
use std::sync::mpsc::{Receiver, channel};

/// Logos are stored no larger than this on a side.
const SIDE: u32 = 128;

#[derive(Default)]
pub(super) struct Logos {
    /// Loaded pictures by file name; `None` for one that cannot be read.
    loaded: HashMap<String, Option<egui::TextureHandle>>,
    /// The heading or server a file is being chosen for, and where the choice arrives.
    picking: Option<(String, Receiver<Option<PathBuf>>)>,
    /// What went wrong with the last choice, to show.
    error: Option<String>,
}

fn read_png(path: &std::path::Path) -> Result<image::RgbaImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Logo okunamadı: {e}"))?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).map_err(|_| "Bu dosya bir PNG resmi değil".to_string())?;
    Ok(if img.width().max(img.height()) > SIDE { img.thumbnail(SIDE, SIDE) } else { img }.to_rgba8())
}

/// The picture fitted into the square, keeping its shape.
pub(super) fn paint_logo(p: &egui::Painter, t: &egui::TextureHandle, square: egui::Rect) {
    let s = t.size_vec2();
    let r = egui::Rect::from_center_size(square.center(), s * (square.width() / s.x.max(s.y)));
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    p.image(t.id(), r, uv, Color32::WHITE);
}

impl App {
    pub(super) fn host_logo(&mut self, ctx: &egui::Context, id: u64) -> Option<egui::TextureHandle> {
        self.logo(ctx, &host_action(id))
    }

    /// The logo row in the server's form. A server not saved yet has id 0; see `adopt_new_logo`.
    pub(super) fn host_logo_field(&mut self, ui: &mut egui::Ui, h: &Host) {
        let logo = self.host_logo(ui.ctx(), h.id);
        ui.label(RichText::new("Logo (PNG)").color(pal().muted).size(12.0));
        ui.horizontal(|ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
            host_icon(ui.painter(), h, logo.as_ref(), rect);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Logo (PNG) seç");
            let pick = ui.button(if logo.is_some() { "Değiştir…" } else { "PNG seç…" }).clicked();
            if pick || resp.clicked() {
                self.pick_logo(ui.ctx(), host_action(h.id));
            }
            if logo.is_some() && ui.button("Kaldır").clicked() {
                self.remove_logo(&host_action(h.id));
            }
        });
    }

    /// Drops a logo chosen for a new server whose form was closed without saving.
    pub(super) fn drop_new_logo(&mut self) {
        let new = host_action(0);
        if self.logos.picking.as_ref().is_some_and(|(k, _)| *k == new) {
            self.logos.picking = None;
        }
        self.remove_logo(&new);
    }

    /// The new server got its id: what was chosen in its form (or still is being) becomes its own.
    pub(super) fn adopt_new_logo(&mut self, id: u64) {
        let new = host_action(0);
        if let Some((k, _)) = &mut self.logos.picking
            && *k == new
        {
            *k = host_action(id);
        }
        if let Some(file) = self.store.icons.remove(&new) {
            self.store.icons.insert(host_action(id), file);
        }
    }

    pub(super) fn copy_host_logo(&mut self, from: u64, to: u64) {
        if let Some(file) = self.store.icons.get(&host_action(from)).cloned()
            && let Err(e) = self.set_logo(&host_action(to), &store::icon_dir().join(file))
        {
            self.logos.error = Some(e);
        }
    }

    pub(super) fn remove_host_logo(&mut self, id: u64) {
        self.remove_logo(&host_action(id));
    }

    fn logo(&mut self, ctx: &egui::Context, key: &str) -> Option<egui::TextureHandle> {
        let file = self.store.icons.get(key)?;
        if let Some(t) = self.logos.loaded.get(file) {
            return t.clone();
        }
        let t = read_png(&store::icon_dir().join(file)).ok().map(|img| {
            let size = [img.width() as usize, img.height() as usize];
            ctx.load_texture(file.as_str(), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
        });
        self.logos.loaded.insert(file.clone(), t.clone());
        t
    }

    /// A heading in the host list: its logo (click to choose or remove one), name and count.
    /// `wish` gets the heading's key and true to choose a logo, false to remove it.
    pub(super) fn heading(&mut self, ui: &mut egui::Ui, key: &str, name: &str, count: usize, big: bool, wish: &mut Option<(String, bool)>) {
        let logo = self.logo(ui.ctx(), key);
        let side = if big { 32.0 } else { 22.0 };
        ui.horizontal(|ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
            match &logo {
                Some(t) => paint_logo(ui.painter(), t, rect),
                None => {
                    let line = if resp.hovered() { pal().accent } else { pal().card_hover };
                    ui.painter().rect_stroke(rect.shrink(1.0), 6.0, Stroke::new(1.0, line), egui::StrokeKind::Inside);
                    let c = if resp.hovered() { pal().text } else { pal().muted };
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "+", FontId::proportional(side * 0.55), c);
                }
            }
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Logo (PNG) seç");
            if logo.is_none() {
                if resp.clicked() {
                    *wish = Some((key.to_string(), true));
                }
            } else {
                egui::Popup::menu(&resp).show(|ui| {
                    if ui.button("Logoyu değiştir…").clicked() {
                        *wish = Some((key.to_string(), true));
                    }
                    if ui.button("Logoyu kaldır").clicked() {
                        *wish = Some((key.to_string(), false));
                    }
                });
            }
            let text = RichText::new(name).strong();
            ui.label(if big { text.size(17.0) } else { text.size(13.0).color(pal().muted) });
            ui.label(RichText::new(count.to_string()).size(12.0).color(pal().muted));
        });
        if big {
            ui.separator();
        }
        ui.add_space(4.0);
    }

    pub(super) fn pick_logo(&mut self, ctx: &egui::Context, key: String) {
        if self.logos.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        winsys::pick_png(move |path| {
            let _ = tx.send(path);
            ctx.request_repaint();
        });
        self.logos.picking = Some((key, rx));
    }

    /// Each frame: takes the chosen file, if the dialog has been answered.
    pub(super) fn logo_picked(&mut self) {
        let Some((key, rx)) = &self.logos.picking else { return };
        let answer = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            other => other.ok().flatten(),
        };
        let key = key.clone();
        self.logos.picking = None;
        if let Some(path) = answer
            && let Err(e) = self.set_logo(&key, &path)
        {
            self.logos.error = Some(e);
        }
    }

    pub(super) fn logo_error(&mut self, ctx: &egui::Context) {
        if let Some(e) = self.logos.error.take() {
            self.notify(ctx, e);
        }
    }

    /// Keeps a small copy of the picture, so the original may be moved or deleted.
    fn set_logo(&mut self, key: &str, path: &std::path::Path) -> Result<(), String> {
        if !self.store.can_save() {
            return Err("Kasa bu oturumda kaydedilemiyor; logo eklenmedi".into());
        }
        let img = read_png(path)?;
        let file = format!("logo-{}.png", self.store.new_id());
        let dir = store::icon_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("Logo kaydedilemedi: {e}"))?;
        img.save_with_format(dir.join(&file), image::ImageFormat::Png).map_err(|e| format!("Logo kaydedilemedi: {e}"))?;
        self.remove_logo(key);
        self.store.icons.insert(key.to_string(), file);
        self.store.save();
        Ok(())
    }

    pub(super) fn remove_logo(&mut self, key: &str) {
        if !self.store.can_save() {
            return;
        }
        if let Some(old) = self.store.icons.remove(key) {
            self.logos.loaded.remove(&old);
            self.store.save();
            // Only ever our own copy, never a path from elsewhere.
            if crate::sftp::safe_local_name(&old) {
                let _ = std::fs::remove_file(store::icon_dir().join(old));
            }
        }
    }
}
