use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use eframe::egui::{self, Color32, CornerRadius, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveFxKind {
    None,
    Christmas,
    Cyberpunk,
    Aurora,
    Synthwave,
}

#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub is_light: bool,
    pub live_fx: LiveFxKind,
    pub bg_base: Color32,
    pub bg_surface: Color32,
    pub bg_elevated: Color32,
    pub hover_fill: Color32,
    pub active_fill: Color32,
    pub border: Color32,
    pub text_hi: Color32,
    pub text_mid: Color32,
    pub text_low: Color32,
    pub accent: Color32,
    pub accent_mint: Color32,
    pub accent_violet: Color32,
    pub accent_warn: Color32,
    pub bass_col: Color32,
    pub knob_track: Color32,
    pub knob_face_hi: Color32,
    pub knob_face_lo: Color32,
    pub knob_ring: Color32,
    pub grid_major: Color32,
    pub grid_minor: Color32,
    pub hud_bg: Color32,
    pub popup_bg: Color32,
}

/// 9 curated audio-plugin palettes: 5 static studio themes + 4 lightweight animated live themes.
pub const THEMES: [ThemePalette; 9] = [
    // 0: Obsidian (default)
    ThemePalette {
        id: "obsidian",
        name: "Obsidian",
        subtitle: "Pro-Q 4 × Linear Dark",
        is_light: false,
        live_fx: LiveFxKind::None,
        bg_base: Color32::from_rgb(12, 14, 20),
        bg_surface: Color32::from_rgb(18, 22, 32),
        bg_elevated: Color32::from_rgb(24, 30, 44),
        hover_fill: Color32::from_rgb(31, 39, 57),
        active_fill: Color32::from_rgb(38, 48, 70),
        border: Color32::from_rgb(35, 43, 61),
        text_hi: Color32::from_rgb(239, 244, 251),
        text_mid: Color32::from_rgb(148, 163, 189),
        text_low: Color32::from_rgb(122, 136, 162),
        accent: Color32::from_rgb(0, 229, 255),
        accent_mint: Color32::from_rgb(45, 242, 204),
        accent_violet: Color32::from_rgb(139, 108, 255),
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(56, 189, 248),
        knob_track: Color32::from_rgb(31, 38, 54),
        knob_face_hi: Color32::from_rgb(30, 37, 54),
        knob_face_lo: Color32::from_rgb(20, 25, 37),
        knob_ring: Color32::from_rgb(48, 58, 82),
        grid_major: Color32::from_rgba_premultiplied(30, 35, 45, 92),
        grid_minor: Color32::from_rgba_premultiplied(9, 11, 15, 52),
        hud_bg: Color32::from_rgb(12, 16, 26),
        popup_bg: Color32::from_rgb(15, 19, 29),
    },
    // 1: Catppuccin Mocha
    ThemePalette {
        id: "catppuccin",
        name: "Catppuccin",
        subtitle: "Mocha velvet pastels",
        is_light: false,
        live_fx: LiveFxKind::None,
        bg_base: Color32::from_rgb(24, 24, 37),      // Mantle #181825
        bg_surface: Color32::from_rgb(30, 30, 46),   // Base #1E1E2E
        bg_elevated: Color32::from_rgb(49, 50, 68),  // Surface0 #313244
        hover_fill: Color32::from_rgb(59, 61, 82),
        active_fill: Color32::from_rgb(69, 71, 90),  // Surface1 #45475A
        border: Color32::from_rgb(69, 71, 90),
        text_hi: Color32::from_rgb(205, 214, 244),   // Text #CDD6F4
        text_mid: Color32::from_rgb(166, 173, 200),  // Subtext0 #A6ADC8
        text_low: Color32::from_rgb(127, 132, 156),  // Overlay1 #7F849C (AA-safe on Mantle)
        accent: Color32::from_rgb(137, 220, 235),    // Sky #89DCEB
        accent_mint: Color32::from_rgb(148, 226, 213), // Teal #94E2D5
        accent_violet: Color32::from_rgb(203, 166, 247), // Mauve #CBA6F7
        accent_warn: Color32::from_rgb(243, 139, 168), // Red #F38BA8
        bass_col: Color32::from_rgb(250, 179, 135),  // Peach #FAB387
        knob_track: Color32::from_rgb(49, 50, 68),
        knob_face_hi: Color32::from_rgb(55, 57, 78),
        knob_face_lo: Color32::from_rgb(36, 36, 54),
        knob_ring: Color32::from_rgb(88, 91, 112),
        grid_major: Color32::from_rgb(69, 71, 90),
        grid_minor: Color32::from_rgb(45, 46, 65),
        hud_bg: Color32::from_rgb(24, 24, 37),
        popup_bg: Color32::from_rgb(26, 26, 40),
    },
    // 2: Warm Analog (UAD / Teenage Engineering)
    ThemePalette {
        id: "analog",
        name: "Analog",
        subtitle: "Warm amber hardware",
        is_light: false,
        live_fx: LiveFxKind::None,
        bg_base: Color32::from_rgb(20, 17, 15),
        bg_surface: Color32::from_rgb(28, 24, 21),
        bg_elevated: Color32::from_rgb(40, 34, 29),
        hover_fill: Color32::from_rgb(50, 42, 36),
        active_fill: Color32::from_rgb(62, 52, 44),
        border: Color32::from_rgb(62, 52, 44),
        text_hi: Color32::from_rgb(246, 239, 230),
        text_mid: Color32::from_rgb(184, 169, 154),
        text_low: Color32::from_rgb(142, 128, 116),
        accent: Color32::from_rgb(245, 158, 11),     // Amber #F59E0B
        accent_mint: Color32::from_rgb(52, 211, 153), // Emerald #34D399
        accent_violet: Color32::from_rgb(251, 146, 60), // Copper #FB923C
        accent_warn: Color32::from_rgb(244, 63, 94), // Coral #F43F5E
        bass_col: Color32::from_rgb(250, 204, 21),   // Brass #FACC15
        knob_track: Color32::from_rgb(48, 40, 34),
        knob_face_hi: Color32::from_rgb(46, 39, 33),
        knob_face_lo: Color32::from_rgb(28, 23, 20),
        knob_ring: Color32::from_rgb(80, 67, 56),
        grid_major: Color32::from_rgb(62, 52, 44),
        grid_minor: Color32::from_rgb(42, 35, 30),
        hud_bg: Color32::from_rgb(20, 17, 15),
        popup_bg: Color32::from_rgb(25, 21, 18),
    },
    // 3: Midnight (Tokyo Night)
    ThemePalette {
        id: "midnight",
        name: "Midnight",
        subtitle: "Tokyo Night electric",
        is_light: false,
        live_fx: LiveFxKind::None,
        bg_base: Color32::from_rgb(14, 17, 32),
        bg_surface: Color32::from_rgb(22, 26, 46),
        bg_elevated: Color32::from_rgb(31, 37, 62),
        hover_fill: Color32::from_rgb(40, 48, 78),
        active_fill: Color32::from_rgb(50, 60, 96),
        border: Color32::from_rgb(48, 57, 88),
        text_hi: Color32::from_rgb(214, 224, 255),
        text_mid: Color32::from_rgb(154, 165, 206),
        text_low: Color32::from_rgb(122, 134, 180),
        accent: Color32::from_rgb(122, 162, 247),    // Electric blue #7AA2F7
        accent_mint: Color32::from_rgb(115, 218, 202), // Aqua #73DACA
        accent_violet: Color32::from_rgb(187, 154, 247), // Iris #BB9AF7
        accent_warn: Color32::from_rgb(247, 118, 142), // Neon rose #F7768E
        bass_col: Color32::from_rgb(125, 207, 255),  // Cyan #7DCFFF
        knob_track: Color32::from_rgb(34, 41, 68),
        knob_face_hi: Color32::from_rgb(36, 44, 72),
        knob_face_lo: Color32::from_rgb(21, 25, 44),
        knob_ring: Color32::from_rgb(60, 72, 110),
        grid_major: Color32::from_rgb(48, 57, 88),
        grid_minor: Color32::from_rgb(31, 38, 62),
        hud_bg: Color32::from_rgb(14, 17, 32),
        popup_bg: Color32::from_rgb(19, 23, 40),
    },
    // 4: Frost (Daylight Minimal Studio)
    ThemePalette {
        id: "frost",
        name: "Frost",
        subtitle: "Clean daylight studio",
        is_light: true,
        live_fx: LiveFxKind::None,
        bg_base: Color32::from_rgb(236, 241, 248),
        bg_surface: Color32::from_rgb(252, 253, 255),
        bg_elevated: Color32::from_rgb(227, 234, 244),
        hover_fill: Color32::from_rgb(215, 224, 238),
        active_fill: Color32::from_rgb(202, 214, 232),
        border: Color32::from_rgb(201, 212, 228),
        text_hi: Color32::from_rgb(18, 24, 38),
        text_mid: Color32::from_rgb(68, 82, 108),
        text_low: Color32::from_rgb(90, 104, 128),
        accent: Color32::from_rgb(0, 88, 224),       // Deep Sapphire #0058E0 (WCAG AA >= 4.5 on light)
        accent_mint: Color32::from_rgb(13, 148, 136), // Deep teal #0D9488
        accent_violet: Color32::from_rgb(124, 58, 237), // Violet #7C3AED
        accent_warn: Color32::from_rgb(225, 29, 72), // Crimson #E11D48
        bass_col: Color32::from_rgb(2, 132, 199),    // Sky #0284C7
        knob_track: Color32::from_rgb(209, 219, 234),
        knob_face_hi: Color32::from_rgb(255, 255, 255),
        knob_face_lo: Color32::from_rgb(228, 234, 244),
        knob_ring: Color32::from_rgb(184, 198, 219),
        grid_major: Color32::from_rgb(204, 214, 228),
        grid_minor: Color32::from_rgb(228, 234, 242),
        hud_bg: Color32::from_rgb(255, 255, 255),
        popup_bg: Color32::from_rgb(250, 252, 255),
    },
    // 5: Christmas (Live FX — deep pine, crimson, gold + drifting snow)
    ThemePalette {
        id: "christmas",
        name: "Christmas",
        subtitle: "Pine, crimson & falling snow",
        is_light: false,
        live_fx: LiveFxKind::Christmas,
        bg_base: Color32::from_rgb(10, 22, 18),
        bg_surface: Color32::from_rgb(15, 31, 25),
        bg_elevated: Color32::from_rgb(23, 44, 36),
        hover_fill: Color32::from_rgb(31, 56, 46),
        active_fill: Color32::from_rgb(41, 70, 57),
        border: Color32::from_rgb(38, 66, 54),
        text_hi: Color32::from_rgb(250, 245, 236),
        text_mid: Color32::from_rgb(184, 200, 188),
        text_low: Color32::from_rgb(112, 136, 122),
        accent: Color32::from_rgb(245, 197, 94),      // Warm gold #F5C55E
        accent_mint: Color32::from_rgb(52, 211, 153), // Holly pine #34D399
        accent_violet: Color32::from_rgb(225, 65, 80), // Crimson #E14150
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(239, 98, 108),
        knob_track: Color32::from_rgb(26, 46, 38),
        knob_face_hi: Color32::from_rgb(28, 52, 42),
        knob_face_lo: Color32::from_rgb(16, 32, 26),
        knob_ring: Color32::from_rgb(56, 86, 70),
        grid_major: Color32::from_rgba_premultiplied(28, 42, 33, 98),
        grid_minor: Color32::from_rgba_premultiplied(9, 15, 12, 58),
        hud_bg: Color32::from_rgb(12, 26, 20),
        popup_bg: Color32::from_rgb(13, 28, 22),
    },
    // 6: Cyberpunk (Live FX — neon magenta/cyan/yellow + grid & scanlines)
    ThemePalette {
        id: "cyberpunk",
        name: "Cyberpunk",
        subtitle: "Neon grid & scanline shimmer",
        is_light: false,
        live_fx: LiveFxKind::Cyberpunk,
        bg_base: Color32::from_rgb(10, 8, 20),
        bg_surface: Color32::from_rgb(17, 13, 32),
        bg_elevated: Color32::from_rgb(28, 20, 48),
        hover_fill: Color32::from_rgb(39, 27, 66),
        active_fill: Color32::from_rgb(52, 34, 84),
        border: Color32::from_rgb(58, 34, 88),
        text_hi: Color32::from_rgb(245, 248, 255),
        text_mid: Color32::from_rgb(170, 168, 214),
        text_low: Color32::from_rgb(140, 130, 184),
        accent: Color32::from_rgb(0, 240, 255),       // Electric cyan #00F0FF
        accent_mint: Color32::from_rgb(252, 238, 9),  // Cyber yellow #FCEE09
        accent_violet: Color32::from_rgb(255, 42, 164), // Neon magenta #FF2AA4
        accent_warn: Color32::from_rgb(255, 72, 108),
        bass_col: Color32::from_rgb(255, 42, 164),
        knob_track: Color32::from_rgb(34, 24, 58),
        knob_face_hi: Color32::from_rgb(38, 26, 64),
        knob_face_lo: Color32::from_rgb(20, 14, 36),
        knob_ring: Color32::from_rgb(84, 48, 122),
        grid_major: Color32::from_rgba_premultiplied(43, 17, 53, 92),
        grid_minor: Color32::from_rgba_premultiplied(14, 7, 21, 56),
        hud_bg: Color32::from_rgb(13, 10, 26),
        popup_bg: Color32::from_rgb(15, 11, 28),
    },
    // 7: Aurora (Live FX — arctic slate + undulating northern light ribbons)
    ThemePalette {
        id: "aurora",
        name: "Aurora",
        subtitle: "Drifting northern light waves",
        is_light: false,
        live_fx: LiveFxKind::Aurora,
        bg_base: Color32::from_rgb(9, 16, 24),
        bg_surface: Color32::from_rgb(14, 24, 35),
        bg_elevated: Color32::from_rgb(22, 36, 52),
        hover_fill: Color32::from_rgb(30, 48, 68),
        active_fill: Color32::from_rgb(38, 60, 84),
        border: Color32::from_rgb(34, 56, 76),
        text_hi: Color32::from_rgb(232, 248, 250),
        text_mid: Color32::from_rgb(148, 182, 196),
        text_low: Color32::from_rgb(112, 144, 162),
        accent: Color32::from_rgb(45, 252, 196),      // Aurora mint #2DFCC4
        accent_mint: Color32::from_rgb(56, 189, 248), // Glacier cyan #38BDF8
        accent_violet: Color32::from_rgb(168, 85, 247), // Borealis violet #A855F7
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(52, 211, 153),
        knob_track: Color32::from_rgb(22, 38, 54),
        knob_face_hi: Color32::from_rgb(26, 44, 62),
        knob_face_lo: Color32::from_rgb(14, 26, 38),
        knob_ring: Color32::from_rgb(48, 76, 98),
        grid_major: Color32::from_rgba_premultiplied(19, 35, 40, 94),
        grid_minor: Color32::from_rgba_premultiplied(7, 13, 16, 56),
        hud_bg: Color32::from_rgb(10, 20, 30),
        popup_bg: Color32::from_rgb(12, 22, 33),
    },
    // 8: Synthwave (Live FX — twilight indigo + warm horizon sunset grid)
    ThemePalette {
        id: "synthwave",
        name: "Synthwave",
        subtitle: "Retro sunset horizon grid",
        is_light: false,
        live_fx: LiveFxKind::Synthwave,
        bg_base: Color32::from_rgb(18, 10, 28),
        bg_surface: Color32::from_rgb(26, 15, 40),
        bg_elevated: Color32::from_rgb(38, 22, 56),
        hover_fill: Color32::from_rgb(50, 30, 72),
        active_fill: Color32::from_rgb(64, 38, 90),
        border: Color32::from_rgb(68, 38, 86),
        text_hi: Color32::from_rgb(255, 242, 246),
        text_mid: Color32::from_rgb(198, 168, 206),
        text_low: Color32::from_rgb(154, 124, 170),
        accent: Color32::from_rgb(255, 118, 128),     // Sunset coral #FF7680
        accent_mint: Color32::from_rgb(255, 200, 87), // Golden dusk #FFC857
        accent_violet: Color32::from_rgb(192, 132, 252), // Lavender #C084FC
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(255, 159, 67),
        knob_track: Color32::from_rgb(42, 24, 60),
        knob_face_hi: Color32::from_rgb(48, 28, 68),
        knob_face_lo: Color32::from_rgb(26, 14, 38),
        knob_ring: Color32::from_rgb(92, 52, 110),
        grid_major: Color32::from_rgba_premultiplied(43, 22, 40, 92),
        grid_minor: Color32::from_rgba_premultiplied(15, 8, 19, 56),
        hud_bg: Color32::from_rgb(20, 12, 32),
        popup_bg: Color32::from_rgb(22, 13, 35),
    },
];

static ACTIVE_IDX: AtomicU8 = AtomicU8::new(0);
static LIVE_FX_ON: AtomicBool = AtomicBool::new(true);

pub fn set_live_fx_enabled(on: bool) {
    LIVE_FX_ON.store(on, Ordering::Relaxed);
}

#[inline(always)]
pub fn live_fx_enabled() -> bool {
    LIVE_FX_ON.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn surface_canvas() -> Color32 {
    let t = current();
    if is_live(t) && live_fx_enabled() {
        with_alpha(t.bg_surface, 204)
    } else {
        t.bg_surface
    }
}

pub fn index_for_id(id: &str) -> usize {
    let needle = id.trim().to_ascii_lowercase();
    THEMES
        .iter()
        .position(|t| t.id == needle)
        .unwrap_or(0)
}

pub fn set_active(id: &str) -> &'static ThemePalette {
    let idx = index_for_id(id);
    ACTIVE_IDX.store(idx as u8, Ordering::Relaxed);
    &THEMES[idx]
}

#[inline(always)]
pub fn current() -> &'static ThemePalette {
    let idx = (ACTIVE_IDX.load(Ordering::Relaxed) as usize).min(THEMES.len() - 1);
    &THEMES[idx]
}

#[inline(always)]
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

#[inline(always)] pub fn bg_base() -> Color32 { current().bg_base }
#[inline(always)] pub fn bg_surface() -> Color32 { current().bg_surface }
#[inline(always)] pub fn bg_elevated() -> Color32 { current().bg_elevated }
#[inline(always)] pub fn border() -> Color32 { current().border }
#[inline(always)] pub fn text_hi() -> Color32 { current().text_hi }
#[inline(always)] pub fn text_mid() -> Color32 { current().text_mid }
#[inline(always)] pub fn text_low() -> Color32 { current().text_low }
#[inline(always)] pub fn accent() -> Color32 { current().accent }
#[inline(always)] pub fn accent_mint() -> Color32 { current().accent_mint }
#[inline(always)] pub fn accent_violet() -> Color32 { current().accent_violet }
#[inline(always)] pub fn accent_warn() -> Color32 { current().accent_warn }
#[inline(always)] pub fn bass_col() -> Color32 { current().bass_col }
#[inline(always)] pub fn knob_track() -> Color32 { current().knob_track }
#[inline(always)] pub fn knob_face_hi() -> Color32 { current().knob_face_hi }
#[inline(always)] pub fn knob_face_lo() -> Color32 { current().knob_face_lo }
#[inline(always)] pub fn knob_ring() -> Color32 { current().knob_ring }
#[inline(always)] pub fn grid_major() -> Color32 { current().grid_major }
#[inline(always)] pub fn grid_minor() -> Color32 { current().grid_minor }
#[inline(always)] pub fn hud_bg() -> Color32 { current().hud_bg }
#[inline(always)]
pub fn is_live(t: &ThemePalette) -> bool {
    t.live_fx != LiveFxKind::None
}

#[inline(always)] pub fn popup_bg() -> Color32 { current().popup_bg }

pub fn apply_to_ctx(ctx: &egui::Context, id: &str) {
    let t = set_active(id);
    let mut visuals = if t.is_light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = t.bg_base;
    visuals.window_fill = t.bg_surface;
    visuals.override_text_color = Some(t.text_hi);
    visuals.widgets.inactive.bg_fill = t.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = t.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, t.border);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);
    visuals.widgets.hovered.bg_fill = t.hover_fill;
    visuals.widgets.hovered.weak_bg_fill = t.hover_fill;
    visuals.widgets.active.bg_fill = t.active_fill;
    visuals.widgets.active.weak_bg_fill = t.active_fill;
    visuals.selection.bg_fill = with_alpha(t.accent, if t.is_light { 42 } else { 58 });
    visuals.selection.stroke = Stroke::new(1.5_f32, t.accent);
    ctx.set_visuals(visuals);
}
