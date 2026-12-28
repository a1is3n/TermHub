//! `--screenshot` mode: scripted scenarios for testing, then a PNG of the window.

use super::*;

impl App {
    pub(super) fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        self.frame += 1;
                if self.frame == 2 && std::env::var("TERMHUB_SHOT_SETTINGS").is_ok() {
            self.section = Section::Appearance;
            self.store.settings.scheme = 13; // a different dark scheme (Tokyo Night), to see the preview change
            self.store.settings.font = "Cascadia Mono".into();
        }
        if std::env::var("TERMHUB_SHOT_NOADMIN").is_ok() {
            // Draw as a normal (not administrator) window, to see the "Yönetici" button.
            self.admin = false;
        }
        if self.frame == 2 && std::env::var("TERMHUB_SHOT_RDP").is_ok() {
            // A Remote Desktop host in the list, and its editor open.
            let id = self.store.new_id();
            let h = Host {
                id,
                label: "Muhasebe PC".into(),
                group: "Ev".into(),
                address: "10.0.0.40".into(),
                port: store::RDP_PORT,
                username: "OFIS\\ayse".into(),
                color: 6,
                kind: HostKind::Rdp,
                ..Default::default()
            };
            self.store.hosts.push(h.clone());
            self.host_editor = Some((h, String::new()));
        }
        if self.frame == 2 && std::env::var("TERMHUB_SHOT_BACKUP").is_ok() {
            self.section = Section::Settings;
            self.store.backup.dir = "G:\\Drive'ım\\TermHub".into();
            self.store.backup.pass_enc = "x".into();
            self.store.backup.auto = true;
            self.store.backup.last = "16.12.2026 14:32".into();
        }
        if self.frame == 2 && std::env::var("TERMHUB_SHOT_QUICK").is_ok() {
            self.store.recent = vec!["root@10.0.0.15".into(), "admin@192.168.1.1:2222".into()];
            self.quick = Some(("root@pve2".into(), None));
            if std::env::var("TERMHUB_SHOT_QUICK").is_ok_and(|v| v == "user") {
                // Only an address typed: the box asks for the user name.
                self.quick = Some(("10.43.43.2".into(), None));
                self.quick_user = Some("root".into());
            }
        }
        if self.frame == 2
            && std::env::var("TERMHUB_SHOT_CONFIRM").is_ok()
            && let Some(h) = self.store.hosts.first()
        {
            self.confirm = Some((Confirm::Host(h.id), format!("“{}” sunucusu silinsin mi?", h.title())));
        }
        if self.frame == 2 && std::env::var("TERMHUB_SHOT_PANEL").is_ok() {
            self.show_appearance = true;
        }
        if self.frame == 2 && std::env::var("TERMHUB_SHOT_LOCAL").is_ok() {
            if std::env::var("TERMHUB_SHOT_TWO").is_ok() {
                self.open_local(ctx);
            }
            // TERMHUB_SHOT_LOCAL=cmd.exe (or another shell): that shell instead of the default one.
            match std::env::var("TERMHUB_SHOT_LOCAL").ok().filter(|v| v.ends_with(".exe")) {
                Some(shell) => self.open_shell(ctx, Some(&shell)),
                None => self.open_local(ctx),
            }
            if let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.last()
                && let Some(p) = t.focused() {
                    let cmd: &[u8] = if std::env::var("TERMHUB_SHOT_EXIT").as_deref() == Ok("ctrld") { b"\x04" } else if std::env::var("TERMHUB_SHOT_EXIT").is_ok() { b"exit\r" } else { b"Get-ChildItem | Select-Object -First 8\r" };
                    p.session.send(cmd.to_vec());
                }
            if std::env::var("TERMHUB_SHOT_SPLIT").is_ok() {
                let i = self.tabs.len() - 1;
                self.split_tab(i, false);
                self.split_tab(i, false);
                self.split_tab(i, true);
            }
        }
        // Test: start typing a remembered command and show the faint suggestion.
        if self.frame == 200 && std::env::var("TERMHUB_SHOT_GHOST").is_ok()
            && let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.last_mut() {
                let f = t.focus;
                if let Some(Some(p)) = t.panes.get_mut(f) {
                    let bytes = p.view.test_typed("Get-ChildItem | Select-Object -First 8", "Get-Ch");
                    p.session.send(bytes);
                }
            }
        // Test: print many lines, then look back into the history.
        if std::env::var("TERMHUB_SHOT_SCROLL").is_ok() {
            if let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.last()
                && let Some(p) = t.focused() {
                    if self.frame == 120 {
                        p.session.send(b"1..300\r".to_vec());
                    }
                    if self.frame == 330
                        && let Ok(mut s) = p.session.shared.lock() {
                            s.parser.screen_mut().set_scrollback(100);
                        }
                }
            // Select rows 2..=4 of this view, then scroll 10 more lines back: the highlight
            // must stay on the same numbers (now 10 rows lower).
            if self.frame == 340 && std::env::var("TERMHUB_SHOT_SEL").is_ok()
                && let Some(Tab { kind: TabKind::Term(t), .. }) = self.tabs.last_mut() {
                    let f = t.focus;
                    if let Some(Some(p)) = t.panes.get_mut(f) {
                        p.view.test_select(&p.session, 2, 4);
                        if let Ok(mut s) = p.session.shared.lock() {
                            s.parser.screen_mut().set_scrollback(110);
                        }
                    }
                }
        }
        ctx.request_repaint();
        if self.shot_done.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let shot_frame = if std::env::var("TERMHUB_SHOT_LOCAL").is_ok() { 360 } else { 120 };
        if self.frame >= shot_frame && !self.shot_requested {
            self.shot_requested = true;
            let done = self.shot_done.clone();
            let ctx2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                    eprintln!("screenshot failed: {e}");
                }
                done.store(true, Ordering::Relaxed);
                ctx2.request_repaint();
            });
        }
    }
}
