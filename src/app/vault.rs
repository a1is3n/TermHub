//! The vault screens: hosts, keys, port forwarding, snippets, known hosts, logs.

use super::*;

impl App {
    // ---------- hosts ----------

    pub(super) fn hosts_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 330.0).max(200.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Sunucu ara ya da kullanıcı@adres yazıp Enter'a bas")
                    .desired_width(w)
                    .margin(Margin::symmetric(10, 7)),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add(accent_button("BAĞLAN")).clicked() || enter) && !self.search.trim().is_empty() {
                let s = self.search.clone();
                if self.quick_connect(&ctx, &s) {
                    self.search.clear();
                } else if !s.contains('@') {
                    let found = self.filtered_hosts(&s).first().cloned();
                    match found {
                        Some(h) => self.open_host(&ctx, &h),
                        None => {
                            // Not in the list: open the new host form with the typed address filled in.
                            let typed = s.trim();
                            let (address, port) = match typed.rsplit_once(':') {
                                Some((a, p)) if p.parse::<u16>().is_ok() && !a.is_empty() => {
                                    (a.to_string(), p.parse().unwrap_or(store::DEFAULT_PORT))
                                }
                                _ => (typed.to_string(), store::DEFAULT_PORT),
                            };
                            self.drop_new_logo();
                            self.host_editor = Some((
                                Host {
                                    address,
                                    port,
                                    color: self.store.hosts.len() % HOST_COLORS.len(),
                                    ..Default::default()
                                },
                                String::new(),
                            ));
                            self.search.clear();
                        }
                    }
                }
            }
            if ui.button("➕ Yeni sunucu").clicked() {
                self.drop_new_logo();
                self.host_editor = Some((
                    Host { port: store::DEFAULT_PORT, color: self.store.hosts.len() % HOST_COLORS.len(), ..Default::default() },
                    String::new(),
                ));
            }
            if ui.button("🖥 Terminal").on_hover_text("Bu bilgisayarda kabuk aç").clicked() {
                self.open_local(&ctx);
            }
        });
        ui.add_space(18.0);

        let hosts = self.filtered_hosts(&self.search.clone());
        if self.store.hosts.is_empty() {
            empty_state(ui, "🖥", "Henüz sunucu yok", "“Yeni sunucu” ile ekleyin ya da yukarıya kullanıcı@adres yazın.");
            return;
        }
        let mut action: Option<(u8, Host)> = None;
        let mut logo: Option<(String, bool)> = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Remote Desktop on top, SSH below; inside each, the groups.
            for (kind, key, name) in [(HostKind::Rdp, "rdp", "Uzak Masaüstü (RDP)"), (HostKind::Ssh, "ssh", "SSH")] {
                let of_kind: Vec<&Host> = hosts.iter().filter(|h| h.kind == kind).collect();
                if of_kind.is_empty() {
                    continue;
                }
                self.heading(ui, key, name, of_kind.len(), true, &mut logo);
                let mut groups: Vec<&str> = of_kind.iter().map(|h| h.group.trim()).collect();
                // Hosts without a group come first, right under the heading.
                groups.sort_by_key(|g| (!g.is_empty(), g.to_lowercase(), g.to_string()));
                groups.dedup();
                for g in groups {
                    let group_hosts: Vec<&Host> = of_kind.iter().filter(|h| h.group.trim() == g).copied().collect();
                    if !g.is_empty() {
                        self.heading(ui, &format!("{key}/{g}"), g, group_hosts.len(), false, &mut logo);
                    }
                    let avail = ui.available_width();
                    let per_row = ((avail + 12.0) / 272.0).floor().max(1.0) as usize;
                    let card_w = (avail - 12.0 * (per_row as f32 - 1.0)) / per_row as f32;
                    for row in group_hosts.chunks(per_row) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            for h in row {
                                let sel = self.selected_host == Some(h.id);
                                let logo = self.host_logo(&ctx, h.id);
                                if let Some(a) = host_card(ui, h, logo.as_ref(), card_w, sel) {
                                    action = Some((a, (*h).clone()));
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }
                    ui.add_space(8.0);
                }
                ui.add_space(18.0);
            }
        });
        match logo {
            Some((key, true)) => self.pick_logo(&ctx, key),
            Some((key, false)) => self.remove_logo(&key),
            None => {}
        }
        if let Some((a, h)) = action {
            match a {
                0 => self.selected_host = Some(h.id),
                1 => self.open_host(&ctx, &h),
                2 => self.host_editor = Some((h, String::new())),
                3 => self.open_sftp(&ctx, &h),
                4 => {
                    let mut c = h.clone();
                    c.id = self.store.new_id();
                    c.label = format!("{} (kopya)", h.title());
                    let id = c.id;
                    self.store.hosts.push(c);
                    self.store.save();
                    self.copy_host_logo(h.id, id);
                }
                5 => self.ask_delete(Confirm::Host(h.id), format!("“{}” sunucusu silinsin mi?", h.title())),
                _ => {}
            }
        }
    }

    pub(super) fn filtered_hosts(&self, q: &str) -> Vec<Host> {
        let q = q.trim().to_lowercase();
        let mut v: Vec<Host> = self
            .store
            .hosts
            .iter()
            .filter(|h| {
                q.is_empty()
                    || h.label.to_lowercase().contains(&q)
                    || h.address.to_lowercase().contains(&q)
                    || h.username.to_lowercase().contains(&q)
                    || h.group.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        v.sort_by_key(|h| h.title().to_lowercase());
        v
    }

    pub(super) fn host_editor_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some((mut h, mut pw)) = self.host_editor.take() else { return };
        let mut keep = true;
        let mut connect = false;
        let mut delete = false;
        let mut save = false;
        let keys = self.store.keys.clone();
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(if h.id == 0 { "Yeni sunucu" } else { "Sunucuyu düzenle" }).size(17.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("✖").clicked() {
                    keep = false;
                }
            });
        });
        ui.add_space(10.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(RichText::new("Bağlantı türü").color(pal().muted).size(12.0));
            ui.horizontal(|ui| {
                let before = h.kind;
                ui.selectable_value(&mut h.kind, HostKind::Ssh, "SSH");
                ui.selectable_value(&mut h.kind, HostKind::Rdp, "Uzak Masaüstü (RDP)");
                // Move the port along with the type, unless it was changed by hand.
                if h.kind != before {
                    match h.kind {
                        HostKind::Rdp if h.port == store::DEFAULT_PORT => h.port = store::RDP_PORT,
                        HostKind::Ssh if h.port == store::RDP_PORT => h.port = store::DEFAULT_PORT,
                        _ => {}
                    }
                }
            });
            ui.add_space(6.0);
            field(ui, "Adres", &mut h.address, "192.168.1.10 ya da sunucu.com");
            field(ui, "Etiket", &mut h.label, "Web sunucusu");
            field(ui, "Grup", &mut h.group, "Üretim");
            ui.label(RichText::new("Port").color(pal().muted).size(12.0));
            ui.add(egui::DragValue::new(&mut h.port).range(1..=65535));
            ui.add_space(6.0);
            if h.is_rdp() {
                field(ui, "Kullanıcı adı", &mut h.username, "ALAN\\kullanıcı ya da kullanıcı");
            } else {
                field(ui, "Kullanıcı adı", &mut h.username, "root");
            }
            ui.label(RichText::new("Parola").color(pal().muted).size(12.0));
            let hint = if h.password_enc.is_empty() { "Boş bırakılırsa bağlanırken sorulur" } else { "Kayıtlı (değiştirmek için yazın)" };
            ui.add(egui::TextEdit::singleline(&mut pw).password(true).hint_text(hint).desired_width(f32::INFINITY));
            if !h.password_enc.is_empty() && ui.small_button("Kayıtlı parolayı sil").clicked() {
                h.password_enc.clear();
            }
            if h.is_rdp() {
                ui.label(
                    RichText::new("Bir sekmede açılır. Parola kayıtlıysa yeniden sorulmaz.")
                        .color(pal().muted)
                        .size(12.0),
                );
            } else {
                ui.add_space(6.0);
                ui.label(RichText::new("Anahtar").color(pal().muted).size(12.0));
                let current = h.key_id.and_then(|id| keys.iter().find(|k| k.id == id)).map(|k| k.label.clone()).unwrap_or("Yok".into());
                egui::ComboBox::from_id_salt("hostkey").selected_text(current).width(ui.available_width()).show_ui(ui, |ui| {
                    ui.selectable_value(&mut h.key_id, None, "Yok");
                    for k in &keys {
                        ui.selectable_value(&mut h.key_id, Some(k.id), k.label.as_str());
                    }
                });
            }
            ui.add_space(6.0);
            self.host_logo_field(ui, &h);
            ui.add_space(6.0);
            ui.label(RichText::new("Renk").color(pal().muted).size(12.0));
            ui.horizontal(|ui| {
                for (i, c) in HOST_COLORS.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    ui.painter().rect_filled(r, 6.0, *c);
                    if h.color == i {
                        ui.painter().rect_stroke(r.expand(2.0), 7.0, Stroke::new(2.0, pal().text), egui::StrokeKind::Outside);
                    }
                    if resp.clicked() {
                        h.color = i;
                    }
                }
            });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.add(accent_button("Kaydet")).clicked() {
                    save = true;
                }
                if ui.button("Kaydet ve bağlan").clicked() {
                    save = true;
                    connect = true;
                }
            });
            if h.id != 0 {
                ui.add_space(8.0);
                if ui.add(egui::Button::new(RichText::new("🗑 Sil").color(pal().danger))).clicked() {
                    delete = true;
                }
            }
        });
        if save {
            if h.address.trim().is_empty() {
                self.notify(&ctx, "Adres gerekli");
                self.host_editor = Some((h, pw));
                return;
            }
            if !pw.is_empty() {
                h.password_enc = store::protect(&pw);
            }
            if h.is_rdp() {
                h.key_id = None;
            }
            if h.id == 0 {
                h.id = self.store.new_id();
                self.store.hosts.push(h.clone());
                self.adopt_new_logo(h.id);
            } else if let Some(x) = self.store.hosts.iter_mut().find(|x| x.id == h.id) {
                *x = h.clone();
            }
            self.store.save();
            keep = false;
            if connect {
                self.open_host(&ctx, &h);
            }
        }
        if delete {
            self.ask_delete(Confirm::Host(h.id), format!("“{}” sunucusu silinsin mi?", h.title()));
        }
        if keep {
            self.host_editor = Some((h, pw));
        }
    }

    // ---------- keychain ----------

    pub(super) fn keychain_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        header(ui, "Anahtarlar", "SSH özel anahtarları. Sunucu düzenlerken seçilebilir.");
        ui.horizontal(|ui| {
            if ui.button("➕ Anahtar ekle").clicked() {
                self.key_editor = Some((SshKey::default(), String::new()));
            }
            if ui.button("📥 ~/.ssh klasöründen içe aktar").clicked() {
                let n = self.import_ssh_keys();
                self.notify(&ctx, format!("{n} anahtar eklendi"));
            }
        });
        ui.add_space(12.0);
        if let Some((mut k, mut pass)) = self.key_editor.take() {
            let mut keep = true;
            card_frame().show(ui, |ui| {
                field(ui, "Etiket", &mut k.label, "Kişisel anahtar");
                field(ui, "Dosya yolu", &mut k.path, "C:\\Users\\ben\\.ssh\\id_ed25519");
                ui.label(RichText::new("Parola (varsa)").color(pal().muted).size(12.0));
                ui.add(egui::TextEdit::singleline(&mut pass).password(true).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    if ui.add(accent_button("Kaydet")).clicked() && !k.path.trim().is_empty() {
                        if !pass.is_empty() {
                            k.passphrase_enc = store::protect(&pass);
                        }
                        if k.label.trim().is_empty() {
                            k.label = std::path::Path::new(&k.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                        }
                        if k.id == 0 {
                            k.id = self.store.new_id();
                            self.store.keys.push(k.clone());
                        } else if let Some(x) = self.store.keys.iter_mut().find(|x| x.id == k.id) {
                            *x = k.clone();
                        }
                        self.store.save();
                        keep = false;
                    }
                    if ui.button("Vazgeç").clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.key_editor = Some((k, pass));
            }
            ui.add_space(10.0);
        }
        if self.store.keys.is_empty() {
            empty_state(ui, "🔑", "Anahtar yok", "Parolasız giriş için bir özel anahtar ekleyin.");
            return;
        }
        let mut remove = None;
        let mut edit = None;
        for k in &self.store.keys {
            list_row(ui, "🔑", &k.label, &k.path, |ui| {
                if ui.small_button("🗑").clicked() {
                    remove = Some(k.id);
                }
                if ui.small_button("✏").clicked() {
                    edit = Some(k.clone());
                }
            });
        }
        if let Some(id) = remove {
            let label = self.store.key(id).map(|k| k.label.clone()).unwrap_or_default();
            self.ask_delete(Confirm::Key(id), format!("“{label}” anahtarı listeden kaldırılsın mı? (Dosyanın kendisi silinmez.)"));
        }
        if let Some(k) = edit {
            self.key_editor = Some((k, String::new()));
        }
    }

    pub(super) fn import_ssh_keys(&mut self) -> usize {
        let Some(dir) = dirs::home_dir().map(|h| h.join(".ssh")) else { return 0 };
        let mut n = 0;
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                if !name.starts_with("id_") || name.ends_with(".pub") {
                    continue;
                }
                let path = p.display().to_string();
                if self.store.keys.iter().any(|k| k.path == path) {
                    continue;
                }
                let id = self.store.new_id();
                self.store.keys.push(SshKey { id, label: name, path, passphrase_enc: String::new() });
                n += 1;
            }
        }
        self.store.save();
        n
    }

    // ---------- forwarding ----------

    pub(super) fn forwarding_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        header(ui, "Port Yönlendirme", "Bu bilgisayardaki bir portu sunucu üzerinden başka bir adrese tüneller.");
        if ui.button("➕ Kural ekle").clicked() {
            self.fwd_editor = Some(Forward { bind_port: 8080, dest_host: "127.0.0.1".into(), dest_port: 80, ..Default::default() });
        }
        ui.add_space(12.0);
        // Tunnels go through SSH: Remote Desktop hosts cannot carry one.
        let hosts: Vec<Host> = self.store.hosts.iter().filter(|h| !h.is_rdp()).cloned().collect();
        if let Some(mut f) = self.fwd_editor.take() {
            let mut keep = true;
            card_frame().show(ui, |ui| {
                field(ui, "Etiket", &mut f.label, "Veritabanı tüneli");
                ui.label(RichText::new("Sunucu").color(pal().muted).size(12.0));
                let cur = f.host_id.and_then(|id| hosts.iter().find(|h| h.id == id)).map(|h| h.title()).unwrap_or("Seçin".into());
                egui::ComboBox::from_id_salt("fwdhost").selected_text(cur).show_ui(ui, |ui| {
                    for h in &hosts {
                        ui.selectable_value(&mut f.host_id, Some(h.id), h.title());
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Yerel port");
                    ui.add(egui::DragValue::new(&mut f.bind_port).range(1..=65535));
                    ui.label("→ Hedef");
                    ui.add(egui::TextEdit::singleline(&mut f.dest_host).desired_width(140.0));
                    ui.label(":");
                    ui.add(egui::DragValue::new(&mut f.dest_port).range(1..=65535));
                });
                ui.horizontal(|ui| {
                    if ui.add(accent_button("Kaydet")).clicked() && f.host_id.is_some() {
                        if f.id == 0 {
                            f.id = self.store.new_id();
                            self.store.forwards.push(f.clone());
                        } else if let Some(x) = self.store.forwards.iter_mut().find(|x| x.id == f.id) {
                            *x = f.clone();
                        }
                        self.store.save();
                        keep = false;
                    }
                    if ui.button("Vazgeç").clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.fwd_editor = Some(f);
            }
            ui.add_space(10.0);
        }
        if self.store.forwards.is_empty() {
            empty_state(ui, "⇄", "Kural yok", "Örneğin yerel 5432 portunu sunucudaki veritabanına yönlendirin.");
            return;
        }
        let mut start = None;
        let mut stop = None;
        let mut remove = None;
        let mut edit = None;
        for f in &self.store.forwards {
            let host = f.host_id.and_then(|id| hosts.iter().find(|h| h.id == id)).map(|h| h.title()).unwrap_or("?".into());
            let running = self
                .tunnels
                .get(&f.id)
                .map(|t| t.shared.lock().map(|s| (s.running, s.state.clone(), s.connections)).unwrap_or((false, String::new(), 0)));
            let sub = match &running {
                Some((true, st, n)) => format!("{st}  ·  {n} bağlantı"),
                Some((false, st, _)) => st.clone(),
                None => format!("127.0.0.1:{} → {}:{} (sunucu: {host})", f.bind_port, f.dest_host, f.dest_port),
            };
            let title = if f.label.is_empty() { format!("Port {}", f.bind_port) } else { f.label.clone() };
            list_row(ui, "⇄", &title, &sub, |ui| {
                if ui.small_button("🗑").clicked() {
                    remove = Some(f.id);
                }
                if ui.small_button("✏").clicked() {
                    edit = Some(f.clone());
                }
                if matches!(running, Some((true, _, _))) {
                    if ui.button("■ Durdur").clicked() {
                        stop = Some(f.id);
                    }
                } else if ui.add(accent_button("▶ Başlat")).clicked() {
                    start = Some(f.clone());
                }
            });
        }
        if let Some(f) = start
            && let Some(h) = f.host_id.and_then(|id| self.store.host(id)).cloned() {
                let t = Tunnel::start(self.target_for(&h), f.bind_port, f.dest_host.clone(), f.dest_port, ctx.clone());
                self.tunnels.insert(f.id, t);
                self.store.log(&h.title(), format!("Port yönlendirme başlatıldı: {}", f.bind_port));
                self.store.save();
            }
        if let Some(id) = stop {
            self.tunnels.remove(&id);
        }
        if let Some(id) = remove {
            let name = self.store.forwards.iter().find(|f| f.id == id).map(|f| if f.label.is_empty() { format!("Port {}", f.bind_port) } else { f.label.clone() }).unwrap_or_default();
            self.ask_delete(Confirm::Forward(id), format!("“{name}” yönlendirme kuralı silinsin mi?"));
        }
        if let Some(f) = edit {
            self.fwd_editor = Some(f);
        }
    }

    // ---------- snippets ----------

    pub(super) fn snippets_view(&mut self, ui: &mut egui::Ui) {
        header(ui, "Komut Parçaları", "Sık kullandığınız komutları kaydedin, açık terminale tek tıkla gönderin.");
        if ui.button("➕ Parça ekle").clicked() {
            self.snippet_editor = Some(Snippet::default());
        }
        ui.add_space(12.0);
        if let Some(mut s) = self.snippet_editor.take() {
            let mut keep = true;
            card_frame().show(ui, |ui| {
                field(ui, "Ad", &mut s.name, "Disk durumu");
                ui.label(RichText::new("Komut").color(pal().muted).size(12.0));
                ui.add(egui::TextEdit::multiline(&mut s.script).code_editor().desired_rows(4).desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    if ui.add(accent_button("Kaydet")).clicked() && !s.script.trim().is_empty() {
                        if s.name.trim().is_empty() {
                            s.name = s.script.lines().next().unwrap_or("").chars().take(30).collect();
                        }
                        if s.id == 0 {
                            s.id = self.store.new_id();
                            self.store.snippets.push(s.clone());
                        } else if let Some(x) = self.store.snippets.iter_mut().find(|x| x.id == s.id) {
                            *x = s.clone();
                        }
                        self.store.save();
                        keep = false;
                    }
                    if ui.button("Vazgeç").clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.snippet_editor = Some(s);
            }
            ui.add_space(10.0);
        }
        if self.store.snippets.is_empty() {
            empty_state(ui, "📋", "Parça yok", "Örneğin: df -h");
            return;
        }
        let mut remove = None;
        let mut edit = None;
        let mut run = None;
        let has_term = self.last_term().is_some();
        for s in &self.store.snippets {
            list_row(ui, "📋", &s.name, s.script.lines().next().unwrap_or(""), |ui| {
                if ui.small_button("🗑").clicked() {
                    remove = Some(s.id);
                }
                if ui.small_button("✏").clicked() {
                    edit = Some(s.clone());
                }
                if ui
                    .add_enabled(has_term, egui::Button::new("▶ Çalıştır"))
                    .on_disabled_hover_text("Önce bir terminal açın")
                    .clicked()
                {
                    run = Some(s.script.clone());
                }
            });
        }
        if let Some(id) = remove {
            let name = self.store.snippets.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
            self.ask_delete(Confirm::Snippet(id), format!("“{name}” komut parçası silinsin mi?"));
        }
        if let Some(s) = edit {
            self.snippet_editor = Some(s);
        }
        if let Some(script) = run
            && let Some(i) = self.last_term() {
                self.run_snippet(i, &script);
                self.active = Some(i);
            }
    }

    pub(super) fn last_term(&self) -> Option<usize> {
        self.tabs.iter().rposition(|t| matches!(t.kind, TabKind::Term(_)))
    }

    pub(super) fn run_snippet(&self, tab: usize, script: &str) {
        if let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.get(tab) {
            let mut text = script.replace("\r\n", "\r").replace('\n', "\r");
            if !text.ends_with('\r') {
                text.push('\r');
            }
            if let Some(p) = t.focused() {
                p.session.send(text.into_bytes());
            }
        }
    }

    // ---------- known hosts / logs / settings ----------

    pub(super) fn known_view(&mut self, ui: &mut egui::Ui) {
        header(ui, "Bilinen Sunucular", "İlk bağlantıda onaylanan sunucu anahtarları. Anahtar değişirse uyarılırsınız.");
        if self.store.known_hosts.is_empty() {
            empty_state(ui, "🛡", "Kayıt yok", "Bir sunucuya bağlandığınızda burada görünür.");
            return;
        }
        let mut remove = None;
        for (i, k) in self.store.known_hosts.iter().enumerate() {
            list_row(ui, "🛡", &k.host, &format!("{}  {}", k.key_type, k.fingerprint), |ui| {
                if ui.small_button("🗑").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove
            && let Some(k) = self.store.known_hosts.get(i) {
                let host = k.host.clone();
                self.ask_delete(Confirm::Known(host.clone()), format!("“{host}” için kayıtlı sunucu anahtarı silinsin mi? Sonraki bağlantıda yeniden sorulur."));
            }
    }

    pub(super) fn logs_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Kayıtlar").size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Temizle").clicked() {
                    self.store.logs.clear();
                    self.store.save();
                }
            });
        });
        ui.add_space(10.0);
        if self.store.logs.is_empty() {
            empty_state(ui, "📜", "Kayıt yok", "Bağlantılar ve olaylar burada listelenir.");
            return;
        }
        let logs = &self.store.logs;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 24.0, logs.len(), |ui, range| {
            for i in range {
                let l = &logs[logs.len() - 1 - i];
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&l.time).color(pal().muted).monospace());
                    ui.label(RichText::new(&l.host).strong());
                    ui.label(&l.message);
                });
            }
        });
    }

    fn ask_delete(&mut self, what: Confirm, question: String) {
        self.confirm = Some((what, question));
    }

    /// The "are you sure?" box for deletes in the vault; the delete happens only after "Sil".
    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((what, question)) = self.confirm.take() else { return };
        match confirm_modal(ctx, "confirm-delete", "Silinsin mi?", &question) {
            None => self.confirm = Some((what, question)),
            Some(false) => {}
            Some(true) => {
                match what {
                    Confirm::Host(id) => {
                        self.store.hosts.retain(|x| x.id != id);
                        self.forget_host_shortcut(id);
                        self.remove_host_logo(id);
                        if self.host_editor.as_ref().is_some_and(|(h, _)| h.id == id) {
                            self.host_editor = None;
                        }
                        if self.selected_host == Some(id) {
                            self.selected_host = None;
                        }
                    }
                    Confirm::Key(id) => {
                        self.store.keys.retain(|k| k.id != id);
                        for h in &mut self.store.hosts {
                            if h.key_id == Some(id) {
                                h.key_id = None;
                            }
                        }
                    }
                    Confirm::Forward(id) => {
                        self.tunnels.remove(&id);
                        self.store.forwards.retain(|f| f.id != id);
                    }
                    Confirm::Snippet(id) => self.store.snippets.retain(|s| s.id != id),
                    Confirm::Known(host) => self.store.known_hosts.retain(|k| k.host != host),
                }
                self.store.save();
            }
        }
    }
}
