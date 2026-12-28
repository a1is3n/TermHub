//! Colours: terminal schemes (see schemes.rs) and the app shell colours.

use egui::Color32;

pub struct Scheme {
    pub name: &'static str,
    pub bg: Color32,
    pub fg: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    pub ansi: [Color32; 16],
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The dark colour schemes.
pub fn schemes() -> Vec<Scheme> {
    crate::schemes::DARK_SCHEMES
        .iter()
        .map(|&(name, bg, fg, cursor, (r, g, b, a), pal)| Scheme {
            name,
            bg: hex(bg),
            fg: hex(fg),
            cursor: hex(cursor),
            selection: Color32::from_rgba_unmultiplied(r, g, b, a.min(0x80)),
            ansi: pal.map(hex),
        })
        .collect()
}

pub fn scheme(index: usize) -> Scheme {
    let mut all = schemes();
    let i = index.min(all.len() - 1);
    all.swap_remove(i)
}

/// Terminal fonts: the monospace fonts found on this computer, plus the built-in one.
/// Common programmer fonts that Windows may have.
pub const TERMINAL_FONTS: &[(&str, &str)] = &[
    ("Consolas", r"C:\Windows\Fonts\consola.ttf"),
    ("Cascadia Mono", r"C:\Windows\Fonts\CascadiaMono.ttf"),
    ("Cascadia Code", r"C:\Windows\Fonts\CascadiaCode.ttf"),
    ("Lucida Console", r"C:\Windows\Fonts\lucon.ttf"),
    ("Courier New", r"C:\Windows\Fonts\cour.ttf"),
    ("Source Code Pro", r"C:\Windows\Fonts\SourceCodePro-Regular.ttf"),
    ("Fira Code", r"C:\Windows\Fonts\FiraCode-Regular.ttf"),
    ("JetBrains Mono", r"C:\Windows\Fonts\JetBrainsMono-Regular.ttf"),
    ("Ubuntu Mono", "UbuntuMono[wght].ttf"),
];
pub const BUILTIN_FONT: &str = "Hack (yerleşik)";

fn font_file(path: &str) -> Option<Vec<u8>> {
    if path.contains(':') {
        return std::fs::read(path).ok();
    }
    // Fonts installed for this user only.
    let dir = dirs::data_local_dir()?.join("Microsoft").join("Windows").join("Fonts");
    std::fs::read(dir.join(path)).ok()
}

/// Names of the terminal fonts available here (built-in last).
pub fn available_fonts(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp::<Vec<String>>(egui::Id::NULL.with("term-fonts"))).unwrap_or_default()
}

pub fn terminal_family(name: &str) -> egui::FontFamily {
    if name == BUILTIN_FONT {
        egui::FontFamily::Monospace
    } else {
        egui::FontFamily::Name(format!("term-{name}").into())
    }
}

/// The colours of everything around the terminal: side menu, tab bar, panels, cards, buttons.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    pub sidebar: Color32,
    pub topbar: Color32,
    pub main: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub field: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub danger: Color32,
    /// Behind selected text and rows.
    pub selection: Color32,
}

/// The app's own look, used with the default scheme.
const DEFAULT_PALETTE: Palette = Palette {
    sidebar: hex(0x0e1020),
    topbar: hex(0x0b0d19),
    main: hex(0x141729),
    card: hex(0x1d2136),
    card_hover: hex(0x262b45),
    field: hex(0x232740),
    text: hex(0xe2e3e8),
    muted: hex(0x8d91a5),
    accent: hex(0x21b568),
    danger: hex(0xf24e50),
    // The accent at 60 %.
    selection: Color32::from_rgba_premultiplied(20, 109, 62, 153),
};

thread_local! {
    // Only the window's thread draws, so the palette in use lives there.
    static PALETTE: std::cell::Cell<Palette> = const { std::cell::Cell::new(DEFAULT_PALETTE) };
}

/// The interface colours in use now.
pub fn pal() -> Palette {
    PALETTE.get()
}

/// `a` moved towards `b` by `t` (0..=1).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// WCAG contrast ratio, 1 (the same) to 21 (black on white).
fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `c`, lightened only as far as needed to stand out from `on` by `ratio`.
fn readable(c: Color32, on: Color32, ratio: f32) -> Color32 {
    (0..=20).map(|i| mix(c, Color32::WHITE, i as f32 / 20.0)).find(|x| contrast(*x, on) >= ratio).unwrap_or(Color32::WHITE)
}

/// Text on a filled button: white, or black where white would be hard to read.
pub fn on_fill(fill: Color32) -> Color32 {
    if contrast(Color32::WHITE, fill) >= 2.5 { Color32::WHITE } else { Color32::BLACK }
}

/// Interface colours that go with a terminal scheme (0 is the app's own look).
fn palette(index: usize) -> Palette {
    if index == 0 {
        return DEFAULT_PALETTE;
    }
    let s = scheme(index);
    let card_hover = mix(s.bg, s.fg, 0.13);
    let text = readable(s.fg, card_hover, 7.0);
    // The scheme's blue marks what is selected; another of its colours where the blue is too dark.
    let accent = [4, 12, 2, 10].map(|i| s.ansi[i]).into_iter().find(|c| contrast(*c, card_hover) >= 3.0).unwrap_or(s.ansi[12]);
    let accent = readable(accent, card_hover, 3.0);
    Palette {
        sidebar: mix(s.bg, Color32::BLACK, 0.28),
        topbar: mix(s.bg, Color32::BLACK, 0.42),
        main: s.bg,
        card: mix(s.bg, s.fg, 0.07),
        card_hover,
        field: mix(s.bg, s.fg, 0.11),
        text,
        muted: readable(mix(s.bg, text, 0.6), card_hover, 4.5),
        accent,
        danger: readable(s.ansi[1], card_hover, 3.0),
        selection: mix(s.bg, accent, 0.35),
    }
}

pub const HOST_COLORS: [Color32; 6] = [
    hex(0x2091f6), hex(0xc13282), hex(0x21b568), hex(0xeca855), hex(0x8d5cf6), hex(0xf24e50),
];

/// Colours the whole window to go with the terminal scheme `index`.
pub fn apply(ctx: &egui::Context, index: usize) {
    let pal = palette(index);
    PALETTE.set(pal);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = pal.main;
        v.window_fill = pal.card;
        v.extreme_bg_color = pal.field;
        v.faint_bg_color = pal.card;
        v.override_text_color = Some(pal.text);
        v.selection.bg_fill = pal.selection;
        v.hyperlink_color = pal.accent;
        v.widgets.inactive.weak_bg_fill = pal.field;
        v.widgets.inactive.bg_fill = pal.field;
        v.widgets.hovered.weak_bg_fill = pal.card_hover;
        v.widgets.active.weak_bg_fill = pal.card_hover;
        v.widgets.noninteractive.bg_stroke.color = pal.card_hover;
        let r = egui::CornerRadius::same(6);
        v.widgets.inactive.corner_radius = r;
        v.widgets.hovered.corner_radius = r;
        v.widgets.active.corner_radius = r;
        v.window_corner_radius = egui::CornerRadius::same(10);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
    });
}

pub fn fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let mut add = |name: &str, path: &str, family: egui::FontFamily| {
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            defs.families.entry(family).or_default().insert(0, name.to_owned());
        }
    };
    if cfg!(windows) {
        add("segoe", "C:\\Windows\\Fonts\\segoeui.ttf", egui::FontFamily::Proportional);
        add("consolas", "C:\\Windows\\Fonts\\consola.ttf", egui::FontFamily::Monospace);
    }
    // Each terminal font gets its own family: the font, then Hack and the symbol fonts as fallbacks.
    let mut names = Vec::new();
    for (name, path) in TERMINAL_FONTS {
        if let Some(bytes) = font_file(path) {
            let key = format!("file-{name}");
            defs.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            defs.families.insert(egui::FontFamily::Name(format!("term-{name}").into()), vec![key]);
            names.push(name.to_string());
        }
    }
    names.push(BUILTIN_FONT.to_string());
    // Fallbacks for symbols and icons not in the fonts above.
    if cfg!(windows) {
        for (name, path) in [("segoe-symbol", "C:\\Windows\\Fonts\\seguisym.ttf"), ("segoe-emoji", "C:\\Windows\\Fonts\\seguiemj.ttf")] {
            if let Ok(bytes) = std::fs::read(path) {
                defs.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    defs.families.entry(fam).or_default().push(name.to_owned());
                }
            }
        }
    }
    // Fallbacks for every terminal family: the built-in monospace list (Hack, symbols).
    let mono = defs.families.get(&egui::FontFamily::Monospace).cloned().unwrap_or_default();
    for name in &names {
        let fam = terminal_family(name);
        if let egui::FontFamily::Name(_) = fam
            && let Some(list) = defs.families.get_mut(&fam) {
                for f in &mono {
                    if !list.contains(f) {
                        list.push(f.clone());
                    }
                }
            }
    }
    ctx.set_fonts(defs);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("term-fonts"), names));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_is_readable_in_every_scheme() {
        for (i, s) in schemes().iter().enumerate().skip(1) {
            let p = palette(i);
            for bg in [p.sidebar, p.topbar, p.main, p.card, p.card_hover, p.field] {
                assert!(contrast(p.text, bg) >= 6.9, "{}: text", s.name);
                assert!(contrast(p.muted, bg) >= 4.4, "{}: muted", s.name);
                assert!(contrast(p.accent, bg) >= 2.9, "{}: accent", s.name);
                assert!(contrast(p.danger, bg) >= 2.9, "{}: danger", s.name);
            }
            assert!(contrast(p.text, p.selection) >= 4.5, "{}: selection {}", s.name, contrast(p.text, p.selection));
        }
    }

    #[test]
    fn default_scheme_keeps_the_own_look() {
        assert_eq!(palette(0), DEFAULT_PALETTE);
        assert_eq!(palette(0).main, scheme(0).bg);
        assert_eq!(palette(0).selection, palette(0).accent.gamma_multiply(0.6));
    }
}
