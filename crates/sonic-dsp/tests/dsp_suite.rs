use std::sync::Arc;
use std::thread;
use std::time::Instant;

use sonic_dsp::reverb::AmbienceReverb;
use sonic_dsp::{
    builtin_presets, flush_denormal, parse_autoeq_txt, parse_fac, sanitize_sample, AtomicParams,
    DspChain, DynamicProcessor, FilterKind, HadUpParams, KWeighting, LinkwitzRiley3Band,
    LinkwitzRiley4, SoftLimiter, StereoBiquad, DEFAULT_EQ_FREQS, NUM_EQ_BANDS, TRUE_PEAK_CEILING,
};

fn rms(buf: &[f32]) -> f32 {
    if buf.is_empty() {
        return 0.0;
    }
    let sum: f32 = buf.iter().map(|s| s * s).sum();
    (sum / buf.len() as f32).sqrt()
}

fn gen_sine_stereo(sr: f32, freq: f32, amp: f32, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * 2);
    let tau = std::f32::consts::TAU;
    for i in 0..frames {
        let s = (tau * freq * i as f32 / sr).sin() * amp;
        out.push(s);
        out.push(s);
    }
    out
}

// ============================================================
// Group 1: Biquad / Filter Math, Sample Rates, Stability (10)
// ============================================================

#[test]
fn biquad_identity_passes_exact_signal() {
    let mut f = StereoBiquad::identity();
    for i in 0..256 {
        let x = (i as f32 * 0.13).sin() * 0.7;
        let (l, r) = f.process_stereo(x, -x);
        assert!((l - x).abs() < 1e-6);
        assert!((r + x).abs() < 1e-6);
    }
}

#[test]
fn biquad_peak_boost_accuracy_1khz() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::Peak, 48_000.0, 1_000.0, 1.0, 6.0);
    let mag_center = f.magnitude_db(48_000.0, 1_000.0);
    let mag_far = f.magnitude_db(48_000.0, 100.0);
    assert!((mag_center - 6.0).abs() < 0.05, "center={mag_center}");
    assert!(mag_far.abs() < 0.25, "far={mag_far}");
}

#[test]
fn biquad_lowshelf_boosts_lows_not_highs() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::LowShelf, 48_000.0, 120.0, 0.707, 6.0);
    assert!(f.magnitude_db(48_000.0, 35.0) > 5.0);
    assert!(f.magnitude_db(48_000.0, 8_000.0).abs() < 0.2);
}

#[test]
fn biquad_highshelf_boosts_highs_not_lows() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::HighShelf, 48_000.0, 4_000.0, 0.707, -6.0);
    assert!(f.magnitude_db(48_000.0, 14_000.0) < -5.0);
    assert!(f.magnitude_db(48_000.0, 80.0).abs() < 0.2);
}

#[test]
fn biquad_highpass_attenuates_dc_and_sub() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::HighPass, 48_000.0, 120.0, 0.707, 0.0);
    assert!(f.magnitude_db(48_000.0, 20.0) < -28.0);
    assert!(f.magnitude_db(48_000.0, 2_000.0).abs() < 0.15);
}

#[test]
fn biquad_lowpass_attenuates_highs() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::LowPass, 48_000.0, 1_000.0, 0.707, 0.0);
    assert!(f.magnitude_db(48_000.0, 10_000.0) < -36.0);
    assert!(f.magnitude_db(48_000.0, 100.0).abs() < 0.15);
}

#[test]
fn biquad_allpass_has_unity_magnitude() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::AllPass, 48_000.0, 3_200.0, std::f32::consts::FRAC_1_SQRT_2, 0.0);
    for freq in [40.0, 220.0, 1_000.0, 3_200.0, 8_000.0, 16_000.0] {
        let m = f.magnitude_db(48_000.0, freq);
        assert!(m.abs() < 0.02, "allpass ripple at {freq} Hz: {m} dB");
    }
}

#[test]
fn biquad_stable_across_all_standard_sample_rates() {
    for &sr in &[44_100.0_f32, 48_000.0, 96_000.0, 192_000.0] {
        let mut f = StereoBiquad::identity();
        f.set_params(FilterKind::Peak, sr, 2_500.0, 2.0, 10.0);
        let mut buf = gen_sine_stereo(sr, 2_500.0, 0.25, 2048);
        for frame in buf.chunks_exact_mut(2) {
            let (l, r) = f.process_stereo(frame[0], frame[1]);
            assert!(l.is_finite() && r.is_finite(), "non-finite at sr={sr}");
            frame[0] = l;
            frame[1] = r;
        }
        assert!(rms(&buf) > 0.35, "expected boost at sr={sr}");
    }
}

#[test]
fn biquad_nyquist_and_dc_and_nan_params_stable() {
    let mut f = StereoBiquad::identity();
    f.set_params(FilterKind::Peak, 48_000.0, 24_000.0, 18.0, 12.0);
    let (l, r) = f.process_stereo(1.0, -1.0);
    assert!(l.is_finite() && r.is_finite());

    f.set_params(FilterKind::LowShelf, f32::NAN, f32::INFINITY, f32::NAN, f32::NEG_INFINITY);
    let (l2, r2) = f.process_stereo(0.5, 0.5);
    assert!(l2.is_finite() && r2.is_finite());
}

#[test]
fn denormal_flush_and_sanitize_sample() {
    assert_eq!(flush_denormal(1e-30), 0.0);
    assert_eq!(flush_denormal(-1e-25), 0.0);
    assert_eq!(flush_denormal(0.001), 0.001);
    assert_eq!(flush_denormal(f32::NAN), 0.0);
    assert_eq!(flush_denormal(f32::INFINITY), 0.0);
    assert_eq!(sanitize_sample(f32::NAN), 0.0);
    assert_eq!(sanitize_sample(f32::NEG_INFINITY), 0.0);
    assert_eq!(sanitize_sample(-0.42), -0.42);
}

// ============================================================
// Group 2: LR4 Crossovers, Multiband Dyn, 4x True-Peak (10)
// ============================================================

#[test]
fn lr4_two_way_crossover_sums_flat() {
    let sr = 48_000.0_f32;
    for &freq in &[80.0_f32, 220.0, 1_000.0, 3_200.0, 10_000.0] {
        let mut xo = LinkwitzRiley4::new(sr, 220.0);
        let inp = gen_sine_stereo(sr, freq, 0.5, 4096);
        let mut out = Vec::with_capacity(inp.len());
        for frame in inp.chunks_exact(2) {
            let ((ll, lr), (hl, hr)) = xo.split(frame[0], frame[1]);
            out.push(ll + hl);
            out.push(lr + hr);
        }
        let ratio = rms(&out[2048..]) / rms(&inp[2048..]);
        let db = 20.0 * ratio.log10();
        assert!(db.abs() < 0.15, "LR4 ripple at {freq} Hz: {db:.3} dB");
    }
}

#[test]
fn lr4_three_band_crossover_sums_flat() {
    let sr = 48_000.0_f32;
    for &freq in &[60.0_f32, 220.0, 800.0, 3_200.0, 9_500.0] {
        let mut xo = LinkwitzRiley3Band::new(sr, 220.0, 3_200.0);
        let inp = gen_sine_stereo(sr, freq, 0.5, 6144);
        let mut out = Vec::with_capacity(inp.len());
        for frame in inp.chunks_exact(2) {
            let ((ll, lr), (ml, mr), (hl, hr)) = xo.split(frame[0], frame[1]);
            out.push(ll + ml + hl);
            out.push(lr + mr + hr);
        }
        let ratio = rms(&out[4096..]) / rms(&inp[4096..]);
        let db = 20.0 * ratio.log10();
        assert!(db.abs() < 0.2, "LR4 3-band ripple at {freq} Hz: {db:.3} dB");
    }
}

#[test]
fn multiband_explosion_does_not_duck_mid_footsteps() {
    let sr = 48_000.0_f32;
    let mut dyn_quiet = DynamicProcessor::new(sr);
    let mut dyn_boom = DynamicProcessor::new(sr);
    let frames = 16_000;
    let tau = std::f32::consts::TAU;

    for i in 0..frames {
        let t = i as f32 / sr;
        let mid_step = (tau * 1_800.0 * t).sin() * 0.04;
        let boom = (tau * 65.0 * t).sin() * 0.85;
        let _ = dyn_quiet.process_stereo(mid_step, mid_step, 0.85, 0.0);
        let _ = dyn_boom.process_stereo(mid_step + boom, mid_step + boom, 0.85, 0.0);
    }
    let g_quiet = dyn_quiet.mid_gain();
    let g_boom = dyn_boom.mid_gain();
    let g_low = dyn_boom.low_gain();
    assert!(g_low < 0.9, "low band should control explosion, got {g_low:.3}");
    let duck_db = 20.0 * (g_boom / g_quiet).log10();
    assert!(duck_db.abs() < 1.0, "explosion ducked mid footsteps by {duck_db:.2} dB!");
}

#[test]
fn multiband_upward_lifts_quiet_footsteps() {
    let sr = 48_000.0_f32;
    let mut dp = DynamicProcessor::new(sr);
    let inp = gen_sine_stereo(sr, 2_000.0, 0.025, 16_000);
    let mut out = Vec::with_capacity(inp.len());
    for frame in inp.chunks_exact(2) {
        let (l, r) = dp.process_stereo(frame[0], frame[1], 0.9, 0.0);
        out.push(l);
        out.push(r);
    }
    let gain_db = 20.0 * (rms(&out[16_000..]) / rms(&inp[16_000..])).log10();
    assert!(gain_db > 3.0, "quiet mid footsteps should be lifted, got {gain_db:.2} dB");
}

#[test]
fn multiband_respects_silence_floor() {
    let sr = 48_000.0_f32;
    let mut dp = DynamicProcessor::new(sr);
    let inp = gen_sine_stereo(sr, 1_500.0, 0.0002, 16_000);
    for frame in inp.chunks_exact(2) {
        let _ = dp.process_stereo(frame[0], frame[1], 1.0, 0.5);
    }
    assert!((dp.mid_gain() - 1.0).abs() < 0.15, "silence floor should not boost noise: {}", dp.mid_gain());
}

#[test]
fn limiter_enforces_minus_0_3_dbtp_ceiling() {
    let mut lim = SoftLimiter::new(48_000.0);
    let inp = gen_sine_stereo(48_000.0, 1_000.0, 2.5, 4096);
    for frame in inp.chunks_exact(2) {
        let (l, r) = lim.process_stereo(frame[0], frame[1]);
        assert!(l.abs() <= TRUE_PEAK_CEILING + 1e-6, "L exceeded -0.3 dBTP: {l}");
        assert!(r.abs() <= TRUE_PEAK_CEILING + 1e-6, "R exceeded -0.3 dBTP: {r}");
    }
}

#[test]
fn limiter_catches_intersample_peaks_4x() {
    let mut lim = SoftLimiter::new(48_000.0);
    // 12 kHz (fs/4) phase-shifted by 45° creates inter-sample peaks ~1.414x sample peak
    let sr = 48_000.0_f32;
    let mut max_out = 0.0_f32;
    for i in 0..4096 {
        let s = (std::f32::consts::TAU * 12_000.0 * i as f32 / sr + std::f32::consts::FRAC_PI_4).sin() * 0.99;
        let (l, r) = lim.process_stereo(s, s);
        max_out = max_out.max(l.abs()).max(r.abs());
    }
    assert!(lim.gr_peak > 0.05, "4x true-peak detector should engage GR, got {}", lim.gr_peak);
    assert!(max_out <= TRUE_PEAK_CEILING + 1e-6);
}

#[test]
fn limiter_handles_extreme_1000_impulse_safely() {
    let mut lim = SoftLimiter::new(48_000.0);
    for &val in &[1000.0_f32, -1000.0, 1e9, -1e9, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0] {
        let (l, r) = lim.process_stereo(val, -val);
        assert!(l.is_finite() && r.is_finite(), "non-finite on impulse {val}");
        assert!(l.abs() <= TRUE_PEAK_CEILING + 1e-6 && r.abs() <= TRUE_PEAK_CEILING + 1e-6);
    }
}

#[test]
fn dsp_chain_full_chain_handles_nan_and_impulse() {
    let mut dsp = DspChain::new(48_000.0);
    dsp.apply_params(builtin_presets()[1].params.clone());
    dsp.snap_smoothers();
    let mut buf = vec![f32::NAN, f32::INFINITY, 1000.0, -1000.0, 0.1, -0.1, 0.0, 0.0];
    buf.resize(1024, 0.0);
    dsp.process_interleaved_stereo(&mut buf);
    assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= TRUE_PEAK_CEILING + 1e-6));
}

#[test]
fn k_weighting_attenuates_sub_and_lifts_presence() {
    let sr = 48_000.0_f32;
    let mut kw_low = KWeighting::new(sr);
    let mut kw_hi = KWeighting::new(sr);
    let low_in = gen_sine_stereo(sr, 30.0, 0.5, 8192);
    let hi_in = gen_sine_stereo(sr, 4_000.0, 0.5, 8192);
    let mut low_out = Vec::with_capacity(low_in.len());
    let mut hi_out = Vec::with_capacity(hi_in.len());
    for frame in low_in.chunks_exact(2) {
        let (l, r) = kw_low.process_stereo(frame[0], frame[1]);
        low_out.push(l);
        low_out.push(r);
    }
    for frame in hi_in.chunks_exact(2) {
        let (l, r) = kw_hi.process_stereo(frame[0], frame[1]);
        hi_out.push(l);
        hi_out.push(r);
    }
    assert!(rms(&low_out[8192..]) < rms(&low_in[8192..]) * 0.7);
    assert!(rms(&hi_out[8192..]) > rms(&hi_in[8192..]) * 1.4);
}

// ============================================================
// Group 3: Clarity/Bass, Surround, Crossfeed, Ambience (8)
// ============================================================

#[test]
fn bass_boost_increases_low_energy_and_harmonics() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.bass_boost = 0.85;
    dsp.apply_params(p);
    dsp.snap_smoothers();
    let inp = gen_sine_stereo(48_000.0, 75.0, 0.25, 4096);
    let mut out = inp.clone();
    dsp.process_interleaved_stereo(&mut out);
    assert!(rms(&out[2048..]) > rms(&inp[2048..]) * 1.25);
}

#[test]
fn clarity_boosts_high_frequency_energy() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.clarity = 0.85;
    dsp.apply_params(p);
    dsp.snap_smoothers();
    let inp = gen_sine_stereo(48_000.0, 6_500.0, 0.2, 4096);
    let mut out = inp.clone();
    dsp.process_interleaved_stereo(&mut out);
    assert!(rms(&out[2048..]) > rms(&inp[2048..]) * 1.25);
}

#[test]
fn surround_widens_stereo_difference() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.surround = 0.9;
    dsp.apply_params(p);
    dsp.snap_smoothers();
    let mut buf = Vec::with_capacity(4096 * 2);
    for i in 0..4096 {
        let t = i as f32 / 48_000.0;
        buf.push((std::f32::consts::TAU * 500.0 * t).sin() * 0.35);
        buf.push((std::f32::consts::TAU * 620.0 * t).sin() * 0.2);
    }
    let orig_side: f32 = buf.chunks_exact(2).map(|f| (f[0] - f[1]).abs()).sum();
    dsp.process_interleaved_stereo(&mut buf);
    let wet_side: f32 = buf.chunks_exact(2).map(|f| (f[0] - f[1]).abs()).sum();
    assert!(wet_side > orig_side * 1.4, "surround should widen side energy");
}

#[test]
fn surround_is_mono_compatible_on_centered_signal() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.surround = 1.0;
    dsp.apply_params(p);
    dsp.snap_smoothers();
    let inp = gen_sine_stereo(48_000.0, 1_000.0, 0.3, 4096);
    let mut out = inp.clone();
    dsp.process_interleaved_stereo(&mut out);
    let mono_out: Vec<f32> = out[2048..].chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect();
    let mono_in: Vec<f32> = inp[2048..].chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect();
    let db = 20.0 * (rms(&mono_out) / rms(&mono_in)).log10();
    assert!(db > -1.0 && db < 0.5, "mono sum lost energy: {db:.2} dB");
}

#[test]
fn crossfeed_bleeds_hard_panned_low_signal_to_opposite_ear() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.crossfeed = 1.0;
    dsp.apply_params(p);
    dsp.snap_smoothers();
    let mut buf = Vec::with_capacity(4096 * 2);
    for i in 0..4096 {
        let l = (std::f32::consts::TAU * 300.0 * i as f32 / 48_000.0).sin() * 0.5;
        buf.push(l);
        buf.push(0.0); // hard-left
    }
    dsp.process_interleaved_stereo(&mut buf);
    let r_energy: f32 = buf[2048..].chunks_exact(2).map(|f| f[1] * f[1]).sum::<f32>().sqrt();
    assert!(r_energy > 0.2, "crossfeed should bleed subtle signal to right ear, got {r_energy}");
}

#[test]
fn crossfeed_attenuates_high_frequencies_head_shadow() {
    let mut dsp_lo = DspChain::new(48_000.0);
    let mut dsp_hi = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.crossfeed = 1.0;
    dsp_lo.apply_params(p.clone());
    dsp_lo.snap_smoothers();
    dsp_hi.apply_params(p);
    dsp_hi.snap_smoothers();
    let mut b_lo = Vec::with_capacity(4096 * 2);
    let mut b_hi = Vec::with_capacity(4096 * 2);
    for i in 0..4096 {
        let t = i as f32 / 48_000.0;
        b_lo.push((std::f32::consts::TAU * 250.0 * t).sin() * 0.5);
        b_lo.push(0.0);
        b_hi.push((std::f32::consts::TAU * 6_000.0 * t).sin() * 0.5);
        b_hi.push(0.0);
    }
    dsp_lo.process_interleaved_stereo(&mut b_lo);
    dsp_hi.process_interleaved_stereo(&mut b_hi);
    let r_lo = rms(&b_lo[2048..].chunks_exact(2).map(|f| f[1]).collect::<Vec<_>>());
    let r_hi = rms(&b_hi[2048..].chunks_exact(2).map(|f| f[1]).collect::<Vec<_>>());
    assert!(r_lo > r_hi * 3.0, "head-shadow LP should attenuate high crossfeed: lo={r_lo} hi={r_hi}");
}

#[test]
fn ambience_tail_decays_smoothly_to_silence() {
    let mut rev = AmbienceReverb::new(48_000.0);
    let (l0, r0) = rev.process_stereo(0.8, 0.8, 0.7);
    assert!(l0.is_finite() && r0.is_finite());
    let mut early = 0.0_f32;
    let mut late = 0.0_f32;
    for i in 0..48_000 {
        let (l, r) = rev.process_stereo(0.0, 0.0, 0.7);
        let e = l.abs().max(r.abs());
        if (1200..4000).contains(&i) {
            early = early.max(e);
        }
        if i > 44_000 {
            late = late.max(e);
        }
    }
    assert!(early > 0.005, "reverb should produce audible early tail: {early}");
    assert!(late < early * 0.1, "reverb tail should decay cleanly: early={early} late={late}");
}

#[test]
fn loudness_match_brings_boosted_signal_closer_to_dry() {
    let sr = 48_000.0_f32;
    let mut dsp_raw = DspChain::new(sr);
    let mut dsp_match = DspChain::new(sr);
    let mut p = HadUpParams::default();
    p.master_gain_db = 9.0;
    p.loudness_match = false;
    dsp_raw.apply_params(p.clone());
    dsp_raw.snap_smoothers();
    p.loudness_match = true;
    dsp_match.apply_params(p);
    dsp_match.snap_smoothers();

    let inp = gen_sine_stereo(sr, 1_000.0, 0.12, 48_000);
    let mut out_raw = inp.clone();
    let mut out_match = inp.clone();
    dsp_raw.process_interleaved_stereo(&mut out_raw);
    dsp_match.process_interleaved_stereo(&mut out_match);
    let diff_raw = (rms(&out_raw[48_000..]) - rms(&inp[48_000..])).abs();
    let diff_match = (rms(&out_match[48_000..]) - rms(&inp[48_000..])).abs();
    assert!(diff_match < diff_raw * 0.4, "match should reduce loudness jump: raw={diff_raw} match={diff_match}");
}

// ============================================================
// Group 4: Smoothing, AtomicParams, Concurrency, Meters (7)
// ============================================================

#[test]
fn bypass_toggle_is_click_free() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = builtin_presets()[2].params.clone(); // Music
    dsp.apply_params(p.clone());
    dsp.snap_smoothers();
    let mut b1 = gen_sine_stereo(48_000.0, 440.0, 0.3, 1024);
    dsp.process_interleaved_stereo(&mut b1);
    let prev = b1[b1.len() - 2];

    p.enabled = false;
    dsp.apply_params(p);
    let mut b2 = gen_sine_stereo(48_000.0, 440.0, 0.3, 1024);
    dsp.process_interleaved_stereo(&mut b2);
    let step = (b2[0] - prev).abs();
    assert!(step < 0.25, "bypass transition stepped too sharply: {step}");
}

#[test]
fn gain_change_is_smoothed_over_samples() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    dsp.apply_params(p.clone());
    dsp.snap_smoothers();
    p.master_gain_db = 10.0;
    dsp.apply_params(p);
    let mut buf = vec![0.2_f32; 200];
    dsp.process_interleaved_stereo(&mut buf);
    assert!(buf[0].abs() < 0.25, "gain jumped instantly on sample 0: {}", buf[0]);
    assert!(buf[198].abs() > buf[0].abs(), "gain should ramp upward smoothly");
}

#[test]
fn atomic_params_clamps_nan_inf_and_out_of_range() {
    let mut bad = HadUpParams::default();
    bad.clarity = f32::NAN;
    bad.ambience = 99.0;
    bad.surround = -5.0;
    bad.dynamic_boost = f32::INFINITY;
    bad.bass_boost = f32::NEG_INFINITY;
    bad.filter_q = 0.001;
    bad.crossfeed = 42.0;
    bad.master_gain_db = 999.0;
    bad.eq_gains_db[0] = f32::NAN;
    bad.eq_gains_db[1] = 50.0;
    bad.eq_kinds[2] = FilterKind::HighShelf;

    let a = AtomicParams::new(&bad);
    let loaded = a.load();
    assert_eq!(loaded.clarity, 0.0);
    assert_eq!(loaded.ambience, 1.0);
    assert_eq!(loaded.surround, 0.0);
    assert_eq!(loaded.dynamic_boost, 0.0);
    assert_eq!(loaded.bass_boost, 0.0);
    assert_eq!(loaded.filter_q, 0.25);
    assert_eq!(loaded.crossfeed, 1.0);
    assert_eq!(loaded.master_gain_db, 12.0);
    assert_eq!(loaded.eq_gains_db[0], 0.0);
    assert_eq!(loaded.eq_gains_db[1], 12.0);
    assert_eq!(loaded.eq_kinds[2], FilterKind::HighShelf);
}

#[test]
fn per_band_q_changes_single_band_independently() {
    let mut wide = HadUpParams::default();
    wide.eq_gains_db[4] = 6.0;
    wide.eq_qs[4] = 0.5;

    let mut narrow = wide.clone();
    narrow.eq_qs[4] = 4.0;

    let mut d_wide = DspChain::new(48_000.0);
    d_wide.apply_params(wide);
    let mut d_narrow = DspChain::new(48_000.0);
    d_narrow.apply_params(narrow);

    // Off-center frequency (1.5x center of band 4 = ~1207 Hz): wide Q retains more boost than narrow Q
    let g_wide = d_wide.eq_only_response_db(1207.0);
    let g_narrow = d_narrow.eq_only_response_db(1207.0);
    assert!(g_wide > g_narrow + 1.0, "expected wide Q ({g_wide:.2} dB) > narrow Q ({g_narrow:.2} dB)");
}

#[test]
fn tpt_svf_rapid_sweep_stays_click_free_and_finite() {
    use sonic_dsp::StereoSvf;
    let mut svf = StereoSvf::identity();
    svf.set_params(FilterKind::Peak, 48_000.0, 400.0, 2.0, 0.0);
    let mut max_delta = 0.0_f32;
    let mut prev = 0.0_f32;
    for i in 0..48_000 {
        if i % 64 == 0 {
            let phase = (i as f32) / 48_000.0;
            let f = 120.0 + (12_000.0 - 120.0) * (0.5 + 0.5 * (phase * 18.0).sin());
            let g = 10.0 * (phase * 12.0).cos();
            svf.set_params(FilterKind::Peak, 48_000.0, f, 2.2, g);
        }
        let x = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.25;
        let (y, _) = svf.process_stereo(x, x);
        assert!(y.is_finite(), "SVF produced non-finite output at sample {i}");
        assert!(y.abs() < 4.0, "SVF blew up to {y} at sample {i}");
        if i > 200 {
            max_delta = max_delta.max((y - prev).abs());
        }
        prev = y;
    }
    assert!(max_delta < 0.35, "SVF sweep showed excessive discontinuity delta={max_delta}");
}

#[test]
fn tpt_svf_matches_exact_magnitude_across_types() {
    use sonic_dsp::StereoSvf;
    let mut svf = StereoSvf::identity();
    svf.set_params(FilterKind::Peak, 48_000.0, 1_000.0, 1.4, 6.0);
    assert!((svf.magnitude_db(48_000.0, 1_000.0) - 6.0).abs() < 0.05);
    assert!(svf.magnitude_db(48_000.0, 40.0).abs() < 0.1);

    svf.set_params(FilterKind::LowShelf, 48_000.0, 120.0, 0.707, 6.0);
    assert!((svf.magnitude_db(48_000.0, 20.0) - 6.0).abs() < 0.15);
    assert!(svf.magnitude_db(48_000.0, 10_000.0).abs() < 0.1);

    svf.set_params(FilterKind::HighShelf, 48_000.0, 6_000.0, 0.707, 6.0);
    assert!((svf.magnitude_db(48_000.0, 18_000.0) - 6.0).abs() < 0.2);
    assert!(svf.magnitude_db(48_000.0, 100.0).abs() < 0.1);
}

#[test]
fn atomic_params_100k_concurrent_stress() {
    let atomics = Arc::new(AtomicParams::new(&HadUpParams::default()));
    let a_w = atomics.clone();
    let a_r = atomics.clone();

    let writer = thread::spawn(move || {
        for i in 0..100_000u32 {
            let mut p = HadUpParams::default();
            p.clarity = (i % 100) as f32 / 100.0;
            p.eq_gains_db[0] = ((i % 24) as f32) - 12.0;
            p.eq_kinds[0] = FilterKind::EQ_TYPES[(i as usize) % 4];
            a_w.store(&p);
        }
    });

    let reader = thread::spawn(move || {
        for _ in 0..100_000u32 {
            let p = a_r.load();
            assert!(p.clarity.is_finite() && (0.0..=1.0).contains(&p.clarity));
            assert!(p.eq_gains_db[0].is_finite() && (-12.0..=12.0).contains(&p.eq_gains_db[0]));
        }
    });

    writer.join().unwrap();
    reader.join().unwrap();
    assert!(atomics.version() >= 100_000);
}

#[test]
fn meters_report_accurate_input_and_output_peaks() {
    let mut dsp = DspChain::new(48_000.0);
    dsp.apply_params(HadUpParams::default());
    dsp.snap_smoothers();
    let mut buf = vec![0.0_f32; 512];
    buf[100] = 0.42;
    buf[101] = -0.73;
    let (in_l, in_r, out_l, out_r, _gr) = dsp.process_interleaved_stereo(&mut buf);
    assert!((in_l - 0.42).abs() < 1e-4);
    assert!((in_r - 0.73).abs() < 1e-4);
    assert!(out_l > 0.35 && out_r > 0.65);
}

#[test]
fn per_band_filter_types_change_eq_response() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.eq_freqs[0] = 120.0;
    p.eq_kinds[0] = FilterKind::HighPass;
    dsp.apply_params(p);
    let db_low = dsp.total_eq_response_db(25.0);
    let db_mid = dsp.total_eq_response_db(2_000.0);
    assert!(db_low < -20.0, "HighPass band should cut 25 Hz: {db_low}");
    assert!(db_mid.abs() < 0.5, "HighPass should leave 2 kHz flat: {db_mid}");
}

#[test]
fn eq_disabled_flattens_all_bands_including_highpass() {
    let mut dsp = DspChain::new(48_000.0);
    let mut p = HadUpParams::default();
    p.eq_enabled = false;
    p.eq_kinds[0] = FilterKind::HighPass;
    p.eq_gains_db = [12.0; NUM_EQ_BANDS];
    dsp.apply_params(p);
    assert!(dsp.total_eq_response_db(1_000.0).abs() < 0.05);
}

// ============================================================
// Group 5: Preset Validation, Real .fac, Fuzzing, AutoEq (6)
// ============================================================

#[test]
fn builtin_presets_are_all_valid_and_in_range() {
    let presets = builtin_presets();
    assert_eq!(presets.len(), 3);
    for p in &presets {
        assert!(!p.id.is_empty() && !p.name.is_empty());
        assert!((0.0..=1.0).contains(&p.params.clarity));
        assert!((0.0..=1.0).contains(&p.params.dynamic_boost));
        assert!((0.0..=1.0).contains(&p.params.bass_boost));
        assert!(p.params.eq_gains_db.iter().all(|g| g.is_finite() && (-12.0..=12.0).contains(g)));
        assert_eq!(p.params.eq_freqs.len(), NUM_EQ_BANDS);
        assert!(p.params.eq_freqs[0] == DEFAULT_EQ_FREQS[0]);
    }
}

#[test]
fn parse_backed_up_airpods_pro_fps_fac_if_present() {
    let path = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap()
        .join("HadUp\\presets\\AirPods Pro FPS.fac");
    if path.exists() {
        let text = std::fs::read_to_string(&path).expect("read AirPods Pro FPS.fac");
        let p = parse_fac(&text).expect("parse real .fac");
        assert_eq!(p.name, "AirPods Pro FPS");
        assert!((p.params.clarity - 55.0 / 127.0).abs() < 1e-4);
        assert!((p.params.dynamic_boost - 75.0 / 127.0).abs() < 1e-4);
        assert_eq!(p.params.eq_gains_db[6], 4.0);
    }
}

#[test]
fn malformed_fac_fuzz_never_panics() {
    let garbage = [
        "",
        "not a fac",
        "CLASS1\n\n",
        "CLASS1 : X\n9: V\n   \n",
        "CLASS1 : X\n9: V\nBad\nNaN: Main 0\nInf: Main 4\nBand 999\nNaN: CF\n-999: Boost/Cut\n",
        "CLASS1 : X\n9: V\nWide\nBand -1\n1e30: CF\n99999: Main 1\n",
    ];
    for g in garbage {
        let _ = parse_fac(g);
    }
}

#[test]
fn parse_autoeq_txt_standard_profile() {
    let txt = "\
# AutoEq AirPods Pro 2
Preamp: -4.2 dB
Filter 1: ON LSC Fc 105 Hz Gain 3.5 dB Q 0.70
Filter 2: ON PK Fc 250 Hz Gain -2.0 dB Q 1.41
Filter 3: ON HSC Fc 10000 Hz Gain 2.5 dB Q 0.70
Filter 4: OFF PK Fc 500 Hz Gain 6.0 dB Q 2.0
";
    let p = parse_autoeq_txt(txt, "AirPods Pro Harman").expect("parse AutoEq");
    assert_eq!(p.name, "AirPods Pro Harman");
    assert!((p.params.master_gain_db - (-4.2)).abs() < 1e-3);
    assert_eq!(p.params.eq_kinds[0], FilterKind::LowShelf);
    assert_eq!(p.params.eq_kinds[1], FilterKind::Peak);
    assert_eq!(p.params.eq_kinds[2], FilterKind::HighShelf);
    assert!((p.params.eq_gains_db[0] - 3.5).abs() < 1e-3);
    assert!((p.params.eq_gains_db[2] - 2.5).abs() < 1e-3);
}

#[test]
fn parse_autoeq_txt_handles_more_than_10_bands() {
    let mut txt = String::from("Preamp: -2.0 dB\n");
    for i in 1..=14 {
        txt.push_str(&format!("Filter {i}: ON PK Fc {} Hz Gain {} dB Q 1.4\n", 50 * i, (i as f32 - 7.0) * 1.1));
    }
    let p = parse_autoeq_txt(&txt, "14-Band").expect("parse 14-band AutoEq");
    assert!(p.params.eq_freqs.windows(2).all(|w| w[0] <= w[1]), "frequencies must stay sorted");
}

#[test]
fn parse_autoeq_unicode_name_and_empty_err() {
    assert!(parse_autoeq_txt("just comments\n# nothing", "Empty").is_err());
    let p = parse_autoeq_txt("Filter 1: ON HP Fc 40 Hz Q 0.7\n", "🎧 Studio Café العربية")
        .expect("unicode name");
    assert_eq!(p.params.eq_kinds[0], FilterKind::HighPass);
    assert!(p.name.contains("Café"));
}

#[test]
fn parse_autoeq_supports_lowpass_filter() {
    let txt = "Preamp: -1.0 dB\nFilter 1: ON LP Fc 12000 Hz Q 0.707\n";
    let p = parse_autoeq_txt(txt, "LP Test").expect("LP filter should parse");
    assert_eq!(p.params.eq_kinds[0], FilterKind::LowPass);
    assert!((p.params.eq_freqs[0] - 12_000.0).abs() < 1.0);
}

// ============================================================
// Group 8 (DSP side): Soak & Throughput (2)
// ============================================================

#[test]
fn sixty_second_simulated_audio_soak() {
    let sr = 48_000.0_f32;
    let mut dsp = DspChain::new(sr);
    let mut p = builtin_presets()[1].params.clone();
    p.loudness_match = true;
    dsp.apply_params(p);
    dsp.snap_smoothers();

    let block_frames = 480; // 10 ms block
    let mut buf = vec![0.0_f32; block_frames * 2];
    let total_blocks = 6_000; // 60 seconds @ 10 ms/block
    let tau = std::f32::consts::TAU;
    let t0 = Instant::now();
    for b in 0..total_blocks {
        for i in 0..block_frames {
            let s_idx = b * block_frames + i;
            let t = s_idx as f32 / sr;
            let s = (tau * 110.0 * t).sin() * 0.25 + (tau * 2_400.0 * t).sin() * 0.08;
            buf[i * 2] = s;
            buf[i * 2 + 1] = s * 0.95;
        }
        dsp.process_interleaved_stereo(&mut buf);
        if b % 500 == 0 {
            assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= TRUE_PEAK_CEILING + 1e-6));
        }
    }
    let elapsed = t0.elapsed();
    let rt_ratio = 60.0 / elapsed.as_secs_f32();
    println!("60s soak finished in {elapsed:.3?} ({rt_ratio:.1}x realtime)");
}

#[test]
fn presets_stay_faithful_reverb_free_and_low_distortion() {
    let presets = builtin_presets();
    let normal = presets.iter().find(|p| p.id == "normal").unwrap();
    let gaming = presets.iter().find(|p| p.id == "gaming").unwrap();
    let music = presets.iter().find(|p| p.id == "music").unwrap();

    // No preset should smear studio mixes/footsteps with synthetic reverb.
    for p in &presets {
        assert_eq!(p.params.ambience, 0.0, "{} should have zero ambience reverb", p.id);
    }

    // Normal must stay transparent: flat EQ, no surround smear, no dynamics crushing.
    assert!(normal.params.eq_gains_db.iter().all(|g| g.abs() < 1e-6));
    assert_eq!(normal.params.surround, 0.0);
    assert_eq!(normal.params.dynamic_boost, 0.0);
    assert!(normal.params.clarity <= 0.1 && normal.params.bass_boost <= 0.1);

    // Music & Gaming must stay gentle (no extreme +3..+4 dB stacks).
    assert!(music.params.eq_gains_db.iter().all(|g| g.abs() <= 2.0));
    assert_eq!(music.params.crossfeed, 0.0);
    assert!(gaming.params.eq_gains_db.iter().all(|g| g.abs() <= 2.5));

    // Check total response deviation of Normal stays within +-0.6 dB across 60 Hz..12 kHz.
    let mut dsp = DspChain::new(44_100.0);
    dsp.apply_params(normal.params.clone());
    dsp.snap_smoothers();
    for f in [60.0, 120.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 12_000.0] {
        let db = dsp.total_eq_response_db(f);
        assert!(db.abs() <= 0.6, "normal deviated {db:.2} dB at {f} Hz");
    }

    // Verify Normal preserves 1 kHz amplitude (<0.2 dB) and sine crest factor (<1% THD coloration).
    let inp = gen_sine_stereo(44_100.0, 1_000.0, 0.35, 8192);
    let mut out = inp.clone();
    dsp.process_interleaved_stereo(&mut out);
    let in_rms = rms(&inp[4096..]);
    let out_rms = rms(&out[4096..]);
    let normal_delta_db = 20.0 * (out_rms / in_rms).log10();
    assert!(normal_delta_db.abs() < 0.2, "normal shifted 1 kHz level by {normal_delta_db:.3} dB");
    let peak_in = inp[4096..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    let peak_out = out[4096..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    let crest_err = ((peak_out / out_rms) - (peak_in / in_rms)).abs() / (peak_in / in_rms);
    assert!(crest_err < 0.01, "normal distorted 1 kHz crest factor by {:.2}%", crest_err * 100.0);

    // Ensure Music stays subtle on 1 kHz sine as well (no harsh exciter buzz).
    let mut dsp_m = DspChain::new(44_100.0);
    dsp_m.apply_params(music.params.clone());
    dsp_m.snap_smoothers();
    let mut out_m = inp.clone();
    dsp_m.process_interleaved_stereo(&mut out_m);
    let out_m_rms = rms(&out_m[4096..]);
    let delta_db = 20.0 * (out_m_rms / in_rms).log10();
    assert!(delta_db.abs() < 1.5, "music shifted 1 kHz loudness by {delta_db:.2} dB");
}
