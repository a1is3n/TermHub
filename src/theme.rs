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

// App shell (estimated).
pub const SIDEBAR: Color32 = hex(0x0e1020);
pub const TOPBAR: Color32 = hex(0x0b0d19);
pub const MAIN: Color32 = hex(0x141729);
pub const CARD: Color32 = hex(0x1d2136);
pub const CARD_HOVER: Color32 = hex(0x262b45);
pub const FIELD: Color32 = hex(0x232740);
pub const TEXT: Color32 = hex(0xe2e3e8);
pub const MUTED: Color32 = hex(0x8d91a5);
pub const ACCENT: Color32 = hex(0x21b568);
pub const DANGER: Color32 = hex(0xf24e50);

pub const HOST_COLORS: [Color32; 6] = [
    hex(0x2091f6), hex(0xc13282), hex(0x21b568), hex(0xeca855), hex(0x8d5cf6), hex(0xf24e50),
];

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = MAIN;
        v.window_fill = CARD;
        v.extreme_bg_color = FIELD;
        v.faint_bg_color = CARD;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        v.hyperlink_color = ACCENT;
        v.widgets.inactive.weak_bg_fill = FIELD;
        v.widgets.inactive.bg_fill = FIELD;
        v.widgets.hovered.weak_bg_fill = CARD_HOVER;
        v.widgets.active.weak_bg_fill = CARD_HOVER;
        v.widgets.noninteractive.bg_stroke.color = hex(0x262b45);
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
