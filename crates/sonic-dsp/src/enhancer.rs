use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use crate::biquad::{fast_tanh, flush_denormal_fast, sanitize_sample, DcBlocker, FilterKind, KWeighting, StereoBiquad, StereoSvf};
use crate::dynamics::{DynamicProcessor, SoftLimiter};
use crate::reverb::AmbienceReverb;

pub const NUM_EQ_BANDS: usize = 10;

/// Exact 10-band center frequencies verified from FxSound .fac v9 presets.
pub const DEFAULT_EQ_FREQS: [f32; NUM_EQ_BANDS] = [
    62.5, 128.75, 238.311, 444.0, 805.0, 1360.79, 2519.84, 4400.12, 7930.48, 12570.0,
];

/// Full DSP parameter snapshot.
/// All effect intensities use `0.0..=1.0` (0–100% UI scale); EQ gains are `-12.0..=+12.0` dB.
#[derive(Clone, Debug, PartialEq)]
pub struct HadUpParams {
    pub enabled: bool,
    pub clarity: f32,         // FxSound Main 0: Fidelity / high-end exciter & air
    pub ambience: f32,        // FxSound Main 1: Subtle room depth
    pub surround: f32,        // FxSound Main 3: Mid/Side stereo widening
    pub dynamic_boost: f32,   // FxSound Main 4: Adaptive RMS loudness / punch
    pub bass_boost: f32,      // FxSound Main 5: Low shelf + warm even-harmonic sub punch
    pub eq_enabled: bool,
    pub eq_freqs: [f32; NUM_EQ_BANDS],
    pub eq_gains_db: [f32; NUM_EQ_BANDS],
    pub eq_kinds: [FilterKind; NUM_EQ_BANDS],
    pub filter_q: f32,
    pub eq_qs: [f32; NUM_EQ_BANDS],
    pub volume_leveling: f32, // 0.0..=1.0 slow AGC
    pub crossfeed: f32,       // 0.0..=1.0 subtle binaural headphone crossfeed (AirPods Pro tuned)
    pub loudness_match: bool, // K-weighted loudness-matched A/B reference comparison
    pub balance: f32,         // -1.0 (L) .. +1.0 (R)
    pub master_gain_db: f32,  // -18.0..=+12.0 dB
}

impl Default for HadUpParams {
    fn default() -> Self {
        Self {
            enabled: true,
            clarity: 0.0,
            ambience: 0.0,
            surround: 0.0,
            dynamic_boost: 0.0,
            bass_boost: 0.0,
            eq_enabled: true,
            eq_freqs: DEFAULT_EQ_FREQS,
            eq_gains_db: [0.0; NUM_EQ_BANDS],
            eq_kinds: [FilterKind::Peak; NUM_EQ_BANDS],
            filter_q: 1.0,
            eq_qs: [1.0; NUM_EQ_BANDS],
            volume_leveling: 0.0,
            crossfeed: 0.0,
            loudness_match: false,
            balance: 0.0,
            master_gain_db: 0.0,
        }
    }
}

/// Wait-free, lock-free UI -> Audio parameter bridge (zero mutexes, zero allocations).
pub struct AtomicParams {
    enabled: AtomicBool,
    eq_enabled: AtomicBool,
    loudness_match: AtomicBool,
    clarity: AtomicU32,
    ambience: AtomicU32,
    surround: AtomicU32,
    dynamic_boost: AtomicU32,
    bass_boost: AtomicU32,
    eq_freqs: [AtomicU32; NUM_EQ_BANDS],
    eq_gains_db: [AtomicU32; NUM_EQ_BANDS],
    eq_kinds: [AtomicU8; NUM_EQ_BANDS],
    filter_q: AtomicU32,
    eq_qs: [AtomicU32; NUM_EQ_BANDS],
    volume_leveling: AtomicU32,
    crossfeed: AtomicU32,
    balance: AtomicU32,
    master_gain_db: AtomicU32,
    version: AtomicU32,
    // Audio -> UI telemetry (lock-free peak meters, gain reduction & A/B loudness match gain)
    in_peak_l: AtomicU32,
    in_peak_r: AtomicU32,
    out_peak_l: AtomicU32,
    out_peak_r: AtomicU32,
    limiter_gr: AtomicU32,
    match_gain_db: AtomicU32,
}

#[inline(always)]
fn clamp_finite(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { fallback }
}

#[inline(always)]
fn store_f32(a: &AtomicU32, v: f32) {
    a.store(sanitize_sample(v).to_bits(), Ordering::Relaxed);
}

#[inline(always)]
fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

impl AtomicParams {
    pub fn new(initial: &HadUpParams) -> Self {
        let p = Self {
            enabled: AtomicBool::new(initial.enabled),
            eq_enabled: AtomicBool::new(initial.eq_enabled),
            loudness_match: AtomicBool::new(initial.loudness_match),
            clarity: AtomicU32::new(0),
            ambience: AtomicU32::new(0),
            surround: AtomicU32::new(0),
            dynamic_boost: AtomicU32::new(0),
            bass_boost: AtomicU32::new(0),
            eq_freqs: DEFAULT_EQ_FREQS.map(|f| AtomicU32::new(f.to_bits())),
            eq_gains_db: [0.0_f32; NUM_EQ_BANDS].map(|g| AtomicU32::new(g.to_bits())),
            eq_kinds: std::array::from_fn(|_| AtomicU8::new(0)),
            filter_q: AtomicU32::new(1.0_f32.to_bits()),
            eq_qs: [1.0_f32; NUM_EQ_BANDS].map(|q| AtomicU32::new(q.to_bits())),
            volume_leveling: AtomicU32::new(0),
            crossfeed: AtomicU32::new(0),
            balance: AtomicU32::new(0),
            master_gain_db: AtomicU32::new(0),
            version: AtomicU32::new(1),
            in_peak_l: AtomicU32::new(0),
            in_peak_r: AtomicU32::new(0),
            out_peak_l: AtomicU32::new(0),
            out_peak_r: AtomicU32::new(0),
            limiter_gr: AtomicU32::new(0),
            match_gain_db: AtomicU32::new(0),
        };
        p.store(initial);
        p
    }

    pub fn store(&self, p: &HadUpParams) {
        self.enabled.store(p.enabled, Ordering::Relaxed);
        self.eq_enabled.store(p.eq_enabled, Ordering::Relaxed);
        self.loudness_match.store(p.loudness_match, Ordering::Relaxed);
        store_f32(&self.clarity, clamp_finite(p.clarity, 0.0, 1.0, 0.0));
        store_f32(&self.ambience, clamp_finite(p.ambience, 0.0, 1.0, 0.0));
        store_f32(&self.surround, clamp_finite(p.surround, 0.0, 1.0, 0.0));
        store_f32(&self.dynamic_boost, clamp_finite(p.dynamic_boost, 0.0, 1.0, 0.0));
        store_f32(&self.bass_boost, clamp_finite(p.bass_boost, 0.0, 1.0, 0.0));
        for i in 0..NUM_EQ_BANDS {
            store_f32(&self.eq_freqs[i], clamp_finite(p.eq_freqs[i], 20.0, 20_000.0, DEFAULT_EQ_FREQS[i]));
            store_f32(&self.eq_gains_db[i], clamp_finite(p.eq_gains_db[i], -12.0, 12.0, 0.0));
            self.eq_kinds[i].store(p.eq_kinds[i].to_u8(), Ordering::Relaxed);
            store_f32(&self.eq_qs[i], clamp_finite(p.eq_qs[i], 0.25, 8.0, clamp_finite(p.filter_q, 0.25, 8.0, 1.0)));
        }
        store_f32(&self.filter_q, clamp_finite(p.filter_q, 0.25, 8.0, 1.0));
        store_f32(&self.volume_leveling, clamp_finite(p.volume_leveling, 0.0, 1.0, 0.0));
        store_f32(&self.crossfeed, clamp_finite(p.crossfeed, 0.0, 1.0, 0.0));
        store_f32(&self.balance, clamp_finite(p.balance, -1.0, 1.0, 0.0));
        store_f32(&self.master_gain_db, clamp_finite(p.master_gain_db, -18.0, 12.0, 0.0));
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn version(&self) -> u32 {
        self.version.load(Ordering::Acquire)
    }

    pub fn load(&self) -> HadUpParams {
        let mut eq_freqs = DEFAULT_EQ_FREQS;
        let mut eq_gains_db = [0.0; NUM_EQ_BANDS];
        let mut eq_kinds = [FilterKind::Peak; NUM_EQ_BANDS];
        let mut eq_qs = [1.0; NUM_EQ_BANDS];
        for i in 0..NUM_EQ_BANDS {
            eq_freqs[i] = load_f32(&self.eq_freqs[i]);
            eq_gains_db[i] = load_f32(&self.eq_gains_db[i]);
            eq_kinds[i] = FilterKind::from_u8(self.eq_kinds[i].load(Ordering::Relaxed));
            eq_qs[i] = load_f32(&self.eq_qs[i]);
        }
        HadUpParams {
            enabled: self.enabled.load(Ordering::Relaxed),
            eq_enabled: self.eq_enabled.load(Ordering::Relaxed),
            loudness_match: self.loudness_match.load(Ordering::Relaxed),
            clarity: load_f32(&self.clarity),
            ambience: load_f32(&self.ambience),
            surround: load_f32(&self.surround),
            dynamic_boost: load_f32(&self.dynamic_boost),
            bass_boost: load_f32(&self.bass_boost),
            eq_freqs,
            eq_gains_db,
            eq_kinds,
            filter_q: load_f32(&self.filter_q),
            eq_qs,
            volume_leveling: load_f32(&self.volume_leveling),
            crossfeed: load_f32(&self.crossfeed),
            balance: load_f32(&self.balance),
            master_gain_db: load_f32(&self.master_gain_db),
        }
    }

    #[inline(always)]
    pub fn store_meters(&self, in_l: f32, in_r: f32, out_l: f32, out_r: f32, gr: f32) {
        store_f32(&self.in_peak_l, in_l);
        store_f32(&self.in_peak_r, in_r);
        store_f32(&self.out_peak_l, out_l);
        store_f32(&self.out_peak_r, out_r);
        store_f32(&self.limiter_gr, gr);
    }

    #[inline(always)]
    pub fn store_match_gain_db(&self, db: f32) {
        store_f32(&self.match_gain_db, db);
    }

    pub fn load_match_gain_db(&self) -> f32 {
        load_f32(&self.match_gain_db)
    }

    pub fn load_meters(&self) -> (f32, f32, f32, f32, f32) {
        (
            load_f32(&self.in_peak_l),
            load_f32(&self.in_peak_r),
            load_f32(&self.out_peak_l),
            load_f32(&self.out_peak_r),
            load_f32(&self.limiter_gr),
        )
    }
}

/// Complete real-time stereo DSP engine. Zero heap allocations during `process_interleaved`.
pub struct DspChain {
    sample_rate: f32,
    dc_blocker: DcBlocker,
    // Bass boost shelf + low-pass harmonic exciter split
    bass_shelf: StereoBiquad,
    bass_tap_lp: StereoBiquad,
    // Clarity presence shelf + high-pass harmonic exciter split
    clarity_shelf: StereoBiquad,
    clarity_tap_hp: StereoBiquad,
    // 10-band parametric EQ (Cytomic TPT SVF — zipper-free & modulation-stable)
    eq_bands: [StereoSvf; NUM_EQ_BANDS],
    eq_active: [bool; NUM_EQ_BANDS],
    // Spatial ambience
    ambience: AmbienceReverb,
    // Dynamic boost (3-band LR4 multiband) + AGC
    dynamics: DynamicProcessor,
    // K-weighted loudness match (dry vs wet)
    k_dry: KWeighting,
    k_wet: KWeighting,
    k_dry_ms: f32,
    k_wet_ms: f32,
    k_coeff: f32,
    s_match_gain: f32,
    match_gain_target: f32,
    match_ctrl_cnt: u8,
    match_active: bool,
    match_alpha_on: f32,
    match_alpha_off: f32,
    // Safety ceiling (4x oversampled true-peak -0.3 dBTP)
    limiter: SoftLimiter,
    // Cached parameter state & smoothers (prevents clicks/zipper noise)
    target: HadUpParams,
    last_version: u32,
    s_bypass: f32, // 0.0 = bypassed, 1.0 = wet
    s_clarity: f32,
    s_ambience: f32,
    s_surround: f32,
    s_dynamic: f32,
    s_bass: f32,
    s_leveling: f32,
    s_crossfeed: f32,
    s_gain: f32,
    s_bal_l: f32,
    s_bal_r: f32,
    smooth_coeff: f32,
    // Granular filter-recompute cache (avoids biquad trig math when only gain/bypass changes)
    cached_sr: f32,
    cached_bass: f32,
    cached_clarity: f32,
    cached_eq_enabled: bool,
    cached_filter_q: f32,
    cached_eq_freqs: [f32; NUM_EQ_BANDS],
    cached_eq_gains: [f32; NUM_EQ_BANDS],
    cached_eq_kinds: [FilterKind; NUM_EQ_BANDS],
    cached_eq_qs: [f32; NUM_EQ_BANDS],
    // Binaural headphone crossfeed tuned for AirPods Pro (~0.26 ms ITD + 700 Hz head-shadow LP)
    cf_buf_l: [f32; 64],
    cf_buf_r: [f32; 64],
    cf_idx: usize,
    cf_lp_l: f32,
    cf_lp_r: f32,
    cf_lp_coeff: f32,
    cf_active: bool,
}

impl DspChain {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut chain = Self {
            sample_rate: sr,
            dc_blocker: DcBlocker::new(sr),
            bass_shelf: StereoBiquad::identity(),
            bass_tap_lp: StereoBiquad::identity(),
            clarity_shelf: StereoBiquad::identity(),
            clarity_tap_hp: StereoBiquad::identity(),
            eq_bands: [StereoSvf::identity(); NUM_EQ_BANDS],
            eq_active: [false; NUM_EQ_BANDS],
            ambience: AmbienceReverb::new(sr),
            dynamics: DynamicProcessor::new(sr),
            k_dry: KWeighting::new(sr),
            k_wet: KWeighting::new(sr),
            k_dry_ms: 0.0,
            k_wet_ms: 0.0,
            k_coeff: (-1.0 / (sr * 0.400)).exp(), // 400 ms loudness window
            s_match_gain: 1.0,
            match_gain_target: 1.0,
            match_ctrl_cnt: 0,
            match_active: false,
            match_alpha_on: 1.0 - (-1.0 / (sr * 0.025)).exp(),
            match_alpha_off: 1.0 - (-1.0 / (sr * 0.010)).exp(),
            limiter: SoftLimiter::new(sr),
            target: HadUpParams::default(),
            last_version: 0,
            s_bypass: 1.0,
            s_clarity: 0.0,
            s_ambience: 0.0,
            s_surround: 0.0,
            s_dynamic: 0.0,
            s_bass: 0.0,
            s_leveling: 0.0,
            s_crossfeed: 0.0,
            s_gain: 1.0,
            s_bal_l: 1.0,
            s_bal_r: 1.0,
            smooth_coeff: (-1.0 / (sr * 0.012)).exp(), // 12 ms zipper-free smoothing
            cached_sr: -1.0,
            cached_bass: -1.0,
            cached_clarity: -1.0,
            cached_eq_enabled: false,
            cached_filter_q: -1.0,
            cached_eq_freqs: [-1.0; NUM_EQ_BANDS],
            cached_eq_gains: [f32::NAN; NUM_EQ_BANDS],
            cached_eq_kinds: [FilterKind::Peak; NUM_EQ_BANDS],
            cached_eq_qs: [-1.0; NUM_EQ_BANDS],
            cf_buf_l: [0.0; 64],
            cf_buf_r: [0.0; 64],
            cf_idx: 0,
            cf_lp_l: 0.0,
            cf_lp_r: 0.0,
            cf_lp_coeff: (-2.0 * std::f32::consts::PI * 700.0 / sr).exp(),
            cf_active: false,
        };
        chain.recompute_filters();
        chain
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        if (self.sample_rate - sr).abs() < 1.0 {
            return;
        }
        self.sample_rate = sr;
        self.dc_blocker.set_sample_rate(sr);
        self.ambience.set_sample_rate(sr);
        self.dynamics.set_sample_rate(sr);
        self.k_dry.set_sample_rate(sr);
        self.k_wet.set_sample_rate(sr);
        self.k_coeff = (-1.0 / (sr * 0.400)).exp();
        self.match_alpha_on = 1.0 - (-1.0 / (sr * 0.025)).exp();
        self.match_alpha_off = 1.0 - (-1.0 / (sr * 0.010)).exp();
        self.limiter.set_sample_rate(sr);
        self.smooth_coeff = (-1.0 / (sr * 0.012)).exp();
        self.cf_lp_coeff = (-2.0 * std::f32::consts::PI * 700.0 / sr).exp();
        self.recompute_filters();
    }

    pub fn reset(&mut self) {
        self.dc_blocker.reset();
        self.bass_shelf.reset();
        self.bass_tap_lp.reset();
        self.clarity_shelf.reset();
        self.clarity_tap_hp.reset();
        for b in &mut self.eq_bands {
            b.reset();
        }
        self.ambience.reset();
        self.dynamics.reset();
        self.k_dry.reset();
        self.k_wet.reset();
        self.k_dry_ms = 0.0;
        self.k_wet_ms = 0.0;
        self.s_match_gain = 1.0;
        self.match_gain_target = 1.0;
        self.match_ctrl_cnt = 0;
        self.match_active = false;
        self.limiter.reset();
        self.cf_buf_l = [0.0; 64];
        self.cf_buf_r = [0.0; 64];
        self.cf_idx = 0;
        self.cf_lp_l = 0.0;
        self.cf_lp_r = 0.0;
        self.cf_active = false;
    }

    pub fn apply_params(&mut self, p: HadUpParams) {
        self.target = p;
        self.recompute_filters();
    }

    /// Snap smoothed values immediately (useful for tests/offline benchmarks).
    pub fn snap_smoothers(&mut self) {
        let p = &self.target;
        self.s_bypass = if p.enabled { 1.0 } else { 0.0 };
        self.s_clarity = p.clarity;
        self.s_ambience = p.ambience;
        self.s_surround = p.surround;
        self.s_dynamic = p.dynamic_boost;
        self.s_bass = p.bass_boost;
        self.s_leveling = p.volume_leveling;
        self.s_crossfeed = p.crossfeed;
        self.s_gain = 10.0_f32.powf(p.master_gain_db / 20.0);
        let (bl, br) = balance_gains(p.balance);
        self.s_bal_l = bl;
        self.s_bal_r = br;
        for b in &mut self.eq_bands {
            b.snap();
        }
    }

    /// Current K-weighted A/B loudness match compensation in dB.
    pub fn match_gain_db(&self) -> f32 {
        20.0 * self.s_match_gain.max(1e-4).log10()
    }

    pub fn sync_from_atomic(&mut self, atomics: &AtomicParams) {
        let ver = atomics.version();
        if ver != self.last_version {
            self.last_version = ver;
            self.target = atomics.load();
            self.recompute_filters();
        }
    }

    fn recompute_filters(&mut self) {
        let sr = self.sample_rate;
        let p = &self.target;
        let sr_dirty = (sr - self.cached_sr).abs() >= 0.5;

        // Bass Boost: clean low shelf centered at 85 Hz (up to +5.0 dB) + harmonic tap LP at 140 Hz
        if sr_dirty || (p.bass_boost - self.cached_bass).abs() >= 1e-5 {
            self.bass_shelf.set_params(FilterKind::LowShelf, sr, 85.0, 0.72, p.bass_boost * 5.0);
            if sr_dirty {
                self.bass_tap_lp.set_params(FilterKind::LowPass, sr, 140.0, 0.707, 0.0);
            }
            self.cached_bass = p.bass_boost;
        }

        // Clarity / Fidelity: smooth presence/air shelf at 4.8 kHz (up to +4.0 dB) + exciter HP at 3.2 kHz
        if sr_dirty || (p.clarity - self.cached_clarity).abs() >= 1e-5 {
            self.clarity_shelf.set_params(FilterKind::HighShelf, sr, 4_800.0, 0.68, p.clarity * 4.0);
            if sr_dirty {
                self.clarity_tap_hp.set_params(FilterKind::HighPass, sr, 3_200.0, 0.707, 0.0);
            }
            self.cached_clarity = p.clarity;
        }

        // 10-band EQ: only recompute bands whose own settings changed (or global sr/eq_enabled).
        let eq_toggle_dirty = p.eq_enabled != self.cached_eq_enabled;
        let q_global_dirty = (p.filter_q - self.cached_filter_q).abs() >= 1e-5;
        for i in 0..NUM_EQ_BANDS {
            let kind = p.eq_kinds[i];
            let band_q = p.eq_qs[i].clamp(0.25, 8.0);
            let band_dirty = sr_dirty
                || eq_toggle_dirty
                || q_global_dirty
                || (band_q - self.cached_eq_qs[i]).abs() >= 1e-5
                || kind != self.cached_eq_kinds[i]
                || (p.eq_freqs[i] - self.cached_eq_freqs[i]).abs() >= 1e-3
                || !((p.eq_gains_db[i] - self.cached_eq_gains[i]).abs() < 1e-4);
            if !band_dirty {
                continue;
            }
            if !p.eq_enabled {
                self.eq_bands[i].set_params(FilterKind::Peak, sr, p.eq_freqs[i], band_q, 0.0);
                self.eq_active[i] = false;
            } else {
                self.eq_bands[i].set_params(kind, sr, p.eq_freqs[i], band_q, p.eq_gains_db[i]);
                self.eq_active[i] = matches!(kind, FilterKind::HighPass | FilterKind::LowPass | FilterKind::AllPass)
                    || p.eq_gains_db[i].abs() >= 1e-3;
            }
            self.cached_eq_kinds[i] = kind;
            self.cached_eq_freqs[i] = p.eq_freqs[i];
            self.cached_eq_gains[i] = p.eq_gains_db[i];
            self.cached_eq_qs[i] = band_q;
        }
        self.cached_sr = sr;
        self.cached_eq_enabled = p.eq_enabled;
        self.cached_filter_q = p.filter_q;
    }

    /// Compute EQ-only magnitude response in dB at `freq` (matches draggable band nodes exactly).
    pub fn eq_only_response_db(&self, freq: f32) -> f32 {
        let mut db = 0.0;
        if self.target.eq_enabled {
            for b in &self.eq_bands {
                db += b.magnitude_db(self.sample_rate, freq);
            }
        }
        db
    }

    /// Compute combined EQ + shelf magnitude response in dB at `freq` (for crisp UI graph).
    pub fn total_eq_response_db(&self, freq: f32) -> f32 {
        self.eq_only_response_db(freq)
            + self.bass_shelf.magnitude_db(self.sample_rate, freq)
            + self.clarity_shelf.magnitude_db(self.sample_rate, freq)
    }

    /// Process an interleaved stereo `f32` buffer in-place.
    /// Returns `(in_peak_l, in_peak_r, out_peak_l, out_peak_r, limiter_gr)`.
    pub fn process_interleaved_stereo(&mut self, buf: &mut [f32]) -> (f32, f32, f32, f32, f32) {
        self.limiter.gr_peak = 0.0;
        let mut in_pl = 0.0_f32;
        let mut in_pr = 0.0_f32;
        let mut out_pl = 0.0_f32;
        let mut out_pr = 0.0_f32;

        let t_bypass = if self.target.enabled { 1.0 } else { 0.0 };
        let t_clarity = self.target.clarity;
        let t_ambience = self.target.ambience;
        let t_surround = self.target.surround;
        let t_dynamic = self.target.dynamic_boost;
        let t_bass = self.target.bass_boost;
        let t_leveling = self.target.volume_leveling;
        let t_crossfeed = self.target.crossfeed;
        let loudness_match = self.target.loudness_match;
        let t_gain = 10.0_f32.powf(clamp_finite(self.target.master_gain_db, -18.0, 12.0, 0.0) / 20.0);
        let (t_bal_l, t_bal_r) = balance_gains(self.target.balance);
        let c = self.smooth_coeff;
        let one_minus_c = 1.0 - c;
        let cf_delay_len = ((self.sample_rate * 0.00026) as usize).clamp(4, 60);
        let cf_a = 1.0 - self.cf_lp_coeff;
        let k_c = self.k_coeff;
        let k_one_minus = 1.0 - k_c;

        for frame in buf.chunks_exact_mut(2) {
            let dry_l = sanitize_sample(frame[0]);
            let dry_r = sanitize_sample(frame[1]);
            in_pl = in_pl.max(dry_l.abs());
            in_pr = in_pr.max(dry_r.abs());

            // Smooth parameters per sample
            self.s_bypass = c * self.s_bypass + one_minus_c * t_bypass;
            self.s_clarity = c * self.s_clarity + one_minus_c * t_clarity;
            self.s_ambience = c * self.s_ambience + one_minus_c * t_ambience;
            self.s_surround = c * self.s_surround + one_minus_c * t_surround;
            self.s_dynamic = c * self.s_dynamic + one_minus_c * t_dynamic;
            self.s_bass = c * self.s_bass + one_minus_c * t_bass;
            self.s_leveling = c * self.s_leveling + one_minus_c * t_leveling;
            self.s_crossfeed = c * self.s_crossfeed + one_minus_c * t_crossfeed;
            self.s_gain = c * self.s_gain + one_minus_c * t_gain;
            self.s_bal_l = c * self.s_bal_l + one_minus_c * t_bal_l;
            self.s_bal_r = c * self.s_bal_r + one_minus_c * t_bal_r;

            // Fast bypass shortcut when fully off
            if self.s_bypass < 1e-4 {
                frame[0] = dry_l;
                frame[1] = dry_r;
                out_pl = out_pl.max(dry_l.abs());
                out_pr = out_pr.max(dry_r.abs());
                continue;
            }

            // 1. DC Blocker
            let (mut l, mut r) = self.dc_blocker.process_stereo(dry_l, dry_r);

            // 2. Bass Boost (clean shelf + subtle even/odd warmth, zero fuzzy distortion)
            if self.s_bass > 1e-4 {
                let (bl, br) = self.bass_tap_lp.process_stereo(l, r);
                let (sl, sr) = self.bass_shelf.process_stereo(l, r);
                let harm_l = fast_tanh(bl * 1.4) - bl;
                let harm_r = fast_tanh(br * 1.4) - br;
                let h_mix = self.s_bass * 0.04;
                l = sl + harm_l * h_mix;
                r = sr + harm_r * h_mix;
            }

            // 3. Clarity / Fidelity (smooth air shelf + ultra-subtle harmonic sheen)
            if self.s_clarity > 1e-4 {
                let (hl, hr) = self.clarity_tap_hp.process_stereo(l, r);
                let (sl, sr) = self.clarity_shelf.process_stereo(l, r);
                let exc_l = fast_tanh(hl * 1.5) * 0.25;
                let exc_r = fast_tanh(hr * 1.5) * 0.25;
                let e_mix = self.s_clarity * 0.03;
                l = sl + exc_l * e_mix;
                r = sr + exc_r * e_mix;
            }

            // 4. 10-band Parametric EQ (supports Peak, LowShelf, HighShelf, HighPass; skips flat bands)
            if self.target.eq_enabled {
                for i in 0..NUM_EQ_BANDS {
                    if self.eq_active[i] {
                        let (el, er) = self.eq_bands[i].process_stereo(l, r);
                        l = el;
                        r = er;
                    }
                }
            }

            // 5. Surround Sound (phase-pure mono-safe Mid/Side widening, no Haas comb-filter smear)
            if self.s_surround > 1e-4 {
                let mid = (l + r) * 0.5;
                let side = (l - r) * 0.5;
                let width = 1.0 + self.s_surround * 0.55;
                let wide_side = side * width;
                let trim = 1.0 - self.s_surround * 0.04;
                l = (mid + wide_side) * trim;
                r = (mid - wide_side) * trim;
            }

            // 5b. Subtle Binaural Headphone Crossfeed (tuned for AirPods Pro: 0.26 ms ITD + 700 Hz head shadow)
            if self.s_crossfeed > 1e-4 {
                self.cf_active = true;
                let r_idx = (self.cf_idx + 64 - cf_delay_len) & 63;
                let d_l = self.cf_buf_l[r_idx];
                let d_r = self.cf_buf_r[r_idx];
                self.cf_buf_l[self.cf_idx] = l;
                self.cf_buf_r[self.cf_idx] = r;
                self.cf_idx = (self.cf_idx + 1) & 63;

                self.cf_lp_l = flush_denormal_fast(self.cf_lp_l * self.cf_lp_coeff + d_l * cf_a);
                self.cf_lp_r = flush_denormal_fast(self.cf_lp_r * self.cf_lp_coeff + d_r * cf_a);

                let mix = self.s_crossfeed * 0.28;
                let norm = 1.0 / (1.0 + mix * 0.5);
                l = (l + self.cf_lp_r * mix) * norm;
                r = (r + self.cf_lp_l * mix) * norm;
            } else if self.cf_active {
                self.cf_buf_l = [0.0; 64];
                self.cf_buf_r = [0.0; 64];
                self.cf_idx = 0;
                self.cf_lp_l = 0.0;
                self.cf_lp_r = 0.0;
                self.cf_active = false;
            }

            // 6. Ambience (subtle stereo room depth)
            (l, r) = self.ambience.process_stereo(l, r, self.s_ambience);

            // 7. 3-band LR4 Multiband Dynamic Boost + Volume Leveling
            (l, r) = self.dynamics.process_stereo(l, r, self.s_dynamic, self.s_leveling);

            // 8. Balance + Master Gain
            l *= self.s_gain * self.s_bal_l;
            r *= self.s_gain * self.s_bal_r;

            // 8b. K-weighted Loudness-Matched A/B Reference Comparison (AFTER master gain!)
            if loudness_match {
                self.match_active = true;
                let (kdl, kdr) = self.k_dry.process_stereo(dry_l, dry_r);
                let (kwl, kwr) = self.k_wet.process_stereo(l, r);
                let ed = 0.5 * (kdl * kdl + kdr * kdr);
                let ew = 0.5 * (kwl * kwl + kwr * kwr);
                self.k_dry_ms = flush_denormal_fast(k_c * self.k_dry_ms + k_one_minus * ed);
                self.k_wet_ms = flush_denormal_fast(k_c * self.k_wet_ms + k_one_minus * ew);
                if (self.match_ctrl_cnt & 63) == 0 {
                    // Only adapt when signal is comfortably above silence floor (-55 dBFS)
                    if self.k_dry_ms > 3.2e-6 && self.k_wet_ms > 3.2e-6 {
                        self.match_gain_target = (self.k_dry_ms / self.k_wet_ms).sqrt().clamp(0.25, 4.0);
                    }
                }
                self.match_ctrl_cnt = self.match_ctrl_cnt.wrapping_add(1);
                self.s_match_gain += (self.match_gain_target - self.s_match_gain) * self.match_alpha_on;
                l *= self.s_match_gain;
                r *= self.s_match_gain;
            } else {
                if self.match_active {
                    self.k_dry.reset();
                    self.k_wet.reset();
                    self.k_dry_ms = 0.0;
                    self.k_wet_ms = 0.0;
                    self.match_ctrl_cnt = 0;
                    self.match_active = false;
                }
                self.match_gain_target = 1.0;
                self.s_match_gain += (1.0 - self.s_match_gain) * self.match_alpha_off;
            }

            // 9. 4x Oversampled True-Peak Limiter (-0.3 dBTP)
            (l, r) = self.limiter.process_stereo(l, r);

            // Click-free A/B bypass crossfade (exact wet output when fully enabled -> zero f32 cancellation)
            let (out_l, out_r) = if self.s_bypass > 0.9999 {
                (sanitize_sample(l), sanitize_sample(r))
            } else {
                let inv = 1.0 - self.s_bypass;
                (
                    sanitize_sample(dry_l * inv + l * self.s_bypass),
                    sanitize_sample(dry_r * inv + r * self.s_bypass),
                )
            };
            frame[0] = out_l;
            frame[1] = out_r;
            out_pl = out_pl.max(out_l.abs());
            out_pr = out_pr.max(out_r.abs());
        }

        // Flush denormals once per block instead of 90+ times per sample
        self.bass_shelf.flush_states();
        self.bass_tap_lp.flush_states();
        self.clarity_shelf.flush_states();
        self.clarity_tap_hp.flush_states();
        for b in &mut self.eq_bands {
            b.flush_states();
        }
        self.dynamics.flush_states();

        (in_pl, in_pr, out_pl, out_pr, self.limiter.gr_peak)
    }
}

#[inline(always)]
fn balance_gains(balance: f32) -> (f32, f32) {
    let b = balance.clamp(-1.0, 1.0);
    if b < 0.0 {
        (1.0, 1.0 + b)
    } else {
        (1.0 - b, 1.0)
    }
}
