//! Backup card in Settings, the automatic backup a few seconds after a change, and import.

use super::*;
use crate::backup;
use std::sync::Mutex;

/// Seconds to wait after the last change before an automatic backup.
const AUTO_DELAY: f64 = 5.0;

/// Where the file went and the hash of what it holds, or the error.
type JobResult = Result<(String, u64), String>;

/// State of the backup card and the automatic backup.
#[derive(Default)]
pub(super) struct BackupState {
    pass1: String,
    pass2: String,
    imp_path: String,
    imp_pass: String,
    /// Result of the last action, and whether it is an error.
    status: Option<(String, bool)>,
    /// Revision of the vault last looked at, and when a change was seen.
    seen_rev: u64,
    due: Option<f64>,
    /// Hash of what the last backup held: an unchanged vault is not written again.
    last_hash: Option<u64>,
    job: Option<Arc<Mutex<Option<JobResult>>>>,
    /// Things left out of the backup being written (shown with its result).
    job_warnings: Vec<String>,
    drives: Option<Vec<PathBuf>>,
}

fn hash_of(p: &backup::Payload) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(p).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn now_text() -> String {
    chrono::Local::now().format("%d.%m.%Y %H:%M").to_string()
}

impl App {
    fn backup_ready(&self) -> bool {
        !self.store.backup.dir.trim().is_empty() && !self.store.backup.pass_enc.is_empty()
    }

    /// Everything a backup needs, gathered on this thread (the secrets are opened here).
    /// `None` when nothing changed since the last one and `force` is off.
    #[allow(clippy::type_complexity)]
    fn backup_prepare(&self, force: bool) -> Option<Result<(backup::Payload, Vec<String>, String, PathBuf, u64), String>> {
        let Some(pass) = store::unprotect(&self.store.backup.pass_enc) else {
            return Some(Err("Yedek parolası açılamadı; Ayarlar'dan yeniden girin".into()));
        };
        let (mut p, warn) = backup::collect(&self.store, self.store.backup.with_settings);
        let hash = hash_of(&p);
        if !force && self.bk.last_hash == Some(hash) {
            return None;
        }
        p.created = now_text();
        Some(Ok((p, warn, pass, PathBuf::from(self.store.backup.dir.trim()), hash)))
    }

    /// Write a backup on a worker thread (sealing takes a moment on purpose).
    pub(super) fn backup_start(&mut self, force: bool) {
        if self.bk.job.is_some() || !self.backup_ready() {
            return;
        }
        match self.backup_prepare(force) {
            None => {}
            Some(Err(e)) => self.bk.status = Some((e, true)),
            Some(Ok((p, warn, pass, dir, hash))) => {
                self.bk.job_warnings = warn;
                let slot = Arc::new(Mutex::new(None));
                let out = slot.clone();
                std::thread::spawn(move || {
                    let r = backup::seal(&p, &pass).and_then(|b| backup::write(&dir, &b, force)).map(|path| (path.display().to_string(), hash));
                    if let Ok(mut o) = out.lock() {
                        *o = Some(r);
                    }
                });
                self.bk.job = Some(slot);
            }
        }
    }

    /// Called every frame: notice changes, start the automatic backup, collect the result.
    pub(super) fn backup_tick(&mut self, ctx: &egui::Context) {
        if self.store.demo {
            return;
        }
        let now = ctx.input(|i| i.time);
        let rev = self.store.revision.get();
        if rev != self.bk.seen_rev {
            self.bk.seen_rev = rev;
            if self.store.backup.auto && self.backup_ready() {
                self.bk.due = Some(now + AUTO_DELAY);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(AUTO_DELAY + 0.1));
            }
        }
        if let Some(job) = &self.bk.job {
            let done = job.lock().ok().and_then(|mut r| r.take());
            if let Some(r) = done {
                self.bk.job = None;
                match r {
                    Ok((path, hash)) => {
                        self.bk.last_hash = Some(hash);
                        self.store.backup.last = now_text();
                        self.store.save();
                        let warn = std::mem::take(&mut self.bk.job_warnings);
                        self.bk.status = Some(if warn.is_empty() {
                            (format!("Yedeklendi: {path}"), false)
                        } else {
                            (format!("Yedeklendi: {path}. Eksik kalanlar: {}", warn.join("; ")), true)
                        });
                    }
                    Err(e) => {
                        let msg = format!("Yedeklenemedi: {e}");
                        self.notify(ctx, msg.clone());
                        self.bk.status = Some((msg, true));
                    }
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        if let Some(t) = self.bk.due
            && now >= t
            && self.bk.job.is_none()
        {
            self.bk.due = None;
            self.backup_start(false);
        }
    }

    /// On closing the window: a change not yet backed up is written now.
    pub(super) fn backup_on_exit(&mut self) {
        if self.bk.due.is_none() || !self.store.backup.auto {
            return;
        }
        if let Some(Ok((p, _, pass, dir, _))) = self.backup_prepare(false) {
            let _ = backup::seal(&p, &pass).and_then(|b| backup::write(&dir, &b, false));
        }
    }

    fn backup_import(&mut self, ctx: &egui::Context) {
        let path = PathBuf::from(self.bk.imp_path.trim());
        let pass = if self.bk.imp_pass.is_empty() {
            store::unprotect(&self.store.backup.pass_enc).unwrap_or_default()
        } else {
            self.bk.imp_pass.clone()
        };
        let r = std::fs::read(&path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|bytes| backup::open(&bytes, &pass));
        match r {
            Err(e) => self.bk.status = Some((e, true)),
            Ok(p) => {
                // The vault as it was, in case the import is not what was wanted.
                let data = store::data_path();
                if data.exists() {
                    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
                    let _ = std::fs::copy(&data, data.with_extension(format!("json.ice-aktarma-oncesi-{stamp}")));
                }
                let created = p.created.clone();
                let sum = backup::apply(&mut self.store, p, &store::key_dir());
                self.store.save();
                // The tunnels and screens read the vault afresh; nothing else to restart.
                let text = format!("İçe aktarıldı ({created} tarihli yedek): {}", sum.text());
                self.notify(ctx, "Yedek içe aktarıldı");
                self.bk.status = Some((text, !sum.warnings.is_empty()));
                self.bk.imp_pass.clear();
            }
        }
    }

    pub(super) fn backup_card(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.bk.imp_path.is_empty() && !self.store.backup.dir.trim().is_empty() {
            self.bk.imp_path = PathBuf::from(self.store.backup.dir.trim()).join(backup::FILE_NAME).display().to_string();
        }
        let mut changed = false;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Yedekleme").strong());
            ui.label(
                RichText::new(
                    "Sunucular, parolalar, anahtar dosyaları, komut parçaları, yönlendirmeler ve bilinen sunucular tek bir \
                     dosyada, yedek parolasıyla şifreli saklanır. Klasörü Google Drive'da seçerseniz öbür bilgisayarda \
                     aynı dosyayı “İçe aktar” ile alırsınız.",
                )
                .color(pal().muted)
                .size(12.0),
            );
            ui.add_space(8.0);
            egui::Grid::new("backup").num_columns(2).spacing([20.0, 10.0]).show(ui, |ui| {
                ui.label("Yedek parolası");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.bk.pass1).password(true).hint_text("yeni parola").desired_width(150.0));
                    ui.add(egui::TextEdit::singleline(&mut self.bk.pass2).password(true).hint_text("tekrar").desired_width(150.0));
                    let ok = self.bk.pass1.chars().count() >= backup::MIN_PASSWORD && self.bk.pass1 == self.bk.pass2;
                    if ui.add_enabled(ok, egui::Button::new("Kaydet")).clicked() {
                        let enc = store::protect(&self.bk.pass1);
                        if enc.is_empty() {
                            self.bk.status = Some(("Parola bu bilgisayarda saklanamadı".into(), true));
                        } else {
                            self.store.backup.pass_enc = enc;
                            self.bk.last_hash = None;
                            self.bk.status = Some(("Yedek parolası kaydedildi. Bu parolayı unutmayın: yedek onsuz açılmaz.".into(), false));
                            changed = true;
                        }
                        self.bk.pass1.clear();
                        self.bk.pass2.clear();
                    }
                    let state = if self.store.backup.pass_enc.is_empty() {
                        RichText::new("kayıtlı değil").color(pal().danger)
                    } else {
                        RichText::new("✔ kayıtlı").color(pal().accent)
                    };
                    ui.label(state.size(12.0));
                });
                ui.end_row();
                ui.label("");
                let hint = if !self.bk.pass1.is_empty() && self.bk.pass1.chars().count() < backup::MIN_PASSWORD {
                    format!("En az {} karakter.", backup::MIN_PASSWORD)
                } else if !self.bk.pass2.is_empty() && self.bk.pass1 != self.bk.pass2 {
                    "İki parola aynı değil.".into()
                } else {
                    "Uzun bir parola seçin: yedek dosyası buluta gidiyor.".into()
                };
                ui.label(RichText::new(hint).color(pal().muted).size(12.0));
                ui.end_row();

                ui.label("Yedek klasörü");
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.store.backup.dir).hint_text("G:\\Drive'ım\\TermHub").desired_width(320.0));
                    if r.changed() {
                        changed = true;
                        self.bk.imp_path.clear();
                    }
                    if ui.button("Google Drive'ı bul").clicked() {
                        self.bk.drives = Some(backup::drive_folders());
                    }
                });
                ui.end_row();
                if let Some(found) = self.bk.drives.clone() {
                    ui.label("");
                    ui.vertical(|ui| {
                        if found.is_empty() {
                            ui.label(
                                RichText::new("Google Drive klasörü bulunamadı. Google Drive for desktop kurulu ve oturum açık mı?")
                                    .color(pal().danger)
                                    .size(12.0),
                            );
                        }
                        for f in found {
                            if ui.link(f.display().to_string()).clicked() {
                                if let Err(e) = std::fs::create_dir_all(&f) {
                                    self.bk.status = Some((format!("{}: {e}", f.display()), true));
                                }
                                self.store.backup.dir = f.display().to_string();
                                self.bk.drives = None;
                                self.bk.imp_path.clear();
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                }

                ui.label("");
                ui.vertical(|ui| {
                    changed |= ui.checkbox(&mut self.store.backup.auto, "Her değişiklikten sonra kendiliğinden yedekle").changed();
                    changed |= ui.checkbox(&mut self.store.backup.with_settings, "Görünüm ve terminal ayarlarını da yedekle").changed();
                });
                ui.end_row();
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let busy = self.bk.job.is_some();
                if ui.add_enabled(self.backup_ready() && !busy, accent_button("Şimdi yedekle")).clicked() {
                    self.bk.status = None;
                    self.backup_start(true);
                }
                if busy {
                    ui.spinner();
                }
                if !self.store.backup.last.is_empty() {
                    ui.label(RichText::new(format!("Son yedek: {}", self.store.backup.last)).color(pal().muted).size(12.0));
                }
            });
            ui.add_space(10.0);
            ui.separator();
            ui.label(RichText::new("İçe aktar").strong());
            ui.label(
                RichText::new(
                    "Yedekteki sunucular buradakilerle birleştirilir: aynı kullanıcı@adres:port güncellenir, yeniler eklenir, \
                     hiçbir şey silinmez. Önce mevcut data.json'un bir kopyası alınır.",
                )
                .color(pal().muted)
                .size(12.0),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.bk.imp_path).hint_text("yedek dosyası (.thbak)").desired_width(360.0));
                let hint = if self.store.backup.pass_enc.is_empty() { "yedek parolası" } else { "parola (boş: kayıtlı olan)" };
                ui.add(egui::TextEdit::singleline(&mut self.bk.imp_pass).password(true).hint_text(hint).desired_width(170.0));
                let can = !self.bk.imp_path.trim().is_empty() && (!self.bk.imp_pass.is_empty() || !self.store.backup.pass_enc.is_empty());
                if ui.add_enabled(can, egui::Button::new("İçe aktar")).clicked() {
                    self.backup_import(&ctx);
                }
            });
            if let Some((t, err)) = &self.bk.status {
                ui.add_space(6.0);
                ui.label(RichText::new(t.as_str()).color(if *err { pal().danger } else { pal().muted }).size(12.0));
            }
        });
        if changed {
            self.store.save();
        }
    }
}
