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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnobStyle {
    /// Clean FabFilter / Linear glowing progress arc.
    CleanArc,
    /// Machined hardware dial with 11 radial ticks & crisp pointer needle (Braun / Retro Rack / Kanagawa).
    TickedHardware,
    /// Solid matte industrial cap with recessed dot indicator (Teenage Engineering OP-1).
    IndustrialDot,
    /// Dual-halo luminous ring (Night City / Bloom Glass / Outrun 84).
    GlowRing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterStyle {
    /// Sleek modern vertical gradient bar.
    SmoothBar,
    /// Classic stacked LED segment blocks (green/accent -> amber -> red).
    SegmentedLed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqStyle {
    /// Glowing single composite curve.
    MonoGlow,
    /// FabFilter Pro-Q 4 style: each of the 10 EQ bands renders in its own distinct color!
    PerBandColor,
    /// Crisp OP-1 / Braun hardware LCD scope (dark recessed display glass + bright trace).
    LcdScope,
    /// Retro Hi-Fi spectrum bar columns under glowing curve.
    RetroBars,
}

#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub is_light: bool,
    pub live_fx: LiveFxKind,
    // Structural design personality (makes each theme feel like a different machine!)
    pub corner_card: u8,
    pub corner_btn: u8,
    pub card_border_w: f32,
    pub knob_style: KnobStyle,
    pub meter_style: MeterStyle,
    pub eq_style: EqStyle,
    pub use_mono_readouts: bool,
    pub eq_bg_override: Option<Color32>,
    pub eq_text_override: Option<Color32>,
    pub eq_border_override: Option<Color32>,
    // Palette tokens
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

/// 9 iconic, structurally distinct audio-machine themes (IDs preserved for config/CLI compatibility):
/// 5 Static: Pro-Q Studio, Catppuccin Comfy, Braun Hi-Fi, Kanagawa Wave, TE-Field (OP-1 Daylight).
/// 4 Live FX: Alpine Cabin, Night City, Bloom Glass, Outrun 84.
pub const THEMES: [ThemePalette; 9] = [
    // 0: obsidian -> Pro-Q Studio (FabFilter Pro-Q 4: matte carbon, 10-color per-band EQ)
    ThemePalette {
        id: "obsidian",
        name: "Pro-Q Studio",
        subtitle: "10-color EQ · carbon matte",
        is_light: false,
        live_fx: LiveFxKind::None,
        corner_card: 10,
        corner_btn: 6,
        card_border_w: 1.0,
        knob_style: KnobStyle::CleanArc,
        meter_style: MeterStyle::SmoothBar,
        eq_style: EqStyle::PerBandColor,
        use_mono_readouts: false,
        eq_bg_override: Some(Color32::from_rgb(10, 12, 16)),
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(13, 15, 20),
        bg_surface: Color32::from_rgb(18, 21, 29),
        bg_elevated: Color32::from_rgb(25, 30, 42),
        hover_fill: Color32::from_rgb(33, 40, 56),
        active_fill: Color32::from_rgb(41, 50, 70),
        border: Color32::from_rgb(36, 44, 60),
        text_hi: Color32::from_rgb(242, 246, 252),
        text_mid: Color32::from_rgb(154, 168, 194),
        text_low: Color32::from_rgb(122, 136, 162),
        accent: Color32::from_rgb(0, 224, 255),
        accent_mint: Color32::from_rgb(52, 245, 198),
        accent_violet: Color32::from_rgb(162, 118, 255),
        accent_warn: Color32::from_rgb(255, 92, 122),
        bass_col: Color32::from_rgb(56, 189, 248),
        knob_track: Color32::from_rgb(31, 38, 52),
        knob_face_hi: Color32::from_rgb(31, 38, 54),
        knob_face_lo: Color32::from_rgb(19, 23, 33),
        knob_ring: Color32::from_rgb(50, 62, 84),
        grid_major: Color32::from_rgba_premultiplied(30, 35, 45, 92),
        grid_minor: Color32::from_rgba_premultiplied(9, 11, 15, 52),
        hud_bg: Color32::from_rgb(12, 16, 24),
        popup_bg: Color32::from_rgb(15, 19, 28),
    },
    // 1: catppuccin -> Catppuccin Comfy (Spicetify Comfy: borderless 16px floating velvet cards)
    ThemePalette {
        id: "catppuccin",
        name: "Catppuccin Comfy",
        subtitle: "Borderless Mocha · pill UI",
        is_light: false,
        live_fx: LiveFxKind::None,
        corner_card: 16,
        corner_btn: 12,
        card_border_w: 0.0,
        knob_style: KnobStyle::CleanArc,
        meter_style: MeterStyle::SmoothBar,
        eq_style: EqStyle::MonoGlow,
        use_mono_readouts: false,
        eq_bg_override: None,
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(24, 24, 37),       // Mantle #181825
        bg_surface: Color32::from_rgb(34, 34, 52),    // Soft lifted Base
        bg_elevated: Color32::from_rgb(49, 50, 68),   // Surface0 #313244
        hover_fill: Color32::from_rgb(59, 61, 82),
        active_fill: Color32::from_rgb(69, 71, 90),   // Surface1 #45475A
        border: Color32::from_rgb(58, 60, 82),
        text_hi: Color32::from_rgb(205, 214, 244),    // Text #CDD6F4
        text_mid: Color32::from_rgb(166, 173, 200),   // Subtext0 #A6ADC8
        text_low: Color32::from_rgb(127, 132, 156),   // Overlay1 #7F849C
        accent: Color32::from_rgb(203, 166, 247),     // Mauve #CBA6F7
        accent_mint: Color32::from_rgb(148, 226, 213),// Teal #94E2D5
        accent_violet: Color32::from_rgb(245, 194, 231), // Pink #F5C2E7
        accent_warn: Color32::from_rgb(243, 139, 168),// Red #F38BA8
        bass_col: Color32::from_rgb(250, 179, 135),   // Peach #FAB387
        knob_track: Color32::from_rgb(49, 50, 68),
        knob_face_hi: Color32::from_rgb(58, 60, 82),
        knob_face_lo: Color32::from_rgb(40, 40, 60),
        knob_ring: Color32::from_rgb(88, 91, 112),
        grid_major: Color32::from_rgb(69, 71, 90),
        grid_minor: Color32::from_rgb(48, 49, 70),
        hud_bg: Color32::from_rgb(24, 24, 37),
        popup_bg: Color32::from_rgb(28, 28, 44),
    },
    // 2: analog -> Braun Hi-Fi (Gruvbox walnut rack, 4px bezels, 11-tick knobs, LED meters, mono)
    ThemePalette {
        id: "analog",
        name: "Braun Hi-Fi",
        subtitle: "Walnut rack · LED · ticked dials",
        is_light: false,
        live_fx: LiveFxKind::None,
        corner_card: 4,
        corner_btn: 3,
        card_border_w: 1.4,
        knob_style: KnobStyle::TickedHardware,
        meter_style: MeterStyle::SegmentedLed,
        eq_style: EqStyle::RetroBars,
        use_mono_readouts: true,
        eq_bg_override: Some(Color32::from_rgb(18, 18, 16)),
        eq_text_override: Some(Color32::from_rgb(184, 174, 146)),
        eq_border_override: Some(Color32::from_rgb(80, 73, 62)),
        bg_base: Color32::from_rgb(29, 32, 33),       // Gruvbox bg0_h #1D2021
        bg_surface: Color32::from_rgb(40, 40, 40),    // Gruvbox bg0 #282828
        bg_elevated: Color32::from_rgb(56, 52, 46),   // Warm bezel
        hover_fill: Color32::from_rgb(68, 62, 54),
        active_fill: Color32::from_rgb(80, 73, 64),
        border: Color32::from_rgb(76, 68, 56),
        text_hi: Color32::from_rgb(235, 219, 178),    // Gruvbox fg #EBDBB2
        text_mid: Color32::from_rgb(189, 174, 147),   // #BDAE93
        text_low: Color32::from_rgb(154, 142, 122),
        accent: Color32::from_rgb(254, 128, 25),      // Gruvbox Orange #FE8019
        accent_mint: Color32::from_rgb(184, 187, 38), // Gruvbox Green #B8BB26
        accent_violet: Color32::from_rgb(250, 189, 47), // Gruvbox Yellow #FABD2F
        accent_warn: Color32::from_rgb(251, 73, 52),  // Gruvbox Red #FB4934
        bass_col: Color32::from_rgb(250, 189, 47),
        knob_track: Color32::from_rgb(56, 51, 44),
        knob_face_hi: Color32::from_rgb(62, 56, 48),
        knob_face_lo: Color32::from_rgb(30, 28, 24),
        knob_ring: Color32::from_rgb(104, 92, 74),
        grid_major: Color32::from_rgb(68, 62, 52),
        grid_minor: Color32::from_rgb(44, 40, 34),
        hud_bg: Color32::from_rgb(24, 24, 22),
        popup_bg: Color32::from_rgb(32, 30, 28),
    },
    // 3: midnight -> Kanagawa Wave (Japanese woodblock sumi-ink, wave-blue, sakura, ticked dials)
    ThemePalette {
        id: "midnight",
        name: "Kanagawa Wave",
        subtitle: "Sumi-ink · woodblock EQ",
        is_light: false,
        live_fx: LiveFxKind::None,
        corner_card: 10,
        corner_btn: 7,
        card_border_w: 1.0,
        knob_style: KnobStyle::TickedHardware,
        meter_style: MeterStyle::SmoothBar,
        eq_style: EqStyle::PerBandColor,
        use_mono_readouts: false,
        eq_bg_override: Some(Color32::from_rgb(20, 20, 27)),
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(22, 22, 29),       // sumiInk0 #16161D
        bg_surface: Color32::from_rgb(31, 31, 40),    // sumiInk1 #1F1F28
        bg_elevated: Color32::from_rgb(42, 42, 55),   // sumiInk2 #2A2A37
        hover_fill: Color32::from_rgb(54, 54, 70),
        active_fill: Color32::from_rgb(64, 64, 84),
        border: Color32::from_rgb(56, 56, 76),
        text_hi: Color32::from_rgb(220, 215, 186),    // fujiWhite #DCD7BA
        text_mid: Color32::from_rgb(176, 174, 152),
        text_low: Color32::from_rgb(138, 138, 156),
        accent: Color32::from_rgb(127, 180, 202),     // waveBlue1 #7FB4CA
        accent_mint: Color32::from_rgb(152, 187, 108),// springGreen #98BB6C
        accent_violet: Color32::from_rgb(228, 104, 118), // samuraiRed/Sakura #E46876
        accent_warn: Color32::from_rgb(232, 36, 36),
        bass_col: Color32::from_rgb(230, 195, 132),   // carpYellow #E6C384
        knob_track: Color32::from_rgb(42, 42, 55),
        knob_face_hi: Color32::from_rgb(48, 48, 64),
        knob_face_lo: Color32::from_rgb(24, 24, 32),
        knob_ring: Color32::from_rgb(84, 84, 112),
        grid_major: Color32::from_rgb(56, 58, 78),
        grid_minor: Color32::from_rgb(34, 34, 48),
        hud_bg: Color32::from_rgb(22, 22, 29),
        popup_bg: Color32::from_rgb(26, 26, 36),
    },
    // 4: frost -> TE-Field (Teenage Engineering OP-1! Putty chassis, #FF5500, black LCD screen, 3px!)
    ThemePalette {
        id: "frost",
        name: "TE-Field",
        subtitle: "OP-1 putty · LCD · safety orange",
        is_light: true,
        live_fx: LiveFxKind::None,
        corner_card: 3,
        corner_btn: 2,
        card_border_w: 1.4,
        knob_style: KnobStyle::IndustrialDot,
        meter_style: MeterStyle::SegmentedLed,
        eq_style: EqStyle::LcdScope,
        use_mono_readouts: true,
        eq_bg_override: Some(Color32::from_rgb(17, 19, 22)),       // Pure matte black OP-1 LCD!
        eq_text_override: Some(Color32::from_rgb(164, 168, 172)),  // Crisp LCD ticks
        eq_border_override: Some(Color32::from_rgb(28, 30, 34)),   // Recessed dark bezel
        bg_base: Color32::from_rgb(232, 228, 220),    // Warm anodized putty #E8E4DC
        bg_surface: Color32::from_rgb(244, 241, 235), // Molded deck off-white #F4F1EB
        bg_elevated: Color32::from_rgb(218, 213, 203),
        hover_fill: Color32::from_rgb(206, 200, 189),
        active_fill: Color32::from_rgb(192, 186, 174),
        border: Color32::from_rgb(184, 178, 166),
        text_hi: Color32::from_rgb(22, 22, 24),       // Stark industrial ink
        text_mid: Color32::from_rgb(72, 70, 66),
        text_low: Color32::from_rgb(104, 100, 94),
        accent: Color32::from_rgb(216, 68, 0),        // Safety Orange (AA-tuned on light) #D84400
        accent_mint: Color32::from_rgb(0, 140, 108),  // Field teal
        accent_violet: Color32::from_rgb(36, 96, 220),// OP-1 cobalt
        accent_warn: Color32::from_rgb(212, 32, 48),
        bass_col: Color32::from_rgb(214, 152, 0),     // OP-1 ochre
        knob_track: Color32::from_rgb(196, 190, 178),
        knob_face_hi: Color32::from_rgb(252, 250, 246),
        knob_face_lo: Color32::from_rgb(228, 224, 216),
        knob_ring: Color32::from_rgb(138, 132, 122),
        grid_major: Color32::from_rgba_premultiplied(28, 30, 32, 110),
        grid_minor: Color32::from_rgba_premultiplied(16, 18, 20, 68),
        hud_bg: Color32::from_rgb(22, 24, 28),
        popup_bg: Color32::from_rgb(246, 243, 238),
    },
    // 5: christmas -> Alpine Cabin (Live FX: evergreen, brass ticks, LED meters, retro bars, snow)
    ThemePalette {
        id: "christmas",
        name: "Alpine Cabin",
        subtitle: "Evergreen · fairy LED · snow",
        is_light: false,
        live_fx: LiveFxKind::Christmas,
        corner_card: 10,
        corner_btn: 7,
        card_border_w: 1.0,
        knob_style: KnobStyle::TickedHardware,
        meter_style: MeterStyle::SegmentedLed,
        eq_style: EqStyle::RetroBars,
        use_mono_readouts: false,
        eq_bg_override: None,
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(10, 22, 17),
        bg_surface: Color32::from_rgb(15, 31, 24),
        bg_elevated: Color32::from_rgb(23, 45, 35),
        hover_fill: Color32::from_rgb(31, 58, 46),
        active_fill: Color32::from_rgb(41, 72, 57),
        border: Color32::from_rgb(38, 66, 54),
        text_hi: Color32::from_rgb(252, 246, 234),
        text_mid: Color32::from_rgb(186, 202, 188),
        text_low: Color32::from_rgb(122, 146, 132),
        accent: Color32::from_rgb(246, 200, 95),      // Warm brass gold
        accent_mint: Color32::from_rgb(52, 211, 153), // Holly green
        accent_violet: Color32::from_rgb(230, 57, 70),// Berry crimson
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(239, 98, 108),
        knob_track: Color32::from_rgb(26, 46, 38),
        knob_face_hi: Color32::from_rgb(28, 52, 42),
        knob_face_lo: Color32::from_rgb(16, 32, 26),
        knob_ring: Color32::from_rgb(64, 98, 78),
        grid_major: Color32::from_rgba_premultiplied(28, 42, 33, 98),
        grid_minor: Color32::from_rgba_premultiplied(9, 15, 12, 58),
        hud_bg: Color32::from_rgb(12, 26, 20),
        popup_bg: Color32::from_rgb(13, 28, 22),
    },
    // 6: cyberpunk -> Night City (Live FX: sharp 4px HUD, neon per-band EQ, glow-ring knobs, mono)
    ThemePalette {
        id: "cyberpunk",
        name: "Night City",
        subtitle: "Neon HUD · glow rings · scanline",
        is_light: false,
        live_fx: LiveFxKind::Cyberpunk,
        corner_card: 4,
        corner_btn: 2,
        card_border_w: 1.2,
        knob_style: KnobStyle::GlowRing,
        meter_style: MeterStyle::SegmentedLed,
        eq_style: EqStyle::PerBandColor,
        use_mono_readouts: true,
        eq_bg_override: None,
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(9, 6, 20),
        bg_surface: Color32::from_rgb(16, 11, 32),
        bg_elevated: Color32::from_rgb(28, 18, 50),
        hover_fill: Color32::from_rgb(40, 26, 68),
        active_fill: Color32::from_rgb(54, 34, 88),
        border: Color32::from_rgb(68, 36, 108),
        text_hi: Color32::from_rgb(245, 248, 255),
        text_mid: Color32::from_rgb(176, 174, 220),
        text_low: Color32::from_rgb(140, 130, 184),
        accent: Color32::from_rgb(0, 240, 255),       // Electric cyan
        accent_mint: Color32::from_rgb(252, 238, 9),  // Cyber yellow
        accent_violet: Color32::from_rgb(255, 42, 164), // Neon magenta
        accent_warn: Color32::from_rgb(255, 68, 104),
        bass_col: Color32::from_rgb(255, 42, 164),
        knob_track: Color32::from_rgb(34, 24, 58),
        knob_face_hi: Color32::from_rgb(40, 28, 68),
        knob_face_lo: Color32::from_rgb(18, 12, 34),
        knob_ring: Color32::from_rgb(96, 52, 138),
        grid_major: Color32::from_rgba_premultiplied(43, 17, 53, 92),
        grid_minor: Color32::from_rgba_premultiplied(14, 7, 21, 56),
        hud_bg: Color32::from_rgb(12, 8, 26),
        popup_bg: Color32::from_rgb(15, 10, 28),
    },
    // 7: aurora -> Bloom Glass (Spicetify Bloom x StarryNight: borderless 16px frosted floating UI)
    ThemePalette {
        id: "aurora",
        name: "Bloom Glass",
        subtitle: "Borderless glass · aurora glow",
        is_light: false,
        live_fx: LiveFxKind::Aurora,
        corner_card: 16,
        corner_btn: 12,
        card_border_w: 0.0,
        knob_style: KnobStyle::GlowRing,
        meter_style: MeterStyle::SmoothBar,
        eq_style: EqStyle::MonoGlow,
        use_mono_readouts: false,
        eq_bg_override: None,
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(8, 15, 24),
        bg_surface: Color32::from_rgb(15, 26, 38),
        bg_elevated: Color32::from_rgb(24, 40, 58),
        hover_fill: Color32::from_rgb(32, 52, 74),
        active_fill: Color32::from_rgb(42, 64, 90),
        border: Color32::from_rgb(40, 66, 88),
        text_hi: Color32::from_rgb(234, 249, 252),
        text_mid: Color32::from_rgb(154, 188, 204),
        text_low: Color32::from_rgb(112, 144, 162),
        accent: Color32::from_rgb(45, 252, 196),      // Borealis mint
        accent_mint: Color32::from_rgb(56, 189, 248), // Glacier cyan
        accent_violet: Color32::from_rgb(168, 85, 247), // Aurora violet
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(52, 211, 153),
        knob_track: Color32::from_rgb(22, 38, 54),
        knob_face_hi: Color32::from_rgb(26, 46, 66),
        knob_face_lo: Color32::from_rgb(14, 24, 36),
        knob_ring: Color32::from_rgb(52, 84, 108),
        grid_major: Color32::from_rgba_premultiplied(19, 35, 40, 94),
        grid_minor: Color32::from_rgba_premultiplied(7, 13, 16, 56),
        hud_bg: Color32::from_rgb(10, 20, 30),
        popup_bg: Color32::from_rgb(12, 23, 35),
    },
    // 8: synthwave -> Outrun 84 (Live FX: sunset bars, glow rings, LED meters, mono horizon)
    ThemePalette {
        id: "synthwave",
        name: "Outrun 84",
        subtitle: "Sunset bars · LED · horizon grid",
        is_light: false,
        live_fx: LiveFxKind::Synthwave,
        corner_card: 6,
        corner_btn: 4,
        card_border_w: 1.1,
        knob_style: KnobStyle::GlowRing,
        meter_style: MeterStyle::SegmentedLed,
        eq_style: EqStyle::RetroBars,
        use_mono_readouts: true,
        eq_bg_override: None,
        eq_text_override: None,
        eq_border_override: None,
        bg_base: Color32::from_rgb(20, 9, 32),
        bg_surface: Color32::from_rgb(29, 14, 44),
        bg_elevated: Color32::from_rgb(44, 22, 64),
        hover_fill: Color32::from_rgb(56, 28, 80),
        active_fill: Color32::from_rgb(68, 36, 98),
        border: Color32::from_rgb(76, 40, 98),
        text_hi: Color32::from_rgb(255, 244, 248),
        text_mid: Color32::from_rgb(206, 174, 214),
        text_low: Color32::from_rgb(154, 124, 170),
        accent: Color32::from_rgb(255, 107, 139),     // Sunset coral
        accent_mint: Color32::from_rgb(255, 200, 87), // Golden dusk
        accent_violet: Color32::from_rgb(192, 132, 252), // Neon lavender
        accent_warn: Color32::from_rgb(251, 113, 133),
        bass_col: Color32::from_rgb(255, 159, 67),
        knob_track: Color32::from_rgb(42, 24, 60),
        knob_face_hi: Color32::from_rgb(52, 28, 74),
        knob_face_lo: Color32::from_rgb(24, 12, 36),
        knob_ring: Color32::from_rgb(98, 54, 120),
        grid_major: Color32::from_rgba_premultiplied(43, 22, 40, 92),
        grid_minor: Color32::from_rgba_premultiplied(15, 8, 19, 56),
        hud_bg: Color32::from_rgb(20, 12, 32),
        popup_bg: Color32::from_rgb(24, 13, 38),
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
        with_alpha(t.bg_surface, if t.card_border_w == 0.0 { 184 } else { 206 })
    } else {
        t.bg_surface
    }
}

#[inline(always)]
pub fn eq_canvas_bg() -> Color32 {
    let t = current();
    if let Some(ov) = t.eq_bg_override {
        ov
    } else {
        surface_canvas()
    }
}

#[inline(always)]
pub fn eq_text_low() -> Color32 {
    current().eq_text_override.unwrap_or_else(text_low)
}

#[inline(always)]
pub fn eq_border() -> Color32 {
    current().eq_border_override.unwrap_or_else(border)
}

/// Curated 10-band per-band color palette for `EqStyle::PerBandColor` (Pro-Q 4 / Night City / Kanagawa).
pub fn band_color(idx: usize) -> Color32 {
    let t = current();
    match t.id {
        "cyberpunk" => {
            const C: [Color32; 10] = [
                Color32::from_rgb(255, 42, 164),
                Color32::from_rgb(255, 76, 120),
                Color32::from_rgb(255, 164, 52),
                Color32::from_rgb(252, 238, 9),
                Color32::from_rgb(132, 250, 96),
                Color32::from_rgb(0, 255, 198),
                Color32::from_rgb(0, 240, 255),
                Color32::from_rgb(76, 164, 255),
                Color32::from_rgb(168, 92, 255),
                Color32::from_rgb(228, 72, 248),
            ];
            C[idx % 10]
        }
        "midnight" => {
            const K: [Color32; 10] = [
                Color32::from_rgb(228, 104, 118),
                Color32::from_rgb(255, 158, 100),
                Color32::from_rgb(230, 195, 132),
                Color32::from_rgb(152, 187, 108),
                Color32::from_rgb(122, 168, 159),
                Color32::from_rgb(127, 180, 202),
                Color32::from_rgb(126, 156, 216),
                Color32::from_rgb(149, 127, 184),
                Color32::from_rgb(210, 126, 153),
                Color32::from_rgb(220, 215, 186),
            ];
            K[idx % 10]
        }
        _ => {
            const P: [Color32; 10] = [
                Color32::from_rgb(255, 92, 112),
                Color32::from_rgb(255, 146, 72),
                Color32::from_rgb(250, 204, 72),
                Color32::from_rgb(138, 224, 96),
                Color32::from_rgb(45, 242, 196),
                Color32::from_rgb(0, 224, 255),
                Color32::from_rgb(68, 164, 255),
                Color32::from_rgb(139, 108, 255),
                Color32::from_rgb(212, 92, 246),
                Color32::from_rgb(255, 112, 196),
            ];
            P[idx % 10]
        }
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

#[inline(always)]
pub fn is_live(t: &ThemePalette) -> bool {
    t.live_fx != LiveFxKind::None
}

#[inline(always)]
pub fn card_stroke() -> Stroke {
    let t = current();
    if t.card_border_w <= 0.01 {
        Stroke::NONE
    } else {
        Stroke::new(t.card_border_w, t.border)
    }
}

#[inline(always)]
pub fn corner_card() -> CornerRadius {
    CornerRadius::same(current().corner_card)
}

#[inline(always)]
pub fn corner_btn() -> CornerRadius {
    CornerRadius::same(current().corner_btn)
}

#[inline(always)]
pub fn readout_font(size: f32) -> egui::FontId {
    if current().use_mono_readouts {
        egui::FontId::monospace(size)
    } else {
        egui::FontId::proportional(size)
    }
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
    visuals.widgets.inactive.bg_stroke = if t.card_border_w <= 0.01 {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, t.border)
    };
    visuals.widgets.inactive.corner_radius = CornerRadius::same(t.corner_btn);
    visuals.widgets.hovered.bg_fill = t.hover_fill;
    visuals.widgets.hovered.weak_bg_fill = t.hover_fill;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(t.corner_btn);
    visuals.widgets.active.bg_fill = t.active_fill;
    visuals.widgets.active.weak_bg_fill = t.active_fill;
    visuals.widgets.active.corner_radius = CornerRadius::same(t.corner_btn);
    visuals.selection.bg_fill = with_alpha(t.accent, if t.is_light { 42 } else { 58 });
    visuals.selection.stroke = Stroke::new(1.5_f32, t.accent);
    ctx.set_visuals(visuals);
}
