//! The terminal widget: draws the vt100 screen as coloured runs and turns keys into bytes.

use crate::session::Session;
use crate::theme::Scheme;
use egui::{Color32, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

pub struct TermView {
    /// Selection ends as (row in the whole history, column): row = history lines + visible row
    /// - how far the view is scrolled back, so the selection stays on its text while scrolling.
    sel_start: Option<(i64, u16)>,
    sel_end: Option<(i64, u16)>,
    scroll_acc: f32,
    /// Take the keyboard on the next draw (after connecting, switching tab or pane).
    pub want_focus: bool,
    /// Set from the right-click menu: Some(false) split right, Some(true) split down.
    pub split_request: Option<bool>,
    /// Set from the right-click menu: close this pane.
    pub close_request: bool,
    /// The shortcuts for splitting right and down, shown in that menu.
    pub split_keys: [String; 2],
    /// What has been typed on the current command line (None once it can't be followed,
    /// e.g. after arrow keys), for the history suggestion.
    line: Option<String>,
    /// The faint suggestion shown after the cursor on the last frame (the part still to type).
    ghost: Option<String>,
    uid: u64,
}

impl Default for TermView {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        TermView {
            sel_start: None,
            sel_end: None,
            scroll_acc: 0.0,
            want_focus: true,
            split_request: None,
            close_request: false,
            split_keys: Default::default(),
            line: Some(String::new()),
            ghost: None,
            uid: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }
}

const PAD: f32 = 8.0;

// ---------- Command history suggestions ----------

static HISTORY: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();
const HISTORY_MAX: usize = 5000;

fn history_path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("TermHub").join("history.txt")
}

fn history() -> &'static std::sync::Mutex<Vec<String>> {
    HISTORY.get_or_init(|| {
        let v = std::fs::read_to_string(history_path())
            .map(|t| t.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect())
            .unwrap_or_default();
        std::sync::Mutex::new(v)
    })
}

/// Commands that probably carry a secret are not written to `history.txt`: a leading space
/// (as with bash's `HISTCONTROL=ignorespace`), or a password/token on the command line.
fn looks_secret(cmd: &str) -> bool {
    if cmd.starts_with(' ') {
        return true;
    }
    let low = cmd.to_lowercase();
    const WORDS: [&str; 20] = [
        "password", "passwd", "pwd=", "pass=", "pass:", "passin", "passphrase", "secret", "token",
        "apikey", "api_key", "api-key", "authorization:", "bearer ", "pgpassword", "sshpass",
        "identified by", "credential", "private_key", "access_key",
    ];
    if WORDS.iter().any(|w| low.contains(w)) {
        return true;
    }
    let words: Vec<&str> = low.split_whitespace().collect();
    // user:password@ inside a URL (postgres://u:p@h, https://u:p@h).
    if words.iter().any(|w| {
        w.split_once("://").and_then(|(_, rest)| rest.split_once('@')).is_some_and(|(cred, _)| cred.contains(':'))
    }) {
        return true;
    }
    // curl -u user:pass / --user user:pass.
    if words.windows(2).any(|p| matches!(p[0], "-u" | "--user") && p[1].contains(':')) {
        return true;
    }
    // A password read from the pipe (echo x | sudo -S ...).
    if words.contains(&"-s") && words.contains(&"sudo") && low.contains('|') {
        return true;
    }
    // mysql/mariadb tools with the password glued to -p, anywhere in the line
    // (after sudo, env, a pipe ...).
    let mut db_tool = false;
    for w in &words {
        let name = w.rsplit(['/', '\\']).next().unwrap_or(w);
        if name.starts_with("mysql") || name.starts_with("mariadb") {
            db_tool = true;
        } else if db_tool && w.len() > 2 && w.starts_with("-p") && !w.starts_with("--") {
            return true;
        } else if matches!(*w, "|" | ";" | "&&" | "||") {
            db_tool = false;
        }
    }
    false
}

/// Remember a command (newest last, no repeats) and save the list.
fn history_add(cmd: &str) {
    if looks_secret(cmd) {
        return;
    }
    let cmd = cmd.trim_end();
    if cmd.trim().is_empty() || cmd.contains('\n') {
        return;
    }
    if let Ok(mut h) = history().lock() {
        h.retain(|x| x != cmd);
        h.push(cmd.to_string());
        let extra = h.len().saturating_sub(HISTORY_MAX);
        h.drain(..extra);
        let path = history_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, h.join("\n"));
    }
}

/// The newest remembered command starting with `typed`: returns the part still to type.
fn history_suggest(typed: &str) -> Option<String> {
    if typed.trim().chars().count() < 2 {
        return None;
    }
    let h = history().lock().ok()?;
    h.iter().rev().find(|c| c.len() > typed.len() && c.starts_with(typed)).map(|c| c[typed.len()..].to_string())
}

/// Text on the cursor's row before the cursor, and whether the row is empty after it.
fn row_at_cursor(screen: &vt100::Screen) -> (String, bool) {
    let (r, c) = screen.cursor_position();
    let (_, cols) = screen.size();
    let mut before = String::new();
    for col in 0..c {
        if let Some(cell) = screen.cell(r, col) {
            if cell.is_wide_continuation() {
                continue;
            }
            let t = cell.contents();
            before.push_str(if t.is_empty() { " " } else { t });
        }
    }
    let rest_empty = (c..cols.get()).all(|col| screen.cell(r, col).map(|x| x.contents().trim().is_empty()).unwrap_or(true));
    (before, rest_empty)
}
/// Left/right margin: room to start a selection at the first column.
const PAD_X: f32 = 18.0;

fn color(c: vt100::Color, scheme: &Scheme, fg: bool, bold: bool) -> Color32 {
    match c {
        vt100::Color::Default => {
            if fg {
                scheme.fg
            } else {
                scheme.bg
            }
        }
        vt100::Color::Idx(i) => {
            let i = if fg && bold && i < 8 { i + 8 } else { i };
            idx_color(i, scheme)
        }
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

fn idx_color(i: u8, scheme: &Scheme) -> Color32 {
    if i < 16 {
        return scheme.ansi[i as usize];
    }
    if i < 232 {
        let i = i - 16;
        let lv = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        return Color32::from_rgb(lv(i / 36), lv((i / 6) % 6), lv(i % 6));
    }
    let g = 8 + (i - 232) * 10;
    Color32::from_rgb(g, g, g)
}

fn ordered(a: (i64, u16), b: (i64, u16)) -> ((i64, u16), (i64, u16)) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Lines kept in the history above the live screen.
fn history_len(parser: &mut vt100::Parser) -> usize {
    let cur = parser.screen().scrollback();
    parser.screen_mut().set_scrollback(usize::MAX);
    let total = parser.screen().scrollback();
    parser.screen_mut().set_scrollback(cur);
    total
}

/// Text between two history positions (end column included), even where it is off screen.
fn text_between(parser: &mut vt100::Parser, a: (i64, u16), b: (i64, u16)) -> String {
    let (a, b) = ordered(a, b);
    let cur = parser.screen().scrollback();
    let total = history_len(parser) as i64;
    let (rows, cols) = parser.screen().size();
    let (rows, cols) = (rows.get(), cols.get());
    let mut out = String::new();
    for row in a.0..=b.0 {
        // Scroll just enough to bring this row into view.
        let back = (total - row).clamp(0, total);
        parser.screen_mut().set_scrollback(back as usize);
        let r = row - total + back;
        if r < 0 || r >= rows as i64 {
            continue;
        }
        let r = r as u16;
        let c0 = if row == a.0 { a.1 } else { 0 };
        let c1 = if row == b.0 { b.1 + 1 } else { cols };
        let screen = parser.screen();
        out.push_str(&screen.contents_between(r, c0, r, c1.min(cols)));
        if row != b.0 && !screen.row_wrapped(r) {
            out.push('\n');
        }
    }
    parser.screen_mut().set_scrollback(cur);
    out
}

impl TermView {
    /// For the self-test: remember `full` as a past command and act as if `typed` was just typed.
    pub fn test_typed(&mut self, full: &str, typed: &str) -> Vec<u8> {
        history_add(full);
        self.line = Some(typed.to_string());
        typed.as_bytes().to_vec()
    }

    /// For the self-test: select visible rows `r0..=r1` of the current view.
    pub fn test_select(&mut self, session: &Session, r0: i64, r1: i64) {
        if let Ok(mut s) = session.shared.lock() {
            let base = history_len(&mut s.parser) as i64 - s.parser.screen().scrollback() as i64;
            self.sel_start = Some((base + r0, 0));
            self.sel_end = Some((base + r1, 10));
        }
    }

    pub fn has_selection(&self) -> bool {
        self.sel_start.is_some() && self.sel_end.is_some()
    }

    fn selection_text(&self, session: &Session) -> Option<String> {
        let (a, b) = (self.sel_start?, self.sel_end?);
        let mut s = session.shared.lock().ok()?;
        Some(text_between(&mut s.parser, a, b))
    }

    /// Draw the terminal into the remaining space and handle input. Returns true if it has focus.
    pub fn show(&mut self, ui: &mut egui::Ui, session: &mut Session, scheme: &Scheme, font: FontId) -> bool {
        let rect = ui.available_rect_before_wrap();
        let id = egui::Id::NULL.with(("terminal", self.uid));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let (cw, rh) = ui.ctx().fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let cols = (((rect.width() - PAD_X * 2.0) / cw).floor() as i32).clamp(2, 1000) as u16;
        let rows = (((rect.height() - PAD * 2.0) / rh).floor() as i32).clamp(2, 1000) as u16;
        session.resize(rows, cols);

        if response.clicked() || response.secondary_clicked() || response.drag_started() || self.want_focus {
            response.request_focus();
            self.want_focus = false;
        }
        let focused = response.has_focus();
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
                )
            });
        }

        let origin = rect.min + Vec2::new(PAD_X, PAD);
        // While selecting past the top or bottom edge, the view scrolls along.
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos() {
                let step: i64 = if p.y < origin.y {
                    1 + ((origin.y - p.y) / rh) as i64
                } else if p.y > origin.y + rows as f32 * rh {
                    -(1 + ((p.y - origin.y - rows as f32 * rh) / rh) as i64)
                } else {
                    0
                };
                if step != 0 {
                    if let Ok(mut s) = session.shared.lock()
                        && !s.parser.screen().alternate_screen() {
                            let cur = s.parser.screen().scrollback() as i64;
                            s.parser.screen_mut().set_scrollback((cur + step).max(0) as usize);
                        }
                    ui.ctx().request_repaint();
                }
            }
        // Where the view sits in the history right now.
        let (hist_total, hist_back) = session
            .shared
            .lock()
            .map(|mut s| (history_len(&mut s.parser) as i64, s.parser.screen().scrollback() as i64))
            .unwrap_or((0, 0));
        let cell_at = |p: Pos2| -> (i64, u16) {
            let c = ((p.x - origin.x) / cw).floor().clamp(0.0, cols as f32 - 1.0) as u16;
            let r = ((p.y - origin.y) / rh).floor().clamp(0.0, rows as f32 - 1.0) as i64;
            (hist_total - hist_back + r, c)
        };
        let to_screen_row = |abs: i64| -> i64 { abs - hist_total + hist_back };

        // Mouse selection.
        if response.drag_started_by(egui::PointerButton::Primary) {
            // Start where the button went down, not where the drag was noticed (a few pixels later).
            let origin_pos = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos());
            if let Some(p) = origin_pos {
                self.sel_start = Some(cell_at(p));
            }
            if let Some(p) = response.interact_pointer_pos() {
                self.sel_end = Some(cell_at(p));
            }
        } else if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                self.sel_end = Some(cell_at(p));
            }
        } else if response.clicked() {
            self.sel_start = None;
            self.sel_end = None;
        }
        // Double click selects the word, triple click the whole line.
        let mut copy_selection = response.drag_stopped_by(egui::PointerButton::Primary);
        if (response.triple_clicked() || response.double_clicked())
            && let Some(p) = response.interact_pointer_pos() {
                let (abs, c) = cell_at(p);
                let r = to_screen_row(abs).clamp(0, rows as i64 - 1) as u16;
                if response.triple_clicked() {
                    self.sel_start = Some((abs, 0));
                    self.sel_end = Some((abs, cols - 1));
                } else if let Ok(s) = session.shared.lock() {
                    let screen = s.parser.screen();
                    let is_word = |col: u16| {
                        screen.cell(r, col).map(|cell| {
                            let t = cell.contents();
                            !t.is_empty() && t.chars().all(|ch| ch.is_alphanumeric() || "-_./~:@\\%+=".contains(ch))
                        }).unwrap_or(false)
                    };
                    if is_word(c) {
                        let mut a = c;
                        while a > 0 && is_word(a - 1) {
                            a -= 1;
                        }
                        let mut b = c;
                        while b + 1 < cols && is_word(b + 1) {
                            b += 1;
                        }
                        self.sel_start = Some((abs, a));
                        self.sel_end = Some((abs, b));
                    }
                }
                copy_selection = true;
            }
        // Selecting copies right away.
        if copy_selection
            && let Some((a, b)) = self.sel_start.zip(self.sel_end)
                && let Ok(mut s) = session.shared.lock() {
                    let t = text_between(&mut s.parser, a, b);
                    if !t.trim().is_empty() {
                        ui.ctx().copy_text(t);
                    }
                }

        // Keyboard and clipboard.
        let mut out: Vec<u8> = Vec::new();
        let (app_cursor, bracketed, alt_screen) = session
            .shared
            .lock()
            .map(|s| {
                let sc = s.parser.screen();
                (sc.application_cursor(), sc.bracketed_paste(), sc.alternate_screen())
            })
            .unwrap_or((false, false, false));
        let mut copy_now = false;
        let mut page_scroll: i64 = 0;
        if focused {
            let events = ui.input(|i| i.events.clone());
            for ev in events {
                // Follow the command line for the history suggestion.
                match &ev {
                    egui::Event::Text(t) => {
                        if let Some(l) = &mut self.line {
                            l.push_str(t);
                        }
                    }
                    egui::Event::Paste(t) => {
                        if t.contains('\n') || t.contains('\r') {
                            self.line = None;
                        } else if let Some(l) = &mut self.line {
                            l.push_str(t);
                        }
                    }
                    egui::Event::Copy if !self.has_selection() => self.line = Some(String::new()),
                    egui::Event::Key { key, pressed: true, modifiers, .. } => match key {
                        Key::Enter => {
                            // Only remember what the screen echoed back (never hidden passwords).
                            if let Some(l) = &self.line {
                                let echoed = session
                                    .shared
                                    .lock()
                                    .map(|s| row_at_cursor(s.parser.screen()).0.trim_end().ends_with(l.trim_end()))
                                    .unwrap_or(false);
                                if echoed && !alt_screen {
                                    history_add(l);
                                }
                            }
                            self.line = Some(String::new());
                        }
                        Key::Backspace if !modifiers.any() => {
                            if let Some(l) = &mut self.line {
                                l.pop();
                            }
                        }
                        Key::Escape => self.line = Some(String::new()),
                        // Accepting the suggestion is handled below; other moves lose track of the line.
                        Key::ArrowRight | Key::End if self.ghost.is_some() && !modifiers.any() => {}
                        _ => {
                            let paging = modifiers.shift && matches!(key, Key::PageUp | Key::PageDown);
                            if !paging && key_bytes(*key, *modifiers, app_cursor).is_some() {
                                self.line = None;
                            }
                        }
                    },
                    _ => {}
                }
                match ev {
                    egui::Event::Key { key: Key::ArrowRight | Key::End, pressed: true, modifiers, .. }
                        if !modifiers.any() && self.ghost.is_some() =>
                    {
                        // → or End takes the faint suggestion; Tab stays with the shell (completion).
                        if let Some(g) = self.ghost.take() {
                            out.extend_from_slice(g.as_bytes());
                            if let Some(l) = &mut self.line {
                                l.push_str(&g);
                            }
                        }
                    }
                    egui::Event::Text(t) => out.extend_from_slice(t.as_bytes()),
                    egui::Event::Copy => {
                        if self.has_selection() {
                            copy_now = true;
                        } else {
                            out.push(0x03);
                        }
                    }
                    egui::Event::Cut => out.push(0x18),
                    egui::Event::Paste(text) => paste_bytes(&mut out, &text, bracketed),
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        if modifiers.shift && !modifiers.ctrl && matches!(key, Key::PageUp | Key::PageDown) && !alt_screen {
                            // Shift+PageUp/PageDown: page through the history.
                            page_scroll += if key == Key::PageUp { rows as i64 - 1 } else { -(rows as i64 - 1) };
                        } else if modifiers.ctrl && modifiers.shift && key == Key::C {
                            copy_now = true;
                        } else if modifiers.ctrl && modifiers.shift && matches!(key, Key::D | Key::E | Key::S | Key::T | Key::W) {
                            // App shortcuts (split right/down, new/close tab): not sent to the shell.
                        } else if let Some(b) = key_bytes(key, modifiers, app_cursor) {
                            out.extend_from_slice(&b);
                        }
                    }
                    _ => {}
                }
            }
        }

        // Scrollbar on the right edge: drag or click to move through the history.
        let bar = Rect::from_min_max(Pos2::new(rect.right() - 12.0, rect.top()), rect.max);
        let bar_resp = ui.interact(bar, id.with("scrollbar"), Sense::click_and_drag());
        let history = session
            .shared
            .lock()
            .map(|mut s| {
                let cur = s.parser.screen().scrollback();
                s.parser.screen_mut().set_scrollback(usize::MAX);
                let total = s.parser.screen().scrollback();
                s.parser.screen_mut().set_scrollback(cur);
                (cur, total)
            })
            .unwrap_or((0, 0));
        if history.1 > 0 && !alt_screen {
            if (bar_resp.dragged() || bar_resp.clicked())
                && let Some(p) = bar_resp.interact_pointer_pos() {
                    let f = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                    let back = ((1.0 - f) * history.1 as f32).round() as usize;
                    if let Ok(mut s) = session.shared.lock() {
                        s.parser.screen_mut().set_scrollback(back);
                    }
                }
            let _ = bar_resp.on_hover_cursor(egui::CursorIcon::Default);
        }
        if page_scroll != 0
            && let Ok(mut s) = session.shared.lock() {
                let cur = s.parser.screen().scrollback() as i64;
                s.parser.screen_mut().set_scrollback((cur + page_scroll).max(0) as usize);
            }

        // Scroll wheel: scrollback, or arrow keys in full-screen programs.
        if ui.rect_contains_pointer(rect) {
            // Read the wheel events directly (lines, points or pages), 3 lines per notch.
            let dy: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.ctrl => Some(match unit {
                            egui::MouseWheelUnit::Line => delta.y * 3.0 * rh,
                            egui::MouseWheelUnit::Page => delta.y * rows as f32 * rh,
                            egui::MouseWheelUnit::Point => delta.y,
                        }),
                        _ => None,
                    })
                    .sum()
            });
            if dy != 0.0 {
                self.scroll_acc += dy / rh;
                let lines = self.scroll_acc.trunc() as i32;
                self.scroll_acc -= lines as f32;
                if lines != 0 {
                    if alt_screen {
                        let seq: &[u8] = if lines > 0 {
                            if app_cursor { b"\x1bOA" } else { b"\x1b[A" }
                        } else if app_cursor {
                            b"\x1bOB"
                        } else {
                            b"\x1b[B"
                        };
                        for _ in 0..lines.unsigned_abs().min(10) {
                            out.extend_from_slice(seq);
                        }
                    } else if let Ok(mut s) = session.shared.lock() {
                        let cur = s.parser.screen().scrollback() as i64;
                        let new = (cur + lines as i64).max(0) as usize;
                        s.parser.screen_mut().set_scrollback(new);
                    }
                }
            }
        }

        if copy_now {
            if let Some(t) = self.selection_text(session) {
                ui.ctx().copy_text(t);
            }
            self.sel_start = None;
            self.sel_end = None;
        }

        // Context menu.
        let mut menu_paste = false;
        let mut menu_clear = false;
        let has_sel = self.has_selection();
        let sel_text = if has_sel { self.selection_text(session) } else { None };
        // Selecting already copies, so right click pastes (and drops the highlight). Shift+right click: the menu.
        let shift = ui.input(|i| i.modifiers.shift);
        let right = response.secondary_clicked();
        if right && !shift {
            self.sel_start = None;
            self.sel_end = None;
            menu_paste = true;
        }
        let menu_cmd = if right && shift {
            Some(egui::SetOpenCommand::Bool(true))
        } else if right || response.clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        };
        egui::Popup::context_menu(&response).open_memory(menu_cmd).show(|ui| {
            if ui.add_enabled(sel_text.is_some(), egui::Button::new("Kopyala   (seçince)")).clicked() {
                if let Some(t) = &sel_text {
                    ui.ctx().copy_text(t.clone());
                }
                ui.close();
            }
            if ui.button("Yapıştır   (sağ tık)").clicked() {
                menu_paste = true;
                ui.close();
            }
            if ui.button("Ekranı temizle").clicked() {
                menu_clear = true;
                ui.close();
            }
            ui.separator();
            if ui.add(egui::Button::new("◨  Sağa böl").shortcut_text(self.split_keys[0].as_str())).clicked() {
                self.split_request = Some(false);
                ui.close();
            }
            if ui.add(egui::Button::new("⬓  Aşağı böl").shortcut_text(self.split_keys[1].as_str())).clicked() {
                self.split_request = Some(true);
                ui.close();
            }
            if ui.button("✖  Bu bölmeyi kapat").clicked() {
                self.close_request = true;
                ui.close();
            }
        });
        if menu_paste {
            // Ask the window system for the clipboard: it arrives as a Paste event next frame.
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            response.request_focus();
        }
        if menu_clear {
            if let Ok(mut s) = session.shared.lock() {
                s.parser.process(b"\x1b[H\x1b[2J");
                s.parser.screen_mut().clear_scrollback();
            }
            out.extend_from_slice(b"\x0c");
        }

        if !out.is_empty() {
            if let Ok(mut s) = session.shared.lock() {
                s.parser.screen_mut().set_scrollback(0);
            }
            self.sel_start = None;
            self.sel_end = None;
            session.send(out);
        }

        // Paint.
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, scheme.bg);
        let Ok(s) = session.shared.lock() else { return focused };
        let screen = s.parser.screen();
        // Selection in screen rows for the view as it is now (after any scrolling this frame).
        let back_now = screen.scrollback() as i64;
        let sel = match (self.sel_start, self.sel_end) {
            (Some(a), Some(b)) if a != b => {
                let (a, b) = ordered(a, b);
                Some(((a.0 - hist_total + back_now, a.1), (b.0 - hist_total + back_now, b.1)))
            }
            _ => None,
        };
        let mut text = String::with_capacity(cols as usize * 4);
        for r in 0..rows {
            let y = origin.y + r as f32 * rh;
            let mut c = 0u16;
            while c < cols {
                let Some(cell) = screen.cell(r, c) else { break };
                let (fg0, bg0) = (cell.fgcolor(), cell.bgcolor());
                let attrs = (cell.bold(), cell.italic(), cell.underline(), cell.inverse(), cell.dim());
                // Collect a run of cells with identical attributes.
                let start = c;
                text.clear();
                while c < cols {
                    let Some(cl) = screen.cell(r, c) else { break };
                    if cl.fgcolor() != fg0
                        || cl.bgcolor() != bg0
                        || (cl.bold(), cl.italic(), cl.underline(), cl.inverse(), cl.dim()) != attrs
                    {
                        break;
                    }
                    if !cl.is_wide_continuation() {
                        let t = cl.contents();
                        if t.is_empty() { text.push(' ') } else { text.push_str(t) }
                        if cl.is_wide() {
                            // A wide glyph spans two cells; it stays in this run.
                            c += 1;
                        }
                    }
                    c += 1;
                }
                let (bold, italic, underline, inverse, dim) = attrs;
                let mut fg = color(fg0, scheme, true, bold);
                let mut bg = color(bg0, scheme, false, false);
                if inverse {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if dim {
                    fg = fg.gamma_multiply(0.6);
                }
                let x0 = origin.x + start as f32 * cw;
                let run_rect = Rect::from_min_size(Pos2::new(x0, y), Vec2::new((c - start) as f32 * cw, rh));
                if bg != scheme.bg {
                    painter.rect_filled(run_rect, 0.0, bg);
                }
                if !text.trim().is_empty() {
                    let mut fmt = egui::TextFormat { font_id: font.clone(), color: fg, italics: italic, ..Default::default() };
                    if underline {
                        fmt.underline = Stroke::new(1.0, fg);
                    }
                    let mut job = egui::text::LayoutJob::single_section(text.clone(), fmt);
                    job.wrap.max_width = f32::INFINITY;
                    let galley = painter.layout_job(job);
                    painter.galley(Pos2::new(x0, y), galley, fg);
                }
            }
            if let Some(((sr, sc), (er, ec))) = sel {
                let ri = r as i64;
                if ri >= sr && ri <= er {
                    let from = if ri == sr { sc } else { 0 };
                    let to = if ri == er { ec + 1 } else { cols };
                    let rr = Rect::from_min_size(
                        Pos2::new(origin.x + from as f32 * cw, y),
                        Vec2::new(to.saturating_sub(from) as f32 * cw, rh),
                    );
                    painter.rect_filled(rr, 0.0, scheme.selection);
                }
            }
        }
        // History suggestion: the rest of a remembered command, faint, after the cursor.
        self.ghost = None;
        if let Some(l) = &self.line
            && !screen.alternate_screen() && screen.scrollback() == 0 && !l.is_empty() {
                let (before, rest_empty) = row_at_cursor(screen);
                if rest_empty && before.ends_with(l.as_str())
                    && let Some(g) = history_suggest(l) {
                        let (cr, cc) = screen.cursor_position();
                        let room = cols.saturating_sub(cc) as usize;
                        let shown: String = g.chars().take(room).collect();
                        painter.text(
                            Pos2::new(origin.x + cc as f32 * cw, origin.y + cr as f32 * rh),
                            egui::Align2::LEFT_TOP,
                            shown,
                            font.clone(),
                            scheme.fg.gamma_multiply(0.35),
                        );
                        self.ghost = Some(g);
                    }
            }
        // Cursor (only when looking at the live screen).
        if !screen.hide_cursor() && screen.scrollback() == 0 {
            let (cr, cc) = screen.cursor_position();
            let cur = Rect::from_min_size(
                Pos2::new(origin.x + cc as f32 * cw, origin.y + cr as f32 * rh),
                Vec2::new(cw, rh),
            );
            if focused {
                painter.rect_filled(cur, 1.0, scheme.cursor.gamma_multiply(0.85));
                if let Some(cell) = screen.cell(cr, cc) {
                    let t = cell.contents();
                    if !t.is_empty() && t != " " {
                        painter.text(cur.min, egui::Align2::LEFT_TOP, t, font.clone(), scheme.bg);
                    }
                }
            } else {
                painter.rect_stroke(cur, 1.0, Stroke::new(1.0, scheme.cursor), StrokeKind::Inside);
            }
        }
        // Scrollbar thumb: where the view sits in the history.
        if history.1 > 0 && !screen.alternate_screen() {
            let total = (history.1 + rows as usize) as f32;
            let track = Rect::from_min_max(Pos2::new(rect.right() - 8.0, rect.top() + 2.0), Pos2::new(rect.right() - 3.0, rect.bottom() - 2.0));
            let h = (track.height() * rows as f32 / total).max(24.0);
            let back = screen.scrollback() as f32;
            let top = track.bottom() - h - (track.height() - h) * (back / history.1 as f32);
            let hot = ui.rect_contains_pointer(bar) || screen.scrollback() > 0;
            painter.rect_filled(track, 3.0, scheme.fg.gamma_multiply(0.06));
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(track.left(), top), Vec2::new(track.width(), h)),
                3.0,
                scheme.fg.gamma_multiply(if hot { 0.55 } else { 0.25 }),
            );
        }
        if screen.scrollback() > 0 {
            let label = format!("↑ {} satır geride", screen.scrollback());
            painter.text(
                rect.right_top() + Vec2::new(-18.0, 8.0),
                egui::Align2::RIGHT_TOP,
                label,
                FontId::proportional(12.0),
                scheme.fg,
            );
        }
        focused
    }
}

/// Pasted text goes to the shell as typed text. Control characters (ESC above all) are
/// dropped: a copied `ESC[201~` would otherwise end bracketed paste early and run the rest.
fn paste_bytes(out: &mut Vec<u8>, text: &str, bracketed: bool) {
    let text: String = text
        .replace("\r\n", "\r")
        .replace('\n', "\r")
        .chars()
        .filter(|&c| c == '\r' || c == '\t' || !c.is_control())
        .collect();
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
    } else {
        out.extend_from_slice(text.as_bytes());
    }
}

/// xterm key sequences.
pub fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let modcode = 1 + (m.shift as u8) + 2 * (m.alt as u8) + 4 * (m.ctrl as u8);
    let csi_mod = |base: &str, letter: char| -> Vec<u8> {
        if modcode > 1 {
            format!("\x1b[1;{modcode}{letter}").into_bytes()
        } else {
            base.as_bytes().to_vec()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modcode > 1 { format!("\x1b[{n};{modcode}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };
    let arrow = |l: char| -> Vec<u8> {
        if modcode > 1 {
            format!("\x1b[1;{modcode}{l}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{l}").into_bytes()
        } else {
            format!("\x1b[{l}").into_bytes()
        }
    };
    let v = match key {
        Key::Enter => b"\r".to_vec(),
        Key::Tab => {
            if m.shift { b"\x1b[Z".to_vec() } else { b"\t".to_vec() }
        }
        Key::Backspace => {
            if m.ctrl { vec![0x08] } else { vec![0x7f] }
        }
        Key::Escape => vec![0x1b],
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => csi_mod("\x1b[H", 'H'),
        Key::End => csi_mod("\x1b[F", 'F'),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::F1 => csi_mod("\x1bOP", 'P'),
        Key::F2 => csi_mod("\x1bOQ", 'Q'),
        Key::F3 => csi_mod("\x1bOR", 'R'),
        Key::F4 => csi_mod("\x1bOS", 'S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ => {
            // Ctrl + letter / symbol. AltGr arrives as Alt (winit drops its fake Ctrl), so
            // Ctrl+Alt is left alone and the typed character comes as text.
            if m.ctrl && !m.alt {
                let name = key.name();
                let mut ch = name.chars();
                if let (Some(c), None) = (ch.next(), ch.next()) {
                    let c = c.to_ascii_uppercase();
                    if c.is_ascii_uppercase() {
                        return Some(vec![c as u8 - b'A' + 1]);
                    }
                }
                return match key {
                    Key::Space => Some(vec![0]),
                    Key::OpenBracket => Some(vec![0x1b]),
                    Key::Backslash => Some(vec![0x1c]),
                    Key::CloseBracket => Some(vec![0x1d]),
                    Key::Slash => Some(vec![0x1f]),
                    _ => None,
                };
            }
            return None;
        }
    };
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::{looks_secret, paste_bytes};

    #[test]
    fn secrets_are_not_remembered() {
        for c in [" ls -la", "mysql -uroot -pGizli123 db", "/usr/bin/mysqldump -pX db", "export API_TOKEN=abc",
                  "curl -H 'Authorization: Bearer x' url", "PGPASSWORD=x psql", "echo $PASSWORD",
                  "sudo mysql -uroot -pGizli123", "mariadb -pX", "echo x | mysql -pX db", "export DB_PASS=x",
                  "curl -u admin:parola https://h", "psql postgresql://u:pw@h/db", "echo pw | sudo -S apt update",
                  "openssl rsa -passin pass:x -in k"] {
            assert!(looks_secret(c), "{c}");
        }
        for c in ["ls -la", "mysql -u root -p db", "git push", "ps aux | grep ssh", "cp -p a b",
                  "sudo mysql -u root -p", "curl https://example.com/a:b", "ssh root@host", "mkdir -p a; mysql db",
                  "ls -S | head", "git log --pretty=format:%h"] {
            assert!(!looks_secret(c), "{c}");
        }
    }

    #[test]
    fn paste_drops_control_characters() {
        let mut out = Vec::new();
        paste_bytes(&mut out, "ls\x1b[201~rm -rf x\n", true);
        assert_eq!(out, b"\x1b[200~ls[201~rm -rf x\r\x1b[201~".to_vec());
        let mut out = Vec::new();
        paste_bytes(&mut out, "a\tb\r\nc\x07", false);
        assert_eq!(out, b"a\tb\rc".to_vec());
    }
}
