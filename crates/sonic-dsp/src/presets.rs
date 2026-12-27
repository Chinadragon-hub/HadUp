use crate::biquad::FilterKind;
use crate::enhancer::{DEFAULT_EQ_FREQS, HadUpParams};

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub params: HadUpParams,
}

/// The 3 requested HadUp starter presets: Normal, Gaming, Music.
/// Tuned cleanly from psychoacoustics & REA reference values from FxSound v1.2.16.0.
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        // 1. Normal: faithful transparent reference — zero reverb, zero phase smear, flat EQ.
        Preset {
            id: "normal".into(),
            name: "Normal".into(),
            subtitle: "Faithful transparent audio".into(),
            params: HadUpParams {
                enabled: true,
                clarity: 0.06,
                ambience: 0.0,
                surround: 0.0,
                dynamic_boost: 0.0,
                bass_boost: 0.06,
                eq_enabled: true,
                eq_freqs: DEFAULT_EQ_FREQS,
                eq_gains_db: [0.0; 10],
                eq_kinds: [FilterKind::Peak; 10],
                filter_q: 1.0,
                eq_qs: [1.0; 10],
                volume_leveling: 0.0,
                crossfeed: 0.0,
                loudness_match: false,
                balance: 0.0,
                master_gain_db: 0.0,
            },
        },
        // 2. Gaming: clean FPS positional clarity without shrillness, mud, or reverb smear.
        Preset {
            id: "gaming".into(),
            name: "Gaming".into(),
            subtitle: "Clean footsteps & Imaging".into(),
            params: HadUpParams {
                enabled: true,
                clarity: 0.24,
                ambience: 0.0,
                surround: 0.14,
                dynamic_boost: 0.28,
                bass_boost: 0.05,
                eq_enabled: true,
                eq_freqs: DEFAULT_EQ_FREQS,
                eq_gains_db: [-1.5, -1.0, 0.5, 1.0, 1.0, 1.5, 2.0, 1.5, 0.5, 0.0],
                eq_kinds: [FilterKind::Peak; 10],
                filter_q: 1.0,
                eq_qs: [1.0; 10],
                volume_leveling: 0.0,
                crossfeed: 0.08,
                loudness_match: false,
                balance: 0.0,
                master_gain_db: 0.0,
            },
        },
        // 3. Music: subtle mastering-grade polish — preserves the original mix, zero reverb wash.
        Preset {
            id: "music".into(),
            name: "Music".into(),
            subtitle: "Subtle hi-fi warmth & air".into(),
            params: HadUpParams {
                enabled: true,
                clarity: 0.14,
                ambience: 0.0,
                surround: 0.10,
                dynamic_boost: 0.05,
                bass_boost: 0.18,
                eq_enabled: true,
                eq_freqs: DEFAULT_EQ_FREQS,
                eq_gains_db: [1.5, 1.0, 0.0, -0.3, 0.0, 0.3, 0.8, 1.0, 1.2, 1.0],
                eq_kinds: [FilterKind::Peak; 10],
                filter_q: 0.95,
                eq_qs: [0.95; 10],
                volume_leveling: 0.0,
                crossfeed: 0.0,
                loudness_match: false,
                balance: 0.0,
                master_gain_db: 0.0,
            },
        },
    ]
}
