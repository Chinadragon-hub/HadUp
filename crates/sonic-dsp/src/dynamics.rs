use crate::biquad::{fast_tanh, flush_denormal_fast, sanitize_sample, LinkwitzRiley3Band};

pub const CROSSOVER_LOW_HZ: f32 = 220.0;
pub const CROSSOVER_HIGH_HZ: f32 = 3_200.0;
/// Exact linear amplitude for -0.3 dBTP true-peak ceiling.
pub const TRUE_PEAK_CEILING: f32 = 0.966_050_88;

/// Per-band stereo RMS dynamics state (zero allocations).
#[derive(Clone, Copy, Debug)]
struct BandDyn {
    rms_sq: f32,
    gain_smooth: f32,
    target_gain_cached: f32,
    rms_coeff: f32,
    att: f32,
    rel: f32,
    threshold_db: f32,
    up_ratio: f32,
    down_ratio: f32,
    punch_db: f32,
    max_boost_db: f32,
    max_cut_db: f32,
}

impl BandDyn {
    fn new(threshold_db: f32, up_ratio: f32, down_ratio: f32, punch_db: f32, max_boost_db: f32, max_cut_db: f32) -> Self {
        Self {
            rms_sq: 0.0,
            gain_smooth: 1.0,
            target_gain_cached: 1.0,
            rms_coeff: 0.999,
            att: 0.99,
            rel: 0.999,
            threshold_db,
            up_ratio,
            down_ratio,
            punch_db,
            max_boost_db,
            max_cut_db,
        }
    }

    fn set_times(&mut self, sr: f32, rms_s: f32, att_s: f32, rel_s: f32) {
        self.rms_coeff = (-1.0 / (sr * rms_s)).exp();
        self.att = (-1.0 / (sr * att_s)).exp();
        self.rel = (-1.0 / (sr * rel_s)).exp();
    }

    fn reset(&mut self) {
        self.rms_sq = 0.0;
        self.gain_smooth = 1.0;
        self.target_gain_cached = 1.0;
    }

    #[inline(always)]
    fn process(&mut self, l: f32, r: f32, amt: f32, update_ctrl: bool) -> (f32, f32) {
        let energy = 0.5 * (l * l + r * r);
        self.rms_sq = self.rms_coeff * self.rms_sq + (1.0 - self.rms_coeff) * energy;
        if update_ctrl {
            let rms = self.rms_sq.sqrt();
            // Strict silence floor at -60 dBFS (0.001): never pump noise floor up
            self.target_gain_cached = if rms > 0.001 {
                let db = 20.0 * rms.log10();
                let desired_db = if db < self.threshold_db {
                    let deficit = (self.threshold_db - db).min(30.0);
                    deficit * self.up_ratio * amt
                } else {
                    -((db - self.threshold_db) * self.down_ratio * amt)
                };
                let punch = self.punch_db * amt;
                10.0_f32.powf((desired_db + punch).clamp(self.max_cut_db, self.max_boost_db) / 20.0)
            } else {
                1.0
            };
        }
        let target = self.target_gain_cached;
        let c = if target < self.gain_smooth { self.att } else { self.rel };
        self.gain_smooth = c * self.gain_smooth + (1.0 - c) * target;
        (l * self.gain_smooth, r * self.gain_smooth)
    }
}

/// 3-band Linkwitz-Riley 4th-order multiband Dynamic Boost (220 Hz / 3.2 kHz) + Volume Leveling AGC.
/// Loud low-band explosions never duck quiet mid-band FPS footsteps or voices.
#[derive(Clone, Copy, Debug)]
pub struct DynamicProcessor {
    sr: f32,
    crossover: LinkwitzRiley3Band,
    low: BandDyn,
    mid: BandDyn,
    high: BandDyn,
    level_env: f32,
    level_gain: f32,
    level_target_cached: f32,
    ctrl_cnt: u8,
    lvl_att: f32,
    lvl_rel: f32,
}

impl DynamicProcessor {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut s = Self {
            sr,
            crossover: LinkwitzRiley3Band::new(sr, CROSSOVER_LOW_HZ, CROSSOVER_HIGH_HZ),
            // Low (<220 Hz): tight explosion control, modest punch, never ducks mids
            low: BandDyn::new(-16.0, 0.18, 0.42, 1.4, 5.5, -9.0),
            // Mid (220–3200 Hz): strong upward footstep/voice lift, gentle compression on loud peaks
            mid: BandDyn::new(-14.0, 0.36, 0.22, 2.2, 9.5, -6.0),
            // High (>3200 Hz): airy detail & reload cues without harsh sibilance
            high: BandDyn::new(-16.0, 0.28, 0.30, 1.8, 7.5, -7.0),
            level_env: 0.08,
            level_gain: 1.0,
            level_target_cached: 1.0,
            ctrl_cnt: 0,
            lvl_att: 0.0,
            lvl_rel: 0.0,
        };
        s.set_sample_rate(sr);
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sr = sample_rate.max(8_000.0);
        self.crossover.set_params(self.sr, CROSSOVER_LOW_HZ, CROSSOVER_HIGH_HZ);
        self.low.set_times(self.sr, 0.032, 0.008, 0.180);
        self.mid.set_times(self.sr, 0.020, 0.006, 0.120);
        self.high.set_times(self.sr, 0.015, 0.004, 0.095);
        self.lvl_att = (-1.0 / (self.sr * 0.180)).exp();
        self.lvl_rel = (-1.0 / (self.sr * 0.650)).exp();
    }

    pub fn reset(&mut self) {
        self.crossover.reset();
        self.low.reset();
        self.mid.reset();
        self.high.reset();
        self.level_env = 0.08;
        self.level_gain = 1.0;
        self.level_target_cached = 1.0;
        self.ctrl_cnt = 0;
    }

    pub fn flush_states(&mut self) {
        self.crossover.flush_states();
        self.low.rms_sq = flush_denormal_fast(self.low.rms_sq);
        self.mid.rms_sq = flush_denormal_fast(self.mid.rms_sq);
        self.high.rms_sq = flush_denormal_fast(self.high.rms_sq);
        self.level_env = flush_denormal_fast(self.level_env);
    }

    /// Expose current mid-band gain for diagnostics/testing.
    pub fn mid_gain(&self) -> f32 {
        self.mid.gain_smooth
    }

    /// Expose current low-band gain for diagnostics/testing.
    pub fn low_gain(&self) -> f32 {
        self.low.gain_smooth
    }

    /// Expose current AGC leveling gain for diagnostics/testing.
    pub fn level_gain(&self) -> f32 {
        self.level_gain
    }

    /// `boost_amt` in `0.0..=1.0`, `leveling_amt` in `0.0..=1.0`.
    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32, boost_amt: f32, leveling_amt: f32) -> (f32, f32) {
        let mut out_l = l;
        let mut out_r = r;
        let update_ctrl = (self.ctrl_cnt & 31) == 0;
        self.ctrl_cnt = self.ctrl_cnt.wrapping_add(1);

        // 1. 3-band LR4 multiband Dynamic Boost
        if boost_amt > 1e-4 {
            let ((ll, lr), (ml, mr), (hl, hr)) = self.crossover.split(out_l, out_r);
            let (ll, lr) = self.low.process(ll, lr, boost_amt, update_ctrl);
            let (ml, mr) = self.mid.process(ml, mr, boost_amt, update_ctrl);
            let (hl, hr) = self.high.process(hl, hr, boost_amt, update_ctrl);
            out_l = ll + ml + hl;
            out_r = lr + mr + hr;
        } else {
            self.low.gain_smooth += (1.0 - self.low.gain_smooth) * 0.01;
            self.mid.gain_smooth += (1.0 - self.mid.gain_smooth) * 0.01;
            self.high.gain_smooth += (1.0 - self.high.gain_smooth) * 0.01;
        }

        // 2. Volume Leveling (slow AGC toward -16 dBFS nominal)
        if leveling_amt > 1e-4 {
            let peak = out_l.abs().max(out_r.abs());
            let c = if peak > self.level_env { self.lvl_att } else { self.lvl_rel };
            self.level_env = c * self.level_env + (1.0 - c) * peak;
            if update_ctrl {
                self.level_target_cached = if self.level_env > 0.004 {
                    let nom = 0.16_f32;
                    let ratio = (nom / self.level_env).clamp(0.45, 2.5);
                    1.0 + (ratio - 1.0) * leveling_amt
                } else {
                    1.0
                };
            }
            self.level_gain = self.level_gain * 0.9995 + self.level_target_cached * 0.0005;
            out_l *= self.level_gain;
            out_r *= self.level_gain;
        } else {
            // Smoothly return AGC gain to unity when Volume Leveling is turned off.
            self.level_target_cached = 1.0;
            self.level_gain += (1.0 - self.level_gain) * 0.005;
        }

        (out_l, out_r)
    }
}

/// 4x oversampled soft-knee true-peak stereo limiter with -0.3 dBTP (0.96605) ceiling
/// and strict NaN/Inf sanitization. Uses 6-tap Lagrange interpolation to accurately catch
/// inter-sample peaks (including fs/4 phase-shifted waves).
#[derive(Clone, Copy, Debug)]
pub struct SoftLimiter {
    gain: f32,
    att: f32,
    rel: f32,
    // 6-tap interpolation history (x[-5], x[-4], x[-3], x[-2], x[-1])
    hist_l: [f32; 5],
    hist_r: [f32; 5],
    pub gr_peak: f32,
}

impl SoftLimiter {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            gain: 1.0,
            att: 0.0,
            rel: 0.0,
            hist_l: [0.0; 5],
            hist_r: [0.0; 5],
            gr_peak: 0.0,
        };
        s.set_sample_rate(sample_rate);
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        self.att = (-1.0 / (sr * 0.0005)).exp(); // 0.5 ms ultra-fast catch
        self.rel = (-1.0 / (sr * 0.065)).exp();  // 65 ms smooth release
    }

    pub fn reset(&mut self) {
        self.gain = 1.0;
        self.hist_l = [0.0; 5];
        self.hist_r = [0.0; 5];
        self.gr_peak = 0.0;
    }

    #[inline(always)]
    fn true_peak_4x(h: [f32; 5], x0: f32) -> f32 {
        // Fast mathematical bound: L1 norm of 6-tap Lagrange weights is 1.453.
        // If max sample peak < 0.90 / 1.46 = 0.616, the interpolated true peak cannot exceed THRESH (0.90).
        let fast_max = h[0]
            .abs()
            .max(h[1].abs())
            .max(h[2].abs())
            .max(h[3].abs())
            .max(h[4].abs())
            .max(x0.abs());
        if fast_max < 0.616 {
            return fast_max;
        }
        // p0=x[-5], p1=x[-4], p2=x[-3], p3=x[-2], p4=x[-1], p5=x[0]
        let (p0, p1, p2, p3, p4, p5) = (h[0], h[1], h[2], h[3], h[4], x0);
        // Exact 6-tap Lagrange weights between p2 and p3 for t = 0.25, 0.50, 0.75 (4x oversampled)
        const W_25: [f32; 6] = [0.017578125, -0.119140625, 0.8935546875, 0.2978515625, -0.107421875, 0.017578125];
        const W_50: [f32; 6] = [0.01171875, -0.09765625, 0.5859375, 0.5859375, -0.09765625, 0.01171875];
        const W_75: [f32; 6] = [0.017578125, -0.107421875, 0.2978515625, 0.8935546875, -0.119140625, 0.017578125];

        let s25 = (W_25[0] * p0 + W_25[1] * p1 + W_25[2] * p2 + W_25[3] * p3 + W_25[4] * p4 + W_25[5] * p5).abs();
        let s50 = (W_50[0] * p0 + W_50[1] * p1 + W_50[2] * p2 + W_50[3] * p3 + W_50[4] * p4 + W_50[5] * p5).abs();
        let s75 = (W_75[0] * p0 + W_75[1] * p1 + W_75[2] * p2 + W_75[3] * p3 + W_75[4] * p4 + W_75[5] * p5).abs();

        x0.abs().max(p2.abs()).max(s25).max(s50).max(s75)
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, raw_l: f32, raw_r: f32) -> (f32, f32) {
        let l = sanitize_sample(raw_l);
        let r = sanitize_sample(raw_r);

        // 4x oversampled true-peak envelope detection centered on p2 = hist[2] (0.0625 ms @ 48 kHz)
        // so gain reduction aligns cleanly with the interpolated inter-sample peak!
        let aligned_l = self.hist_l[2];
        let aligned_r = self.hist_r[2];
        let tp_l = Self::true_peak_4x(self.hist_l, l);
        let tp_r = Self::true_peak_4x(self.hist_r, r);
        self.hist_l = [self.hist_l[1], self.hist_l[2], self.hist_l[3], self.hist_l[4], l];
        self.hist_r = [self.hist_r[1], self.hist_r[2], self.hist_r[3], self.hist_r[4], r];

        const THRESH: f32 = 0.90;
        let peak = tp_l.max(tp_r);
        let target = if peak > THRESH { THRESH / peak } else { 1.0 };
        let c = if target < self.gain { self.att } else { self.rel };
        self.gain = c * self.gain + (1.0 - c) * target;
        let gr = 1.0 - self.gain;
        if gr > self.gr_peak {
            self.gr_peak = gr;
        }
        (
            soft_clip_finite(aligned_l * self.gain).clamp(-TRUE_PEAK_CEILING, TRUE_PEAK_CEILING),
            soft_clip_finite(aligned_r * self.gain).clamp(-TRUE_PEAK_CEILING, TRUE_PEAK_CEILING),
        )
    }
}

#[inline(always)]
fn soft_clip_finite(x: f32) -> f32 {
    const KNEE: f32 = 0.80;
    const CEIL: f32 = TRUE_PEAK_CEILING;
    let ax = x.abs();
    if ax <= KNEE {
        x
    } else {
        let excess = (ax - KNEE) / (CEIL - KNEE);
        let shaped = KNEE + (CEIL - KNEE) * fast_tanh(excess);
        shaped.copysign(x)
    }
}

/// Smooth soft clipper: linear up to 0.80, asymptotic ceiling at -0.3 dBTP (0.96605).
#[inline(always)]
pub fn soft_clip(x: f32) -> f32 {
    soft_clip_finite(sanitize_sample(x))
}
