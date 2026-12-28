//! An SFTP tab: this computer on the left, the server on the right.

use super::*;

pub(super) struct SftpTab {
    pub(super) sftp: Sftp,
    pub(super) local_dir: PathBuf,
    pub(super) local: Vec<Entry>,
    /// Selected file names (not positions: the lists change under them).
    pub(super) sel_local: Option<String>,
    pub(super) sel_remote: Option<String>,
    pub(super) new_dir: String,
    pub(super) path_edit: String,
    /// Remote path and whether it is a folder, waiting for "are you sure?".
    pub(super) confirm_delete: Option<(String, bool)>,
}

impl App {
    pub(super) fn open_sftp(&mut self, ctx: &egui::Context, host: &Host) {
        let target = self.target_for(host);
        let local_dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
        let local = sftp::list_local(&local_dir);
        self.tabs.push(Tab {
            title: format!("SFTP · {}", host.title()),
            color: HOST_COLORS[host.color % HOST_COLORS.len()],
            kind: TabKind::Sftp(Box::new(SftpTab {
                sftp: Sftp::start(target, ctx.clone()),
                path_edit: local_dir.display().to_string(),
                local_dir,
                local,
                sel_local: None,
                sel_remote: None,
                new_dir: String::new(),
                confirm_delete: None,
            })),
        });
        self.active = Some(self.tabs.len() - 1);
    }

    pub(super) fn sftp_tab(&mut self, ui: &mut egui::Ui, i: usize) {
        let ctx = ui.ctx().clone();
        let mut reply = None;
        let pw_input = &mut self.pw_input;
        egui::CentralPanel::default().frame(Frame::new().fill(pal().main).inner_margin(Margin::same(14))).show(ui, |ui| {
            let Some(Tab { kind: TabKind::Sftp(t), .. }) = self.tabs.get_mut(i) else { return };
            let t = &mut **t;
            let (connected, prompt, closed, cwd, entries, busy, msg, refresh) = {
                let Ok(mut s) = t.sftp.shared.lock() else { return };
                let r = std::mem::take(&mut s.refresh_local);
                (s.connected, s.prompt.clone(), s.closed.clone(), s.cwd.clone(), s.entries.clone(), s.busy.clone(), s.message.clone(), r)
            };
            if refresh {
                t.local = sftp::list_local(&t.local_dir);
            }
            if let Some(p) = &prompt {
                reply = prompt_modal(&ctx, p, pw_input);
            }
            ui.horizontal(|ui| {
                if let Some(b) = &busy {
                    ui.spinner();
                    ui.label(b.as_str());
                } else if let Some(c) = &closed {
                    ui.label(RichText::new(format!("⚠ {c}")).color(pal().danger));
                } else {
                    ui.label(RichText::new(msg.as_str()).color(pal().muted));
                }
            });
            ui.add_space(8.0);
            let mut upload = None;
            let mut download = None;
            ui.columns(2, |cols| {
                // Local pane.
                card_frame().show(&mut cols[0], |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("💻 Bu bilgisayar").strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let sel = t.sel_local.as_ref().and_then(|s| t.local.iter().find(|e| &e.name == s)).filter(|e| !e.is_dir);
                            if ui.add_enabled(connected && sel.is_some(), accent_button("Yükle ➡")).clicked()
                                && let Some(e) = sel {
                                    upload = Some((t.local_dir.join(&e.name), sftp::remote_join(&cwd, &e.name)));
                                }
                        });
                    });
                    ui.horizontal(|ui| {
                        if ui.small_button("⬆").on_hover_text("Üst klasör").clicked()
                            && let Some(p) = t.local_dir.parent() {
                                t.local_dir = p.to_path_buf();
                                t.local = sftp::list_local(&t.local_dir);
                                t.path_edit = t.local_dir.display().to_string();
                                t.sel_local = None;
                            }
                        let r = ui.add(egui::TextEdit::singleline(&mut t.path_edit).desired_width(f32::INFINITY));
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let p = PathBuf::from(&t.path_edit);
                            if p.is_dir() {
                                t.local_dir = p;
                                t.local = sftp::list_local(&t.local_dir);
                                t.sel_local = None;
                            }
                        }
                    });
                    ui.separator();
                    let mut open = None;
                    file_list(ui, "local", &t.local, &mut t.sel_local, |e| open = Some(e.name.clone()));
                    if let Some(n) = open {
                        t.local_dir = t.local_dir.join(n);
                        t.local = sftp::list_local(&t.local_dir);
                        t.path_edit = t.local_dir.display().to_string();
                        t.sel_local = None;
                    }
                });
                // Remote pane.
                card_frame().show(&mut cols[1], |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("🖥 Sunucu").strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let sel = t.sel_remote.as_ref().and_then(|s| entries.iter().find(|e| &e.name == s));
                            let file = sel.filter(|e| !e.is_dir);
                            let can = file.is_some_and(|e| sftp::safe_local_name(&e.name));
                            let r = ui.add_enabled(connected && busy.is_none() && can, accent_button("⬅ İndir"));
                            let r = if file.is_some() && !can { r.on_disabled_hover_text("Bu ad Windows'ta dosya adı olamaz") } else { r };
                            if r.clicked()
                                && let Some(e) = file {
                                    download = Some((sftp::remote_join(&cwd, &e.name), e.name.clone()));
                                }
                            if ui.add_enabled(connected && busy.is_none() && sel.is_some(), egui::Button::new("🗑")).on_hover_text("Seçileni sil").clicked()
                                && let Some(e) = sel {
                                    t.confirm_delete = Some((sftp::remote_join(&cwd, &e.name), e.is_dir));
                                }
                        });
                    });
                    ui.horizontal(|ui| {
                        if ui.add_enabled(connected, egui::Button::new("⬆").small()).on_hover_text("Üst klasör").clicked() {
                            t.sftp.job(Job::List(sftp::parent(&cwd)));
                            t.sel_remote = None;
                        }
                        ui.label(RichText::new(cwd.as_str()).monospace());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(connected && !t.new_dir.trim().is_empty(), egui::Button::new("📁+").small())
                                .on_hover_text("Klasör oluştur")
                                .clicked()
                            {
                                t.sftp.job(Job::Mkdir(t.new_dir.trim().to_string()));
                                t.new_dir.clear();
                            }
                            ui.add(egui::TextEdit::singleline(&mut t.new_dir).hint_text("yeni klasör").desired_width(110.0));
                        });
                    });
                    ui.separator();
                    let mut open = None;
                    file_list(ui, "remote", &entries, &mut t.sel_remote, |e| open = Some(e.name.clone()));
                    if let Some(n) = open {
                        t.sftp.job(Job::List(sftp::remote_join(&cwd, &n)));
                        t.sel_remote = None;
                    }
                });
            });
            if let Some((path, is_dir)) = t.confirm_delete.clone() {
                let q = if is_dir {
                    format!("Sunucudaki “{path}” klasörü ve içindeki her şey silinsin mi? Bu geri alınamaz.")
                } else {
                    format!("Sunucudaki “{path}” dosyası silinsin mi? Bu geri alınamaz.")
                };
                match confirm_modal(&ctx, "sftp-delete", "Sunucudan silinsin mi?", &q) {
                    Some(true) => {
                        t.sftp.job(Job::Delete { path, is_dir });
                        t.sel_remote = None;
                        t.confirm_delete = None;
                    }
                    Some(false) => t.confirm_delete = None,
                    None => {}
                }
            }
            if let Some((local, remote)) = upload {
                t.sftp.job(Job::Upload { local, remote });
            }
            if let Some((remote, name)) = download {
                t.sftp.job(Job::Download { remote, local_dir: t.local_dir.clone(), name });
            }
        });
        if let Some(r) = reply
            && let Some(Tab { kind: TabKind::Sftp(t), .. }) = self.tabs.get(i) {
                t.sftp.reply(r);
            }
    }
}
