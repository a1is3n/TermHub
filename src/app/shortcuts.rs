//! Keyboard shortcuts: what they can start, the page where they are set, and catching them.

use super::*;
use egui::{Event, Key, Modifiers};

/// What a shortcut can start: its name in the saved file, on the page, and the keys it has at first.
struct Action {
    id: &'static str,
    name: &'static str,
    default: &'static str,
}

const fn action(id: &'static str, name: &'static str, default: &'static str) -> Action {
    Action { id, name, default }
}

const GROUPS: [(&str, &[Action]); 3] = [
    (
        "Terminal",
        &[
            action("terminal", "Yerel terminal (Ayarlar'daki kabuk)", "Ctrl+Shift+T"),
            action("cmd", "cmd", ""),
            action("cmd-admin", "cmd yönetici", ""),
            action("powershell", "PowerShell", ""),
            action("powershell-admin", "PowerShell yönetici", ""),
        ],
    ),
    ("Hızlı bağlantı", &[action("ssh", "SSH", "Ctrl+Shift+S"), action("rdp", "RDP (Uzak Masaüstü)", "Ctrl+Shift+R")]),
    (
        "Sekmeler",
        &[
            action("split-right", "Sağa böl", "Ctrl+Shift+D"),
            action("split-down", "Aşağı böl", "Ctrl+Shift+E"),
            action("close-tab", "Sekmeyi kapat", "Ctrl+Shift+W"),
        ],
    ),
];

/// A saved server, among shortcuts and logos.
pub(super) fn host_action(id: u64) -> String {
    format!("host/{id}")
}

/// Keys pressed together, as text ("Ctrl+Shift+T").
fn combo(key: Key, physical: Option<Key>, m: Modifiers) -> String {
    // With Shift the digit row types signs, different on each keyboard: name the digit itself.
    let key = physical.filter(|p| is_digit(*p)).unwrap_or(key);
    let mut s = String::new();
    for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
        if on {
            s.push_str(name);
        }
    }
    s + key.name()
}

fn is_digit(k: Key) -> bool {
    (Key::Num0..=Key::Num9).contains(&k)
}

/// Whether these keys can be a shortcut without taking something needed for typing: AltGr
/// arrives as Alt here, and Ctrl+letter belongs to the shell.
fn allowed(key: Key, physical: Option<Key>, m: Modifiers) -> bool {
    let name = key.name();
    let digit = is_digit(key) || physical.is_some_and(is_digit);
    let letter = name.len() == 1 && name.as_bytes()[0].is_ascii_alphabetic();
    if (Key::F1..=Key::F12).contains(&key) {
        // Alt+F4 closes the window.
        return m.any() && !(m.alt && key == Key::F4);
    }
    // Ctrl+Shift+C, V and X copy, paste and cut.
    (m.ctrl && !m.alt && digit) || (m.ctrl && m.shift && !m.alt && letter && !matches!(key, Key::C | Key::V | Key::X))
}

impl App {
    /// The keys set for an action; empty when it has none.
    pub(super) fn keys_for(&self, id: &str) -> String {
        if let Some(k) = self.store.shortcuts.get(id) {
            return k.clone();
        }
        GROUPS.iter().flat_map(|(_, a)| a.iter()).find(|a| a.id == id).map(|a| a.default.to_string()).unwrap_or_default()
    }

    /// Every action there is now, with its name.
    fn actions(&self) -> Vec<(String, String)> {
        let fixed = GROUPS.iter().flat_map(|(_, a)| a.iter()).map(|a| (a.id.to_string(), a.name.to_string()));
        fixed.chain(self.store.hosts.iter().map(|h| (host_action(h.id), h.title()))).collect()
    }

    /// Start of each frame: takes a new shortcut being set, or starts what the pressed one is for.
    /// The keys used are removed, so the terminal does not get them too.
    pub(super) fn shortcut_keys(&mut self, ctx: &egui::Context) {
        if self.recording.is_some() && (self.active.is_some() || self.section != Section::Shortcuts) {
            self.recording = None;
        }
        if let Some(id) = self.recording.clone() {
            let pressed = ctx.input_mut(|i| {
                let mut found = None;
                i.events.retain(|e| match e {
                    Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                        found = Some((*key, *physical_key, *modifiers));
                        false
                    }
                    Event::Text(_) => false,
                    _ => true,
                });
                found
            });
            match pressed {
                Some((Key::Escape, ..)) => self.recording = None,
                Some((k, p, m)) if allowed(k, p, m) => {
                    self.recording = None;
                    self.set_shortcut(ctx, &id, combo(k, p, m));
                }
                Some(_) => self.notify(ctx, "Bu tuşlar olmaz. Ctrl+Shift+harf, Ctrl+rakam ya da Ctrl/Shift/Alt ile F1–F12 kullanın."),
                None => {}
            }
            return;
        }
        // Nothing is looked up on frames without a key press.
        if !ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, repeat: false, .. }))) {
            return;
        }
        let set: Vec<(String, String)> =
            self.actions().into_iter().map(|(id, _)| (self.keys_for(&id), id)).filter(|(k, _)| !k.is_empty()).collect();
        let mut run = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let Event::Key { key, physical_key, pressed: true, repeat, modifiers } = e else { return true };
                let c = combo(*key, *physical_key, *modifiers);
                let Some((_, id)) = set.iter().find(|(k, _)| *k == c) else { return true };
                if !repeat {
                    run.push(id.clone());
                }
                false
            });
        });
        for id in run {
            self.run_action(ctx, &id);
        }
    }

    fn run_action(&mut self, ctx: &egui::Context, id: &str) {
        if let Some(shell) = winsys::LOCAL_SHELLS.iter().find(|s| s.id == id) {
            return self.open_menu_shell(ctx, shell);
        }
        match id {
            "terminal" => self.open_local(ctx),
            "ssh" => self.quick = Some((String::new(), None)),
            "rdp" => self.quick_rdp = Some((String::new(), false)),
            "split-right" | "split-down" => {
                if let Some(i) = self.active
                    && matches!(self.tabs.get(i).map(|t| &t.kind), Some(TabKind::Term(_)))
                {
                    self.split_tab(i, id == "split-down");
                }
            }
            "close-tab" => {
                if let Some(i) = self.active {
                    self.close_tab(i);
                }
            }
            _ => {
                let host = id.strip_prefix("host/").and_then(|h| h.parse().ok()).and_then(|h| self.store.host(h)).cloned();
                if let Some(h) = host {
                    self.open_host(ctx, &h);
                }
            }
        }
    }

    fn set_shortcut(&mut self, ctx: &egui::Context, id: &str, keys: String) {
        // One set of keys starts one thing: it leaves whatever had it before.
        for (other, name) in self.actions() {
            if other != id && !keys.is_empty() && self.keys_for(&other) == keys {
                self.store.shortcuts.insert(other, String::new());
                self.notify(ctx, format!("{keys} artık “{name}” için kullanılmıyor"));
            }
        }
        self.store.shortcuts.insert(id.to_string(), keys);
        self.store.save();
    }

    pub(super) fn forget_host_shortcut(&mut self, id: u64) {
        self.store.shortcuts.remove(&host_action(id));
    }

    pub(super) fn shortcuts_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        header(ui, "Kısayollar", "Bir satırda “Ata”ya basıp tuşlara basın. Ctrl+Shift+harf, Ctrl+rakam ya da Ctrl/Shift/Alt ile F1–F12 olur.");
        if ui.button("↺ Varsayılana dön").on_hover_text("Bütün kısayolları ilk haline getirir").clicked() {
            self.recording = None;
            self.store.shortcuts.clear();
            self.store.save();
        }
        ui.add_space(10.0);
        let mut groups: Vec<(&str, Vec<(String, String)>)> =
            GROUPS.iter().map(|(g, a)| (*g, a.iter().map(|a| (a.id.to_string(), a.name.to_string())).collect())).collect();
        let mut hosts = self.filtered_hosts("");
        hosts.sort_by_key(|h| !h.is_rdp());
        groups.push(("Sunucular", hosts.iter().map(|h| (host_action(h.id), format!("{}  ·  {}", h.title(), if h.is_rdp() { "RDP" } else { "SSH" }))).collect()));
        let mut clear = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (group, rows) in &groups {
                if rows.is_empty() {
                    continue;
                }
                ui.label(RichText::new(*group).size(15.0).strong());
                ui.add_space(4.0);
                card_frame().inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for (id, name) in rows {
                        let keys = self.keys_for(id);
                        let waiting = self.recording.as_ref() == Some(id);
                        ui.horizontal(|ui| {
                            ui.label(name);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if waiting {
                                    if ui.button("Vazgeç").clicked() {
                                        self.recording = None;
                                    }
                                    ui.label(RichText::new("Tuşlara basın…").color(pal().accent).strong());
                                    return;
                                }
                                if ui.button(if keys.is_empty() { "Ata" } else { "Değiştir" }).clicked() {
                                    self.recording = Some(id.clone());
                                }
                                if !keys.is_empty() {
                                    if ui.button("Kaldır").clicked() {
                                        clear = Some(id.clone());
                                    }
                                    ui.label(RichText::new(keys).monospace().strong());
                                }
                            });
                        });
                    }
                });
                ui.add_space(14.0);
            }
            ui.label(RichText::new("Bir RDP oturumunun içindeyken tuşlar uzak bilgisayara gider; kısayollar için önce üst çubuğa tıklayın.").color(pal().muted).size(12.0));
        });
        if let Some(id) = clear {
            self.set_shortcut(&ctx, &id, String::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
    const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..CTRL };

    #[test]
    fn names_and_rules() {
        assert_eq!(combo(Key::T, Some(Key::T), CTRL_SHIFT), "Ctrl+Shift+T");
        // Shift+1 types "!" but is still the 1 key.
        assert_eq!(combo(Key::Exclamationmark, Some(Key::Num1), CTRL_SHIFT), "Ctrl+Shift+1");
        assert!(allowed(Key::Num1, Some(Key::Num1), CTRL) && allowed(Key::P, None, CTRL_SHIFT) && allowed(Key::F5, None, CTRL));
        // The shell's Ctrl+C, AltGr+Q (@), plain keys, copy and Alt+F4 stay what they are.
        for (k, m) in [(Key::C, CTRL), (Key::Q, Modifiers::ALT), (Key::A, Modifiers::NONE), (Key::F5, Modifiers::NONE), (Key::C, CTRL_SHIFT), (Key::F4, Modifiers::ALT)] {
            assert!(!allowed(k, Some(k), m), "{k:?} {m:?}");
        }
    }

    #[test]
    fn first_shortcuts_are_valid_and_differ() {
        let all: Vec<&Action> = GROUPS.iter().flat_map(|(_, a)| a.iter()).collect();
        for (i, a) in all.iter().enumerate().filter(|(_, a)| !a.default.is_empty()) {
            let key = a.default.strip_prefix("Ctrl+Shift+").and_then(Key::from_name).unwrap();
            assert!(allowed(key, None, CTRL_SHIFT), "{}", a.id);
            assert!(all[..i].iter().all(|b| b.default != a.default), "{}", a.id);
        }
        for s in &winsys::LOCAL_SHELLS {
            assert!(all.iter().any(|a| a.id == s.id), "{}", s.id);
        }
    }
}
