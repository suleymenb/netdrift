//! Design tokens: colours with roles, spacing, radii, shadows, type sizes,
//! fonts, and the egui style built from them. Everything visual comes from
//! here, for both the dark and the light theme.

use std::sync::Arc;

use eframe::egui::{
    self, style::ScrollStyle, vec2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Margin, Shadow, Stroke, Style, TextStyle, Theme,
};

use super::model::StatusKey;

/// Spacing scale (points).
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Corner radii.
pub mod radius {
    pub const SM: u8 = 4;
    pub const MD: u8 = 6;
    pub const LG: u8 = 10;
    pub const PILL: u8 = 255;
}

/// Type scale (points).
pub mod size {
    pub const CAPTION: f32 = 11.0;
    pub const SMALL: f32 = 12.0;
    pub const BODY: f32 = 13.5;
    pub const MONO: f32 = 12.5;
    pub const TITLE: f32 = 15.0;
    pub const H2: f32 = 18.0;
    pub const H1: f32 = 22.0;
    pub const DISPLAY: f32 = 30.0;
}

/// Colours by role. Every text colour is checked against WCAG AA (4.5:1) on
/// the surfaces it is used on (see the tests at the bottom).
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Window background.
    pub bg: Color32,
    /// Panels, cards.
    pub surface: Color32,
    /// Popups, buttons, raised cards.
    pub raised: Color32,
    /// Inputs, code blocks.
    pub sunken: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Line numbers, captions (still AA).
    pub faint: Color32,
    /// Accent fill (primary button, selection marker).
    pub accent: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    /// Accent as text / icon on normal surfaces (links, active nav).
    pub accent_text: Color32,
    pub ok: Color32,
    pub drift: Color32,
    pub fail: Color32,
    pub error: Color32,
    /// Diff: added / removed line backgrounds, search hit.
    pub add_bg: Color32,
    pub del_bg: Color32,
    pub hit_bg: Color32,
    /// Config syntax colours.
    pub syn_keyword: Color32,
    pub syn_string: Color32,
    pub syn_number: Color32,
    pub syn_comment: Color32,
    pub shadow: Color32,
    /// How strong status tints are (badge backgrounds).
    pub tint: f32,
}

pub static DARK: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(13, 16, 21),
    surface: Color32::from_rgb(20, 24, 31),
    raised: Color32::from_rgb(27, 32, 41),
    sunken: Color32::from_rgb(16, 19, 25),
    hover: Color32::from_rgb(35, 41, 52),
    border: Color32::from_rgb(40, 46, 57),
    border_strong: Color32::from_rgb(60, 68, 82),
    text: Color32::from_rgb(230, 234, 240),
    muted: Color32::from_rgb(168, 177, 190),
    faint: Color32::from_rgb(150, 160, 174),
    accent: Color32::from_rgb(94, 106, 210),
    on_accent: Color32::from_rgb(255, 255, 255),
    accent_text: Color32::from_rgb(151, 160, 255),
    ok: Color32::from_rgb(70, 190, 90),
    drift: Color32::from_rgb(215, 160, 45),
    fail: Color32::from_rgb(255, 124, 114),
    error: Color32::from_rgb(240, 140, 195),
    add_bg: Color32::from_rgb(22, 48, 33),
    del_bg: Color32::from_rgb(58, 27, 30),
    hit_bg: Color32::from_rgb(58, 50, 16),
    syn_keyword: Color32::from_rgb(151, 160, 255),
    syn_string: Color32::from_rgb(140, 210, 150),
    syn_number: Color32::from_rgb(236, 178, 110),
    syn_comment: Color32::from_rgb(140, 150, 164),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 110),
    tint: 0.16,
};

pub static LIGHT: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(245, 246, 248),
    surface: Color32::from_rgb(255, 255, 255),
    raised: Color32::from_rgb(255, 255, 255),
    sunken: Color32::from_rgb(248, 249, 251),
    hover: Color32::from_rgb(236, 238, 242),
    border: Color32::from_rgb(222, 226, 232),
    border_strong: Color32::from_rgb(196, 202, 212),
    text: Color32::from_rgb(20, 23, 28),
    muted: Color32::from_rgb(78, 86, 100),
    faint: Color32::from_rgb(92, 100, 113),
    accent: Color32::from_rgb(79, 91, 213),
    on_accent: Color32::from_rgb(255, 255, 255),
    accent_text: Color32::from_rgb(63, 74, 196),
    ok: Color32::from_rgb(16, 105, 42),
    drift: Color32::from_rgb(125, 82, 0),
    fail: Color32::from_rgb(176, 26, 38),
    error: Color32::from_rgb(170, 44, 118),
    add_bg: Color32::from_rgb(220, 247, 226),
    del_bg: Color32::from_rgb(253, 232, 231),
    hit_bg: Color32::from_rgb(255, 238, 170),
    syn_keyword: Color32::from_rgb(63, 74, 196),
    syn_string: Color32::from_rgb(20, 110, 48),
    syn_number: Color32::from_rgb(150, 75, 0),
    syn_comment: Color32::from_rgb(96, 104, 117),
    shadow: Color32::from_rgba_premultiplied(15, 20, 30, 28),
    tint: 0.12,
};

/// Deep navy with a teal accent.
pub static MIDNIGHT: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(10, 16, 30),
    surface: Color32::from_rgb(15, 23, 40),
    raised: Color32::from_rgb(21, 31, 52),
    sunken: Color32::from_rgb(12, 19, 34),
    hover: Color32::from_rgb(28, 40, 64),
    border: Color32::from_rgb(34, 46, 72),
    border_strong: Color32::from_rgb(54, 70, 102),
    text: Color32::from_rgb(228, 236, 248),
    muted: Color32::from_rgb(165, 180, 205),
    faint: Color32::from_rgb(150, 166, 194),
    accent: Color32::from_rgb(0, 112, 140),
    on_accent: Color32::from_rgb(255, 255, 255),
    accent_text: Color32::from_rgb(95, 205, 230),
    ok: Color32::from_rgb(80, 200, 120),
    drift: Color32::from_rgb(225, 175, 70),
    fail: Color32::from_rgb(255, 132, 122),
    error: Color32::from_rgb(240, 150, 205),
    add_bg: Color32::from_rgb(16, 48, 44),
    del_bg: Color32::from_rgb(60, 26, 38),
    hit_bg: Color32::from_rgb(60, 52, 20),
    syn_keyword: Color32::from_rgb(110, 205, 235),
    syn_string: Color32::from_rgb(150, 215, 160),
    syn_number: Color32::from_rgb(240, 185, 120),
    syn_comment: Color32::from_rgb(145, 160, 186),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 130),
    tint: 0.16,
};

/// Dark green tones.
pub static FOREST: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(12, 18, 15),
    surface: Color32::from_rgb(18, 26, 22),
    raised: Color32::from_rgb(25, 35, 30),
    sunken: Color32::from_rgb(14, 21, 18),
    hover: Color32::from_rgb(32, 45, 38),
    border: Color32::from_rgb(38, 52, 44),
    border_strong: Color32::from_rgb(58, 76, 66),
    text: Color32::from_rgb(226, 238, 230),
    muted: Color32::from_rgb(166, 186, 174),
    faint: Color32::from_rgb(150, 172, 159),
    accent: Color32::from_rgb(34, 120, 80),
    on_accent: Color32::from_rgb(255, 255, 255),
    accent_text: Color32::from_rgb(120, 215, 160),
    ok: Color32::from_rgb(110, 205, 120),
    drift: Color32::from_rgb(222, 172, 62),
    fail: Color32::from_rgb(255, 132, 118),
    error: Color32::from_rgb(240, 148, 202),
    add_bg: Color32::from_rgb(22, 52, 34),
    del_bg: Color32::from_rgb(60, 28, 30),
    hit_bg: Color32::from_rgb(58, 52, 18),
    syn_keyword: Color32::from_rgb(120, 215, 160),
    syn_string: Color32::from_rgb(195, 218, 140),
    syn_number: Color32::from_rgb(236, 182, 112),
    syn_comment: Color32::from_rgb(145, 166, 153),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 120),
    tint: 0.16,
};

/// Neutral greys with an amber accent.
pub static GRAPHITE: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(17, 17, 18),
    surface: Color32::from_rgb(24, 24, 26),
    raised: Color32::from_rgb(32, 32, 35),
    sunken: Color32::from_rgb(20, 20, 22),
    hover: Color32::from_rgb(40, 40, 44),
    border: Color32::from_rgb(48, 48, 52),
    border_strong: Color32::from_rgb(72, 72, 78),
    text: Color32::from_rgb(236, 236, 238),
    muted: Color32::from_rgb(178, 178, 184),
    faint: Color32::from_rgb(160, 160, 168),
    accent: Color32::from_rgb(232, 160, 50),
    on_accent: Color32::from_rgb(20, 20, 20),
    accent_text: Color32::from_rgb(242, 182, 86),
    ok: Color32::from_rgb(96, 198, 110),
    drift: Color32::from_rgb(222, 172, 62),
    fail: Color32::from_rgb(255, 130, 120),
    error: Color32::from_rgb(238, 148, 202),
    add_bg: Color32::from_rgb(24, 50, 32),
    del_bg: Color32::from_rgb(62, 28, 30),
    hit_bg: Color32::from_rgb(64, 54, 18),
    syn_keyword: Color32::from_rgb(242, 182, 86),
    syn_string: Color32::from_rgb(150, 210, 150),
    syn_number: Color32::from_rgb(130, 190, 240),
    syn_comment: Color32::from_rgb(155, 155, 163),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 120),
    tint: 0.16,
};

/// Black and white with bright status colours, for low vision and glare.
pub static CONTRAST: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(0, 0, 0),
    surface: Color32::from_rgb(10, 10, 10),
    raised: Color32::from_rgb(20, 20, 20),
    sunken: Color32::from_rgb(0, 0, 0),
    hover: Color32::from_rgb(38, 38, 38),
    border: Color32::from_rgb(130, 130, 130),
    border_strong: Color32::from_rgb(210, 210, 210),
    text: Color32::from_rgb(255, 255, 255),
    muted: Color32::from_rgb(228, 228, 228),
    faint: Color32::from_rgb(208, 208, 208),
    accent: Color32::from_rgb(255, 214, 0),
    on_accent: Color32::from_rgb(0, 0, 0),
    accent_text: Color32::from_rgb(255, 222, 70),
    ok: Color32::from_rgb(100, 240, 130),
    drift: Color32::from_rgb(255, 204, 70),
    fail: Color32::from_rgb(255, 165, 160),
    error: Color32::from_rgb(255, 150, 225),
    add_bg: Color32::from_rgb(0, 56, 20),
    del_bg: Color32::from_rgb(76, 0, 12),
    hit_bg: Color32::from_rgb(84, 66, 0),
    syn_keyword: Color32::from_rgb(140, 205, 255),
    syn_string: Color32::from_rgb(150, 245, 160),
    syn_number: Color32::from_rgb(255, 204, 128),
    syn_comment: Color32::from_rgb(208, 208, 208),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 0),
    tint: 0.22,
};

/// Warm, paper-like light theme.
pub static PAPER: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(246, 241, 231),
    surface: Color32::from_rgb(252, 249, 242),
    raised: Color32::from_rgb(255, 253, 248),
    sunken: Color32::from_rgb(243, 237, 226),
    hover: Color32::from_rgb(236, 229, 215),
    border: Color32::from_rgb(222, 212, 195),
    border_strong: Color32::from_rgb(200, 188, 168),
    text: Color32::from_rgb(40, 32, 22),
    muted: Color32::from_rgb(92, 80, 64),
    faint: Color32::from_rgb(102, 90, 74),
    accent: Color32::from_rgb(150, 80, 30),
    on_accent: Color32::from_rgb(255, 255, 255),
    accent_text: Color32::from_rgb(138, 68, 18),
    ok: Color32::from_rgb(28, 102, 40),
    drift: Color32::from_rgb(120, 78, 0),
    fail: Color32::from_rgb(168, 30, 30),
    error: Color32::from_rgb(158, 40, 108),
    add_bg: Color32::from_rgb(222, 242, 210),
    del_bg: Color32::from_rgb(250, 226, 218),
    hit_bg: Color32::from_rgb(250, 232, 160),
    syn_keyword: Color32::from_rgb(138, 68, 18),
    syn_string: Color32::from_rgb(28, 102, 44),
    syn_number: Color32::from_rgb(30, 80, 150),
    syn_comment: Color32::from_rgb(100, 90, 76),
    shadow: Color32::from_rgba_premultiplied(40, 30, 10, 26),
    tint: 0.12,
};

/// Cool blue-grey light theme.
pub static ARCTIC: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(238, 243, 248),
    surface: Color32::from_rgb(250, 252, 255),
    raised: Color32::from_rgb(255, 255, 255),
    sunken: Color32::from_rgb(244, 247, 251),
    hover: Color32::from_rgb(228, 235, 243),
    border: Color32::from_rgb(210, 220, 232),
    border_strong: Color32::from_rgb(184, 198, 215),
    text: Color32::from_rgb(16, 24, 36),
    muted: Color32::from_rgb(66, 80, 100),
    faint: Color32::from_rgb(78, 92, 112),
    accent: Color32::from_rgb(20, 100, 170),
    on_accent: Color32::from_rgb(255, 255, 255),
    accent_text: Color32::from_rgb(16, 88, 158),
    ok: Color32::from_rgb(16, 105, 42),
    drift: Color32::from_rgb(122, 80, 0),
    fail: Color32::from_rgb(176, 26, 38),
    error: Color32::from_rgb(156, 36, 106),
    add_bg: Color32::from_rgb(218, 245, 228),
    del_bg: Color32::from_rgb(252, 230, 232),
    hit_bg: Color32::from_rgb(255, 238, 170),
    syn_keyword: Color32::from_rgb(16, 88, 158),
    syn_string: Color32::from_rgb(20, 108, 48),
    syn_number: Color32::from_rgb(148, 74, 0),
    syn_comment: Color32::from_rgb(80, 94, 114),
    shadow: Color32::from_rgba_premultiplied(15, 25, 40, 26),
    tint: 0.12,
};

/// Every palette, for the contrast test.
#[cfg(test)]
pub static ALL: [(&str, &Palette); 8] = [
    ("dark", &DARK),
    ("light", &LIGHT),
    ("midnight", &MIDNIGHT),
    ("forest", &FOREST),
    ("graphite", &GRAPHITE),
    ("contrast", &CONTRAST),
    ("paper", &PAPER),
    ("arctic", &ARCTIC),
];

impl Palette {
    pub fn of(theme: Theme) -> &'static Palette {
        match theme {
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
        }
    }

    pub fn key(&self, key: StatusKey) -> Color32 {
        match key {
            StatusKey::Ok => self.ok,
            StatusKey::Drift => self.drift,
            StatusKey::Compliance => self.fail,
            StatusKey::Error => self.error,
            StatusKey::Pending => self.muted,
        }
    }

    /// `color` laid over `under` at strength `alpha` (opaque result).
    pub fn mix(color: Color32, under: Color32, alpha: f32) -> Color32 {
        let m = |a: u8, b: u8| -> u8 {
            (f32::from(a) * alpha + f32::from(b) * (1.0 - alpha)).round() as u8
        };
        Color32::from_rgb(
            m(color.r(), under.r()),
            m(color.g(), under.g()),
            m(color.b(), under.b()),
        )
    }

    /// Badge background for a status colour on `under`.
    pub fn tinted(&self, color: Color32, under: Color32) -> Color32 {
        Self::mix(color, under, self.tint)
    }

    pub fn card_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 2],
            blur: if self.dark { 10 } else { 8 },
            spread: 0,
            color: self.shadow,
        }
    }
}

// ------------------------------------------------------------------ fonts --

pub(super) const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
pub(super) const INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
pub(super) const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
pub(super) const JETBRAINS_MONO: &[u8] =
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");

pub fn medium_family() -> FontFamily {
    FontFamily::Name("inter-medium".into())
}

pub fn semibold_family() -> FontFamily {
    FontFamily::Name("inter-semibold".into())
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, medium_family())
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, semibold_family())
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Inter for the UI, JetBrains Mono for configs, Phosphor for icons. The
/// egui defaults stay behind them as fallbacks (e.g. for rare symbols).
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Without their Private Use Area glyphs, so Phosphor icons win there.
    let mut add = |name: &str, bytes: &'static [u8]| {
        let data = FontData::from_owned(super::fontpatch::without_private_use(bytes));
        fonts.font_data.insert(name.into(), Arc::new(data));
    };
    add("inter", INTER);
    add("inter-medium", INTER_MEDIUM);
    add("inter-semibold", INTER_SEMIBOLD);
    add("jetbrains-mono", JETBRAINS_MONO);
    fonts.font_data.insert(
        "phosphor".into(),
        Arc::new(egui_phosphor::Variant::Regular.font_data()),
    );

    let fallbacks: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |first: &str| {
        let mut v = vec![first.to_string(), "phosphor".to_string()];
        v.extend(fallbacks.iter().cloned());
        v
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family("inter"));
    fonts
        .families
        .insert(medium_family(), family("inter-medium"));
    fonts
        .families
        .insert(semibold_family(), family("inter-semibold"));
    let mut mono_family = vec!["jetbrains-mono".to_string(), "phosphor".to_string()];
    mono_family.extend(
        fonts
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default(),
    );
    fonts.families.insert(FontFamily::Monospace, mono_family);
    ctx.set_fonts(fonts);
}

// ------------------------------------------------------------------ style --

pub(super) fn style_for(p: &Palette) -> Style {
    let mut s = Style {
        visuals: if p.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        },
        ..Style::default()
    };
    let v = &mut s.visuals;
    v.panel_fill = p.bg;
    v.window_fill = p.raised;
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.extreme_bg_color = p.sunken;
    v.faint_bg_color = p.surface;
    v.code_bg_color = p.sunken;
    v.hyperlink_color = p.accent_text;
    v.warn_fg_color = p.drift;
    v.error_fg_color = p.fail;
    v.window_corner_radius = CornerRadius::same(radius::LG);
    v.menu_corner_radius = CornerRadius::same(radius::MD);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: p.shadow,
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: p.shadow,
    };
    v.selection.bg_fill = Palette::mix(p.accent, p.surface, 0.45);
    v.selection.stroke = Stroke::new(1.0_f32, p.text);
    v.striped = false;
    v.indent_has_left_vline = false;
    v.button_frame = true;
    v.slider_trailing_fill = true;

    let cr = CornerRadius::same(radius::MD);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.noninteractive.corner_radius = cr;
    w.inactive.bg_fill = p.sunken;
    w.inactive.weak_bg_fill = p.raised;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.inactive.corner_radius = cr;
    w.hovered.bg_fill = p.hover;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.hovered.corner_radius = cr;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = p.hover;
    w.active.weak_bg_fill = p.hover;
    w.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    w.active.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.active.corner_radius = cr;
    w.active.expansion = 0.0;
    w.open = w.active;

    s.spacing.item_spacing = vec2(space::S, 6.0);
    s.spacing.button_padding = vec2(10.0, 5.0);
    s.spacing.interact_size.y = 28.0;
    s.spacing.menu_margin = Margin::same(6);
    s.spacing.window_margin = Margin::same(16);
    s.spacing.scroll = ScrollStyle::thin();

    s.text_styles = [
        (TextStyle::Small, body(size::SMALL)),
        (TextStyle::Body, body(size::BODY)),
        (TextStyle::Button, medium(size::BODY)),
        (TextStyle::Heading, strong(size::H2)),
        (TextStyle::Monospace, mono(size::MONO)),
    ]
    .into();
    s.animation_time = 0.12;
    s.interaction.selectable_labels = false;
    s
}

/// Install fonts and both styles; the active one follows `ctx.set_theme`.
pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_style_of(Theme::Dark, style_for(&DARK));
    ctx.set_style_of(Theme::Light, style_for(&LIGHT));
}

// --------------------------------------------------------------- contrast --

#[cfg(test)]
/// WCAG relative luminance of an opaque colour.
pub fn luminance(c: Color32) -> f64 {
    let channel = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.039_28 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

#[cfg(test)]
/// WCAG contrast ratio (1..=21).
pub fn contrast(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, fg: Color32, bg: Color32, failures: &mut Vec<String>) {
        let ratio = contrast(fg, bg);
        if ratio < 4.5 {
            failures.push(format!("{name}: {ratio:.2}:1"));
        }
    }

    #[test]
    fn text_meets_wcag_aa_in_every_theme() {
        let mut failures = Vec::new();
        for (t, p) in ALL {
            for (bg_name, bg) in [
                ("bg", p.bg),
                ("surface", p.surface),
                ("raised", p.raised),
                ("sunken", p.sunken),
                ("hover", p.hover),
            ] {
                for (fg_name, fg) in [
                    ("text", p.text),
                    ("muted", p.muted),
                    ("faint", p.faint),
                    ("accent_text", p.accent_text),
                    ("syn_keyword", p.syn_keyword),
                    ("syn_string", p.syn_string),
                    ("syn_number", p.syn_number),
                    ("syn_comment", p.syn_comment),
                ] {
                    check(
                        &format!("{t} {fg_name} on {bg_name}"),
                        fg,
                        bg,
                        &mut failures,
                    );
                }
                // Status text inside its own tinted badge, and plain on the surface.
                for (s_name, s) in [
                    ("ok", p.ok),
                    ("drift", p.drift),
                    ("fail", p.fail),
                    ("error", p.error),
                ] {
                    check(
                        &format!("{t} {s_name} badge on {bg_name}"),
                        s,
                        p.tinted(s, bg),
                        &mut failures,
                    );
                    check(&format!("{t} {s_name} on {bg_name}"), s, bg, &mut failures);
                }
            }
            check(
                &format!("{t} on_accent on accent"),
                p.on_accent,
                p.accent,
                &mut failures,
            );
            for (name, bg) in [
                ("add_bg", p.add_bg),
                ("del_bg", p.del_bg),
                ("hit_bg", p.hit_bg),
            ] {
                check(&format!("{t} text on {name}"), p.text, bg, &mut failures);
                check(&format!("{t} faint on {name}"), p.faint, bg, &mut failures);
                check(
                    &format!("{t} keyword on {name}"),
                    p.syn_keyword,
                    bg,
                    &mut failures,
                );
            }
        }
        assert!(
            failures.is_empty(),
            "below WCAG AA:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn contrast_formula_matches_known_values() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-9);
    }
}
