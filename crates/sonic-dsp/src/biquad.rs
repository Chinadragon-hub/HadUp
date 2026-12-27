use std::f64::consts::PI;

/// Transposed Direct Form II stereo biquad filter.
/// Numerically stable at low frequencies, zero heap allocations, denormal-protected.
#[derive(Clone, Copy, Debug)]
pub struct StereoBiquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    // State per channel (Left, Right)
    s1: [f32; 2],
    s2: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Peak,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
    AllPass,
}

impl FilterKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FilterKind::Peak => "Peak",
            FilterKind::LowShelf => "LowShelf",
            FilterKind::HighShelf => "HighShelf",
            FilterKind::HighPass => "HighPass",
            FilterKind::LowPass => "LowPass",
            FilterKind::AllPass => "AllPass",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            FilterKind::Peak => "PK",
            FilterKind::LowShelf => "LS",
            FilterKind::HighShelf => "HS",
            FilterKind::HighPass => "HP",
            FilterKind::LowPass => "LP",
            FilterKind::AllPass => "AP",
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => FilterKind::LowShelf,
            2 => FilterKind::HighShelf,
            3 => FilterKind::HighPass,
            4 => FilterKind::LowPass,
            5 => FilterKind::AllPass,
            _ => FilterKind::Peak,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            FilterKind::Peak => 0,
            FilterKind::LowShelf => 1,
            FilterKind::HighShelf => 2,
            FilterKind::HighPass => 3,
            FilterKind::LowPass => 4,
            FilterKind::AllPass => 5,
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "lowshelf" | "low_shelf" | "ls" | "lsc" | "lsh" => FilterKind::LowShelf,
            "highshelf" | "high_shelf" | "hs" | "hsc" | "hsh" => FilterKind::HighShelf,
            "highpass" | "high_pass" | "hp" | "hpc" | "hpq" => FilterKind::HighPass,
            "lowpass" | "low_pass" | "lp" | "lpc" | "lpq" => FilterKind::LowPass,
            "allpass" | "all_pass" | "ap" => FilterKind::AllPass,
            _ => FilterKind::Peak,
        }
    }

    /// Cycle through user-selectable EQ node filter types.
    pub const EQ_TYPES: [FilterKind; 5] = [
        FilterKind::Peak,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
        FilterKind::HighPass,
        FilterKind::LowPass,
    ];
}

impl Default for StereoBiquad {
    fn default() -> Self {
        Self::identity()
    }
}

impl StereoBiquad {
    #[inline]
    pub const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            s1: [0.0; 2],
            s2: [0.0; 2],
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.s1 = [0.0; 2];
        self.s2 = [0.0; 2];
    }

    /// Compute Audio EQ Cookbook coefficients in f64, store as f32 for SIMD-friendly inner loop.
    pub fn set_params(&mut self, kind: FilterKind, sample_rate: f32, freq: f32, q: f32, gain_db: f32) {
        let sr_clean = if sample_rate.is_finite() { sample_rate } else { 48_000.0 };
        let f_clean = if freq.is_finite() { freq } else { 1_000.0 };
        let q_clean = if q.is_finite() { q } else { 0.70710678 };
        let g_clean = if gain_db.is_finite() { gain_db } else { 0.0 };

        let sr = sr_clean.max(8_000.0) as f64;
        let f0 = (f_clean.clamp(10.0, (sr as f32) * 0.48)) as f64;
        let q = q_clean.clamp(0.15, 18.0) as f64;
        let a = 10.0_f64.powf((g_clean.clamp(-24.0, 24.0) as f64) / 40.0);

        let w0 = 2.0 * PI * f0 / sr;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::Peak => {
                if g_clean.abs() < 1e-3 {
                    (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                } else {
                    (
                        1.0 + alpha * a,
                        -2.0 * cos_w0,
                        1.0 - alpha * a,
                        1.0 + alpha / a,
                        -2.0 * cos_w0,
                        1.0 - alpha / a,
                    )
                }
            }
            FilterKind::LowShelf => {
                if g_clean.abs() < 1e-3 {
                    (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                } else {
                    let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                    (
                        a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                        2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                        a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                        (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                        -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                        (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                    )
                }
            }
            FilterKind::HighShelf => {
                if g_clean.abs() < 1e-3 {
                    (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                } else {
                    let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                    (
                        a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                        -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                        a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                        (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                        2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                        (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                    )
                }
            }
            FilterKind::HighPass => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::LowPass => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::AllPass => (
                1.0 - alpha,
                -2.0 * cos_w0,
                1.0 + alpha,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
        };

        let inv_a0 = 1.0 / a0;
        self.b0 = (b0 * inv_a0) as f32;
        self.b1 = (b1 * inv_a0) as f32;
        self.b2 = (b2 * inv_a0) as f32;
        self.a1 = (a1 * inv_a0) as f32;
        self.a2 = (a2 * inv_a0) as f32;
    }

    /// Process a stereo sample pair (L, R) in place (zero branches; caller flushes denormals per block).
    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let out_l = self.b0 * l + self.s1[0];
        let s1_l = self.b1 * l - self.a1 * out_l + self.s2[0];
        self.s2[0] = self.b2 * l - self.a2 * out_l;
        self.s1[0] = s1_l;

        let out_r = self.b0 * r + self.s1[1];
        let s1_r = self.b1 * r - self.a1 * out_r + self.s2[1];
        self.s2[1] = self.b2 * r - self.a2 * out_r;
        self.s1[1] = s1_r;

        (out_l, out_r)
    }

    #[inline(always)]
    pub fn flush_states(&mut self) {
        self.s1[0] = flush_denormal(self.s1[0]);
        self.s1[1] = flush_denormal(self.s1[1]);
        self.s2[0] = flush_denormal(self.s2[0]);
        self.s2[1] = flush_denormal(self.s2[1]);
    }

    /// Magnitude response in dB at frequency `freq` (for plotting the live EQ curve in UI).
    pub fn magnitude_db(&self, sample_rate: f32, freq: f32) -> f32 {
        let w = 2.0 * std::f64::consts::PI * (freq as f64) / (sample_rate.max(8_000.0) as f64);
        let (sin_w, cos_w) = w.sin_cos();
        let (sin_2w, cos_2w) = (2.0 * w).sin_cos();

        let num_re = self.b0 as f64 + self.b1 as f64 * cos_w + self.b2 as f64 * cos_2w;
        let num_im = -(self.b1 as f64 * sin_w + self.b2 as f64 * sin_2w);
        let den_re = 1.0 + self.a1 as f64 * cos_w + self.a2 as f64 * cos_2w;
        let den_im = -(self.a1 as f64 * sin_w + self.a2 as f64 * sin_2w);

        let mag_sq = (num_re * num_re + num_im * num_im) / (den_re * den_re + den_im * den_im).max(1e-24);
        (10.0 * mag_sq.max(1e-12).log10()) as f32
    }
}

#[inline(always)]
pub fn flush_denormal(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1.0e-20 { 0.0 } else { x }
}

/// Branchless-friendly denormal flush for sanitized inner biquad loops.
/// Input must already be sanitized (finite) at the DSP chain boundary.
#[inline(always)]
pub(crate) fn flush_denormal_fast(x: f32) -> f32 {
    if x.abs() < 1.0e-20 { 0.0 } else { x }
}

/// Cytomic / Zavalishin Trapezoidal TPT State Variable Filter (stereo, zero allocations).
/// Unconditionally stable under rapid parameter modulation with built-in coefficient smoothing
/// to eliminate zipper noise while dragging EQ nodes or switching presets live.
#[derive(Clone, Copy, Debug)]
pub struct StereoSvf {
    // Active smoothed coefficients
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
    // Target coefficients (for zipper-free ramping)
    ta1: f32,
    ta2: f32,
    ta3: f32,
    tm0: f32,
    tm1: f32,
    tm2: f32,
    // Exact magnitude plotting parameters
    plot_g: f64,
    plot_k: f64,
    plot_m0: f64,
    plot_m1: f64,
    plot_m2: f64,
    // Per-channel capacitor integrator states (Left, Right)
    ic1: [f32; 2],
    ic2: [f32; 2],
    smooth_alpha: f32,
    initialized: bool,
}

impl Default for StereoSvf {
    fn default() -> Self {
        Self::identity()
    }
}

impl StereoSvf {
    #[inline]
    pub const fn identity() -> Self {
        Self {
            a1: 1.0,
            a2: 0.0,
            a3: 0.0,
            m0: 1.0,
            m1: 0.0,
            m2: 0.0,
            ta1: 1.0,
            ta2: 0.0,
            ta3: 0.0,
            tm0: 1.0,
            tm1: 0.0,
            tm2: 0.0,
            plot_g: 0.1,
            plot_k: 1.0,
            plot_m0: 1.0,
            plot_m1: 0.0,
            plot_m2: 0.0,
            ic1: [0.0; 2],
            ic2: [0.0; 2],
            smooth_alpha: 0.005,
            initialized: false,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.ic1 = [0.0; 2];
        self.ic2 = [0.0; 2];
    }

    /// Snaps active coefficients straight to targets (used on cold init / offline tests).
    #[inline]
    pub fn snap(&mut self) {
        self.a1 = self.ta1;
        self.a2 = self.ta2;
        self.a3 = self.ta3;
        self.m0 = self.tm0;
        self.m1 = self.tm1;
        self.m2 = self.tm2;
    }

    /// Compute Andy Simper (Cytomic) TPT SVF coefficients in `f64`.
    pub fn set_params(&mut self, kind: FilterKind, sample_rate: f32, freq: f32, q: f32, gain_db: f32) {
        let sr_clean = if sample_rate.is_finite() { sample_rate } else { 48_000.0 };
        let f_clean = if freq.is_finite() { freq } else { 1_000.0 };
        let q_clean = if q.is_finite() { q } else { 0.70710678 };
        let g_clean = if gain_db.is_finite() { gain_db } else { 0.0 };

        let sr = sr_clean.max(8_000.0) as f64;
        let f0 = (f_clean.clamp(10.0, (sr as f32) * 0.48)) as f64;
        let q_v = q_clean.clamp(0.15, 18.0) as f64;
        let g_db = g_clean.clamp(-24.0, 24.0) as f64;
        let a = 10.0_f64.powf(g_db / 40.0);
        let g_base = (PI * f0 / sr).tan();

        // ~4 ms zipper-free one-pole coefficient smoothing
        self.smooth_alpha = (1.0 - (-1.0 / (sr * 0.004)).exp()) as f32;

        let (g, k, m0, m1, m2) = match kind {
            FilterKind::Peak => {
                if g_db.abs() < 1e-3 {
                    (g_base, 1.0 / q_v, 1.0, 0.0, 0.0)
                } else {
                    let k = 1.0 / (q_v * a);
                    (g_base, k, 1.0, k * (a * a - 1.0), 0.0)
                }
            }
            FilterKind::LowShelf => {
                if g_db.abs() < 1e-3 {
                    (g_base, 1.0 / q_v, 1.0, 0.0, 0.0)
                } else {
                    let g = g_base / a.sqrt();
                    let k = 1.0 / q_v;
                    (g, k, 1.0, k * (a - 1.0), a * a - 1.0)
                }
            }
            FilterKind::HighShelf => {
                if g_db.abs() < 1e-3 {
                    (g_base, 1.0 / q_v, 1.0, 0.0, 0.0)
                } else {
                    let g = g_base * a.sqrt();
                    let k = 1.0 / q_v;
                    (g, k, a * a, k * (1.0 - a) * a, 1.0 - a * a)
                }
            }
            FilterKind::HighPass => {
                let k = 1.0 / q_v;
                (g_base, k, 1.0, -k, -1.0)
            }
            FilterKind::LowPass => {
                let k = 1.0 / q_v;
                (g_base, k, 0.0, 0.0, 1.0)
            }
            FilterKind::AllPass => {
                let k = 1.0 / q_v;
                (g_base, k, 1.0, -2.0 * k, 0.0)
            }
        };

        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;

        self.ta1 = a1 as f32;
        self.ta2 = a2 as f32;
        self.ta3 = a3 as f32;
        self.tm0 = m0 as f32;
        self.tm1 = m1 as f32;
        self.tm2 = m2 as f32;

        self.plot_g = g.max(1e-6);
        self.plot_k = k;
        self.plot_m0 = m0;
        self.plot_m1 = m1;
        self.plot_m2 = m2;

        if !self.initialized {
            self.snap();
            self.initialized = true;
        }
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        // One-pole smooth coefficients only while actively ramping (zero branch cost when settled)
        let alpha = self.smooth_alpha;
        if (self.ta1 - self.a1).abs() > 1e-6
            || (self.tm1 - self.m1).abs() > 1e-6
            || (self.tm2 - self.m2).abs() > 1e-6
            || (self.tm0 - self.m0).abs() > 1e-6
            || (self.ta2 - self.a2).abs() > 1e-6
            || (self.ta3 - self.a3).abs() > 1e-6
        {
            self.a1 += (self.ta1 - self.a1) * alpha;
            self.a2 += (self.ta2 - self.a2) * alpha;
            self.a3 += (self.ta3 - self.a3) * alpha;
            self.m0 += (self.tm0 - self.m0) * alpha;
            self.m1 += (self.tm1 - self.m1) * alpha;
            self.m2 += (self.tm2 - self.m2) * alpha;
        }

        let v3_l = l - self.ic2[0];
        let v1_l = self.a1 * self.ic1[0] + self.a2 * v3_l;
        let v2_l = self.ic2[0] + self.a2 * self.ic1[0] + self.a3 * v3_l;
        self.ic1[0] = 2.0 * v1_l - self.ic1[0];
        self.ic2[0] = 2.0 * v2_l - self.ic2[0];
        let out_l = self.m0 * l + self.m1 * v1_l + self.m2 * v2_l;

        let v3_r = r - self.ic2[1];
        let v1_r = self.a1 * self.ic1[1] + self.a2 * v3_r;
        let v2_r = self.ic2[1] + self.a2 * self.ic1[1] + self.a3 * v3_r;
        self.ic1[1] = 2.0 * v1_r - self.ic1[1];
        self.ic2[1] = 2.0 * v2_r - self.ic2[1];
        let out_r = self.m0 * r + self.m1 * v1_r + self.m2 * v2_r;

        (out_l, out_r)
    }

    #[inline(always)]
    pub fn flush_states(&mut self) {
        self.ic1[0] = flush_denormal(self.ic1[0]);
        self.ic1[1] = flush_denormal(self.ic1[1]);
        self.ic2[0] = flush_denormal(self.ic2[0]);
        self.ic2[1] = flush_denormal(self.ic2[1]);
    }

    /// Exact closed-form magnitude response in dB at frequency `freq`.
    pub fn magnitude_db(&self, sample_rate: f32, freq: f32) -> f32 {
        let sr = sample_rate.max(8_000.0) as f64;
        let f = (freq as f64).clamp(1.0, sr * 0.499);
        let u = (PI * f / sr).tan() / self.plot_g;
        let u2 = u * u;
        let d_re = 1.0 - u2;
        let d_im = self.plot_k * u;
        let n_re = self.plot_m0 * d_re + self.plot_m2;
        let n_im = self.plot_m0 * d_im + self.plot_m1 * u;
        let num_sq = n_re * n_re + n_im * n_im;
        let den_sq = (d_re * d_re + d_im * d_im).max(1e-24);
        (10.0 * (num_sq / den_sq).max(1e-12).log10()) as f32
    }
}

/// Zero-division smooth C1 saturator (exact slope 1 at 0, asymptotic flat ±1 at ±1.5).
#[inline(always)]
pub fn fast_tanh(x: f32) -> f32 {
    if x >= 1.5 {
        1.0
    } else if x <= -1.5 {
        -1.0
    } else {
        x * (1.0 - x * x * (4.0 / 27.0))
    }
}

/// Sanitize any NaN or Inf audio sample to 0.0.
#[inline(always)]
pub fn sanitize_sample(x: f32) -> f32 {
    if x.is_finite() { x } else { 0.0 }
}

/// Set raw normalized biquad coefficients directly (e.g., ITU-R BS.1770 K-weighting).
impl StereoBiquad {
    pub fn set_raw(&mut self, b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) {
        let inv = if a0.abs() > 1e-18 { 1.0 / a0 } else { 1.0 };
        self.b0 = (b0 * inv) as f32;
        self.b1 = (b1 * inv) as f32;
        self.b2 = (b2 * inv) as f32;
        self.a1 = (a1 * inv) as f32;
        self.a2 = (a2 * inv) as f32;
    }
}

/// 4th-order Linkwitz-Riley (LR4) stereo crossover pair (cascaded 2x Butterworth Q=1/sqrt(2)).
/// Sums flat (0 dB magnitude ripple) when LP and HP outputs are recombined.
#[derive(Clone, Copy, Debug)]
pub struct LinkwitzRiley4 {
    lp1: StereoBiquad,
    lp2: StereoBiquad,
    hp1: StereoBiquad,
    hp2: StereoBiquad,
}

impl LinkwitzRiley4 {
    pub fn new(sample_rate: f32, freq: f32) -> Self {
        let mut s = Self {
            lp1: StereoBiquad::identity(),
            lp2: StereoBiquad::identity(),
            hp1: StereoBiquad::identity(),
            hp2: StereoBiquad::identity(),
        };
        s.set_params(sample_rate, freq);
        s
    }

    pub fn set_params(&mut self, sample_rate: f32, freq: f32) {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        self.lp1.set_params(FilterKind::LowPass, sample_rate, freq, q, 0.0);
        self.lp2.set_params(FilterKind::LowPass, sample_rate, freq, q, 0.0);
        self.hp1.set_params(FilterKind::HighPass, sample_rate, freq, q, 0.0);
        self.hp2.set_params(FilterKind::HighPass, sample_rate, freq, q, 0.0);
    }

    pub fn reset(&mut self) {
        self.lp1.reset();
        self.lp2.reset();
        self.hp1.reset();
        self.hp2.reset();
    }

    #[inline(always)]
    pub fn flush_states(&mut self) {
        self.lp1.flush_states();
        self.lp2.flush_states();
        self.hp1.flush_states();
        self.hp2.flush_states();
    }

    /// Split stereo `(l, r)` into `((low_l, low_r), (high_l, high_r))`.
    #[inline(always)]
    pub fn split(&mut self, l: f32, r: f32) -> ((f32, f32), (f32, f32)) {
        let (ll, lr) = self.lp1.process_stereo(l, r);
        let low = self.lp2.process_stereo(ll, lr);
        let (hl, hr) = self.hp1.process_stereo(l, r);
        let high = self.hp2.process_stereo(hl, hr);
        (low, high)
    }
}

/// Phase-aligned 3-band Linkwitz-Riley 4th-order stereo crossover (default 220 Hz / 3.2 kHz).
/// Low band passes through a matched 2nd-order all-pass at `high_hz` so `low + mid + high` sums flat.
#[derive(Clone, Copy, Debug)]
pub struct LinkwitzRiley3Band {
    x_low: LinkwitzRiley4,
    x_high: LinkwitzRiley4,
    low_ap: StereoBiquad,
}

impl LinkwitzRiley3Band {
    pub fn new(sample_rate: f32, low_hz: f32, high_hz: f32) -> Self {
        let mut s = Self {
            x_low: LinkwitzRiley4::new(sample_rate, low_hz),
            x_high: LinkwitzRiley4::new(sample_rate, high_hz),
            low_ap: StereoBiquad::identity(),
        };
        s.set_params(sample_rate, low_hz, high_hz);
        s
    }

    pub fn set_params(&mut self, sample_rate: f32, low_hz: f32, high_hz: f32) {
        self.x_low.set_params(sample_rate, low_hz);
        self.x_high.set_params(sample_rate, high_hz);
        self.low_ap.set_params(
            FilterKind::AllPass,
            sample_rate,
            high_hz,
            std::f32::consts::FRAC_1_SQRT_2,
            0.0,
        );
    }

    pub fn reset(&mut self) {
        self.x_low.reset();
        self.x_high.reset();
        self.low_ap.reset();
    }

    #[inline(always)]
    pub fn flush_states(&mut self) {
        self.x_low.flush_states();
        self.x_high.flush_states();
        self.low_ap.flush_states();
    }

    #[inline(always)]
    pub fn split(&mut self, l: f32, r: f32) -> ((f32, f32), (f32, f32), (f32, f32)) {
        let (raw_low, mid_high) = self.x_low.split(l, r);
        let low = self.low_ap.process_stereo(raw_low.0, raw_low.1);
        let (mid, high) = self.x_high.split(mid_high.0, mid_high.1);
        (low, mid, high)
    }
}

/// ITU-R BS.1770-4 K-weighting stereo filter (sample-rate exact across 44.1/48/96/192 kHz).
#[derive(Clone, Copy, Debug)]
pub struct KWeighting {
    shelf: StereoBiquad,
    rlb: StereoBiquad,
}

impl KWeighting {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            shelf: StereoBiquad::identity(),
            rlb: StereoBiquad::identity(),
        };
        s.set_sample_rate(sample_rate);
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let fs = sample_rate.max(8_000.0) as f64;
        // Stage 1: acoustic head-effect high-shelf (BS.1770-4 analog prototype bilinear transform)
        let f0_s = 1681.974_450_955_533_f64;
        let g_db = 3.999_843_853_973_347_f64;
        let q_s = 0.707_175_236_955_419_6_f64;
        let k_s = (PI * f0_s / fs).tan();
        let vh = 10.0_f64.powf(g_db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0_s = 1.0 + k_s / q_s + k_s * k_s;
        let b0_s = vh + vb * k_s / q_s + k_s * k_s;
        let b1_s = 2.0 * (k_s * k_s - vh);
        let b2_s = vh - vb * k_s / q_s + k_s * k_s;
        let a1_s = 2.0 * (k_s * k_s - 1.0);
        let a2_s = 1.0 - k_s / q_s + k_s * k_s;
        self.shelf.set_raw(b0_s, b1_s, b2_s, a0_s, a1_s, a2_s);

        // Stage 2: Revised Low-frequency B-weighting (RLB) high-pass
        let f0_r = 38.135_470_876_024_44_f64;
        let q_r = 0.500_327_037_323_877_3_f64;
        let k_r = (PI * f0_r / fs).tan();
        let a0_r = 1.0 + k_r / q_r + k_r * k_r;
        self.rlb.set_raw(
            1.0,
            -2.0,
            1.0,
            a0_r,
            2.0 * (k_r * k_r - 1.0),
            1.0 - k_r / q_r + k_r * k_r,
        );
    }

    pub fn reset(&mut self) {
        self.shelf.reset();
        self.rlb.reset();
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (sl, sr) = self.shelf.process_stereo(l, r);
        self.rlb.process_stereo(sl, sr)
    }
}

/// First-order stereo DC blocker (~18 Hz corner) — zero rumble before bass boost/compressor.
#[derive(Clone, Copy, Debug, Default)]
pub struct DcBlocker {
    r: f32,
    x_prev: [f32; 2],
    y_prev: [f32; 2],
}

impl DcBlocker {
    pub fn new(sample_rate: f32) -> Self {
        let r = (-2.0 * std::f32::consts::PI * 10.0 / sample_rate.max(8_000.0)).exp();
        Self { r, x_prev: [0.0; 2], y_prev: [0.0; 2] }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.r = (-2.0 * std::f32::consts::PI * 10.0 / sample_rate.max(8_000.0)).exp();
    }

    pub fn reset(&mut self) {
        self.x_prev = [0.0; 2];
        self.y_prev = [0.0; 2];
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let yl = flush_denormal_fast(l - self.x_prev[0] + self.r * self.y_prev[0]);
        let yr = flush_denormal_fast(r - self.x_prev[1] + self.r * self.y_prev[1]);
        self.x_prev = [l, r];
        self.y_prev = [yl, yr];
        (yl, yr)
    }
}
