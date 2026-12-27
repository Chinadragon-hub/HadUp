use std::time::Duration;

use sonic_engine::{
    compute_drift_skip, compute_drift_skip_ms, is_safe_route_output, is_virtual_cable_name,
    match_device_by_name, pick_safe_render_device, sanitize_buffer_inplace, AudioDeviceInfo,
    AudioEngine, DeviceList, EngineConfig, EngineMode, RateAdjuster, SpectrumAnalyzer,
    SpectrumState, StereoResampler, FFT_SIZE, NUM_BINS,
};
use sonic_dsp::{AtomicParams, HadUpParams};
use std::sync::Arc;

fn sample_devices() -> DeviceList {
    DeviceList {
        render: vec![
            AudioDeviceInfo {
                id: "cab-in".into(),
                name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                is_default: false,
                is_virtual_cable: true,
            },
            AudioDeviceInfo {
                id: "realtek".into(),
                name: "Speakers (Realtek(R) Audio)".into(),
                is_default: true,
                is_virtual_cable: false,
            },
            AudioDeviceInfo {
                id: "airpods".into(),
                name: "Headphones (AirPods Pro 🎧)".into(),
                is_default: false,
                is_virtual_cable: false,
            },
        ],
        capture: vec![
            AudioDeviceInfo {
                id: "cab-out".into(),
                name: "CABLE Output (VB-Audio Virtual Cable)".into(),
                is_default: false,
                is_virtual_cable: true,
            },
        ],
    }
}

#[test]
fn virtual_cable_detection_catches_all_loopback_names() {
    assert!(is_virtual_cable_name("CABLE Input (VB-Audio Virtual Cable)"));
    assert!(is_virtual_cable_name("FxSound Audio Enhancer"));
    assert!(is_virtual_cable_name("VoiceMeeter Input (VB-Audio)"));
    assert!(is_virtual_cable_name("My Virtual Speaker"));
    assert!(!is_virtual_cable_name("Headphones (AirPods Pro)"));
    assert!(!is_virtual_cable_name("Speakers (Realtek(R) Audio)"));
    assert!(!is_virtual_cable_name("JBL Go 3 Stereo"));
}

#[test]
fn anti_feedback_rejects_virtual_cable_and_picks_real_device() {
    let devs = sample_devices();
    assert!(!is_safe_route_output(Some("cab-in"), &devs));
    assert!(!is_safe_route_output(Some("missing"), &devs));
    assert!(!is_safe_route_output(None, &devs));
    assert!(is_safe_route_output(Some("airpods"), &devs));
    assert_eq!(pick_safe_render_device(&devs, Some("cab-in")).as_deref(), Some("realtek"));
    assert_eq!(pick_safe_render_device(&devs, Some("airpods")).as_deref(), Some("airpods"));
}

#[test]
fn unicode_and_emoji_device_matching() {
    let devs = sample_devices();
    let found = match_device_by_name(&devs.render, "airpods pro 🎧").expect("emoji match");
    assert_eq!(found.id, "airpods");
    assert!(match_device_by_name(&devs.render, "   ").is_none());
}

#[test]
fn ring_buffer_drift_cap_skips_aligned_frames() {
    assert_eq!(compute_drift_skip(500, 960), None);
    assert_eq!(compute_drift_skip(11_520, 960), None);
    let skip = compute_drift_skip(14_001, 960).expect("should skip stale frames");
    assert_eq!(skip % 2, 0, "skip must preserve stereo frame alignment");
    assert!(14_001 - skip <= 960 * 4 + 1);
}

#[test]
fn stereo_resampler_passthrough_is_bit_exact() {
    let mut r = StereoResampler::new(44_100, 44_100);
    assert!(r.is_passthrough());
    let inp = vec![0.1, -0.2, 0.3, -0.4, 0.5, -0.6];
    let mut out = Vec::new();
    r.process_interleaved(&inp, &mut out);
    assert_eq!(out, inp);
}

#[test]
fn stereo_resampler_48k_to_44k1_preserves_rate_and_pitch() {
    let mut r = StereoResampler::new(48_000, 44_100);
    assert!(!r.is_passthrough());
    let frames_in = 48_000usize;
    let freq = 1_000.0_f32;
    let mut inp = Vec::with_capacity(frames_in * 2);
    for i in 0..frames_in {
        let s = (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin() * 0.5;
        inp.push(s);
        inp.push(-s);
    }
    let mut out = Vec::new();
    r.process_interleaved(&inp, &mut out);
    let frames_out = out.len() / 2;
    // Allow 48-tap sinc kernel priming (~44 output frames = 1.0 ms) at start of stream.
    assert!(
        (frames_out as i64 - 44_100).abs() < 64,
        "expected ~44100 output frames from 48000 input, got {frames_out}"
    );
    assert!(out.iter().all(|s| s.is_finite() && s.abs() < 0.6));
    // Verify pitch via zero-crossing count on left channel over middle 0.5s (500 cycles = 1000 crossings).
    let mid_start = 10_000 * 2;
    let mid_end = (10_000 + 22_050) * 2;
    let mut zc = 0usize;
    for k in (mid_start..mid_end - 2).step_by(2) {
        if out[k] <= 0.0 && out[k + 2] > 0.0 {
            zc += 1;
        }
    }
    assert!(
        (zc as i32 - 500).abs() <= 2,
        "expected ~500 rising zero crossings (1000 Hz), got {zc}"
    );
}

#[test]
fn nan_output_sanitizer_cleans_bad_samples() {
    let mut buf = vec![0.1, f32::NAN, -0.2, f32::INFINITY, f32::NEG_INFINITY, 0.5];
    let fixed = sanitize_buffer_inplace(&mut buf);
    assert_eq!(fixed, 3);
    assert!(buf.iter().all(|s| s.is_finite()));
    assert_eq!(buf[0], 0.1);
    assert_eq!(buf[5], 0.5);
}

#[test]
fn fft_detects_60hz_1khz_and_8khz_peaks_in_order() {
    let peak_bin_for = |freq: f32| -> usize {
        let state = SpectrumState::new();
        let mut an = SpectrumAnalyzer::new(48_000.0);
        let mut buf = Vec::with_capacity(12_000);
        for i in 0..6_000 {
            let s = (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin() * 0.7;
            buf.push(s);
            buf.push(s);
        }
        an.push_interleaved(&buf, &state);
        let bins = state.read();
        let (idx, &mag) = bins
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        assert!(mag > 0.55, "expected strong peak at {freq} Hz, got bin {idx}/{NUM_BINS} mag={mag}");
        idx
    };

    let b60 = peak_bin_for(60.0);
    let b1k = peak_bin_for(1_000.0);
    let b8k = peak_bin_for(8_000.0);
    assert!(b60 < b1k && b1k < b8k, "expected ascending bins: {b60} < {b1k} < {b8k}");
}

#[test]
fn rapid_start_stop_restart_x20_no_deadlock() {
    let params = Arc::new(AtomicParams::new(&HadUpParams::default()));
    let post = Arc::new(SpectrumState::new());
    let pre = Arc::new(SpectrumState::new());
    let mut engine = AudioEngine::new_with_pre(params, post, pre);

    for i in 0..20 {
        engine.start(EngineConfig {
            mode: if i % 2 == 0 { EngineMode::LoopbackMonitor } else { EngineMode::EnhanceRoute },
            capture_device_id: None,
            render_device_id: Some("nonexistent-device-id-for-fast-test".into()),
            buffer_ms: 15,
        });
        std::thread::sleep(Duration::from_millis(8));
        engine.stop();
    }
    assert!(!engine.is_running());
}

#[test]
fn pre_and_post_spectrum_states_are_independent() {
    let pre = SpectrumState::new();
    let post = SpectrumState::new();
    let mut a = [0.0_f32; NUM_BINS];
    let mut b = [0.0_f32; NUM_BINS];
    a[5] = 0.8;
    b[25] = 0.9;
    pre.write(&a);
    post.write(&b);
    assert!((pre.read()[5] - 0.8).abs() < 1e-4);
    assert!((post.read()[5]).abs() < 1e-4);
    assert!((post.read()[25] - 0.9).abs() < 1e-4);
}

#[test]
fn drift_skip_ms_caps_latency_at_buffer_ms_60() {
    let sr = 48_000usize;
    let needed = 5_760usize; // 60 ms stereo @ 48 kHz
    // At 60 ms buffer, cap is 2*60+40 = 160 ms (15,360 samples) — NOT 720 ms!
    assert_eq!(compute_drift_skip_ms(14_000, needed, sr, 60), None);
    let skip = compute_drift_skip_ms(24_001, needed, sr, 60).expect("should trim excess lag");
    assert_eq!(skip % 2, 0, "must keep stereo frame alignment");
    let remaining = 24_001 - skip;
    assert!(
        remaining <= needed * 2 + 1,
        "remaining {remaining} exceeded 2x render block ({})",
        needed * 2 + 1
    );
}

#[test]
fn resampler_anti_aliasing_attenuates_above_nyquist() {
    let mut r = StereoResampler::new(48_000, 44_100);
    // Drive a 23 kHz sine (above 22.05 kHz Nyquist for 44.1 kHz output!)
    let mut inp = Vec::with_capacity(9_600 * 2);
    for i in 0..9_600 {
        let s = (std::f32::consts::TAU * 23_000.0 * i as f32 / 48_000.0).sin() * 0.5;
        inp.push(s);
        inp.push(s);
    }
    let mut out = Vec::new();
    r.process_interleaved(&inp, &mut out);
    let tail = &out[out.len() / 2..];
    let rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
    let in_rms = 0.5_f32 / std::f32::consts::SQRT_2;
    let atten_db = 20.0 * (rms / in_rms).max(1e-6).log10();
    assert!(
        atten_db < -12.0,
        "expected strong anti-aliasing attenuation at 23 kHz, got {atten_db:.2} dB"
    );
}

#[test]
fn fft_4096_separates_55hz_and_95hz_bass_peaks() {
    assert_eq!(FFT_SIZE, 4096);
    let peak_bin_for = |freq: f32| -> usize {
        let state = SpectrumState::new();
        let mut an = SpectrumAnalyzer::new(48_000.0);
        let mut buf = Vec::with_capacity(12_000);
        for i in 0..6_000 {
            let s = (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin() * 0.7;
            buf.push(s);
            buf.push(s);
        }
        an.push_interleaved(&buf, &state);
        state
            .read()
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0
    };
    let b55 = peak_bin_for(55.0);
    let b95 = peak_bin_for(95.0);
    assert!(b55 < b95, "expected 55 Hz bin ({b55}) < 95 Hz bin ({b95})");
}

#[test]
fn rate_adjuster_steers_clock_drift_smoothly_and_bounds_ratio() {
    let mut adj = RateAdjuster::new(4_800);
    // Steady near target -> deadband keeps ratio at 1.0
    assert!((adj.update(4_820) - 1.0).abs() < 1e-6);
    // Buffer overflowing -> ratio > 1.0 (capture trims slightly)
    let mut r_high = 1.0;
    for _ in 0..40 {
        r_high = adj.update(9_600);
    }
    assert!(r_high > 1.0001 && r_high <= 1.0031, "unexpected high ratio {r_high}");
    // Buffer starving -> ratio < 1.0 (capture expands slightly)
    let mut r_low = 1.0;
    for _ in 0..80 {
        r_low = adj.update(1_000);
    }
    assert!(r_low < 0.9999 && r_low >= 0.9969, "unexpected low ratio {r_low}");
    // Reset clears accumulated integral and returns cleanly to unity ratio
    adj.reset();
    assert!((adj.ratio() - 1.0).abs() < 1e-9);
    assert!((adj.update(4_800) - 1.0).abs() < 1e-9);
}

#[test]
fn query_safe_buffer_ms_respects_hardware_period() {
    let safe = sonic_engine::query_safe_buffer_ms(None, 10);
    assert!((10..=40).contains(&safe), "unexpected safe buffer_ms={safe}");
    let kept = sonic_engine::query_safe_buffer_ms(None, 60);
    assert_eq!(kept, 60);
}

#[test]
fn query_shared_engine_period_returns_sane_constraints_if_supported() {
    if let Some(p) = sonic_engine::query_shared_engine_period(None) {
        assert!(p.sample_rate >= 8_000 && p.sample_rate <= 192_000);
        assert!(p.min_frames > 0 && p.min_frames <= p.default_frames);
        assert!(p.default_frames <= p.max_frames);
        assert!(p.fundamental_frames > 0);
        assert!((1..=40).contains(&p.min_ms()));
    }
}

#[test]
fn auto_route_prefers_new_bluetooth_and_falls_back_on_disconnect() {
    use std::collections::HashSet;
    use sonic_engine::{choose_auto_route_target, find_vbcable_render_device, is_hands_free_name, AudioDeviceInfo, DeviceList};

    let realtek = AudioDeviceInfo {
        id: "realtek".into(),
        name: "Speakers (Realtek(R) Audio)".into(),
        is_default: false,
        is_virtual_cable: false,
    };
    // Real Windows topology: CABLE In 16ch sorts BEFORE CABLE Input!
    let cable_16ch = AudioDeviceInfo {
        id: "cable_16ch".into(),
        name: "CABLE In 16ch (VB-Audio Virtual Cable)".into(),
        is_default: false,
        is_virtual_cable: true,
    };
    let cable = AudioDeviceInfo {
        id: "cable".into(),
        name: "CABLE Input (VB-Audio Virtual Cable)".into(),
        is_default: true,
        is_virtual_cable: true,
    };
    // Real Windows AirPods Pro topology: Hands-Free HFP + stereo A2DP Headphones
    let airpods_hfp = AudioDeviceInfo {
        id: "airpods_hfp".into(),
        name: "Headset (AirPods Pro #8 Hands-Free)".into(),
        is_default: false,
        is_virtual_cable: false,
    };
    let airpods = AudioDeviceInfo {
        id: "airpods".into(),
        name: "Headphones (AirPods Pro #8)".into(),
        is_default: false,
        is_virtual_cable: false,
    };
    assert!(is_hands_free_name(&airpods_hfp.name));
    assert!(!is_hands_free_name(&airpods.name));

    // Baseline: only Realtek + VB-Cable present
    let prev: HashSet<String> = ["realtek".to_string()].into_iter().collect();
    let devs_bt = DeviceList {
        render: vec![realtek.clone(), cable_16ch.clone(), airpods_hfp.clone(), cable.clone(), airpods.clone()],
        capture: vec![],
    };
    // MUST pick CABLE Input, NOT CABLE In 16ch!
    assert_eq!(find_vbcable_render_device(&devs_bt).unwrap().id, "cable");

    // AirPods Pro connects (both HFP & Stereo!) -> MUST auto-route to stereo Headphones, NEVER Hands-Free!
    let target = choose_auto_route_target(&prev, &devs_bt, Some("realtek")).unwrap();
    assert_eq!(target.id, "airpods");

    // Now AirPods Pro disconnects while currently selected -> MUST fall back cleanly to Realtek!
    let prev_with_bt: HashSet<String> = ["realtek".to_string(), "airpods".to_string()].into_iter().collect();
    let devs_unplugged = DeviceList {
        render: vec![realtek.clone(), cable_16ch.clone(), cable.clone()],
        capture: vec![],
    };
    let fb = choose_auto_route_target(&prev_with_bt, &devs_unplugged, Some("airpods")).unwrap();
    assert_eq!(fb.id, "realtek");

    // Stable state -> returns None
    assert!(choose_auto_route_target(&prev_with_bt, &devs_bt, Some("airpods")).is_none());
}

#[test]
fn stale_disconnected_bt_id_falls_back_to_realtek_never_cable() {
    let devs = DeviceList {
        render: vec![
            AudioDeviceInfo {
                id: "realtek".into(),
                name: "Speakers (Realtek(R) Audio)".into(),
                is_default: false,
                is_virtual_cable: false,
            },
            AudioDeviceInfo {
                id: "cable_16ch".into(),
                name: "CABLE In 16ch (VB-Audio Virtual Cable)".into(),
                is_default: false,
                is_virtual_cable: true,
            },
            AudioDeviceInfo {
                id: "cable".into(),
                name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                is_default: true,
                is_virtual_cable: true,
            },
        ],
        capture: vec![],
    };
    let stale_airpods_id = "{6ffb6335-a9ab-4853-8872-a06b5bd8ff00}";
    assert_eq!(
        pick_safe_render_device(&devs, Some(stale_airpods_id)).as_deref(),
        Some("realtek")
    );
}
