use sonic_dsp::{builtin_presets, DspChain, HadUpParams};

const SR: f32 = 48_000.0;

fn measure_tone_gain_db(params: &HadUpParams, freq: f32, amp: f32) -> f32 {
    let mut dsp = DspChain::new(SR);
    dsp.apply_params(params.clone());
    dsp.snap_smoothers();

    let total = 24_000usize; // 0.5 s
    let mut buf = Vec::with_capacity(total * 2);
    for i in 0..total {
        let s = (std::f32::consts::TAU * freq * i as f32 / SR).sin() * amp;
        buf.push(s);
        buf.push(s);
    }
    dsp.process_interleaved_stereo(&mut buf);

    let start = total / 2;
    let mut sq = 0.0_f64;
    let mut n = 0usize;
    for i in start..total {
        let l = buf[i * 2] as f64;
        sq += l * l;
        n += 1;
    }
    let out_rms = (sq / n as f64).sqrt();
    let in_rms = (amp as f64) / std::f64::consts::SQRT_2;
    (20.0 * (out_rms / in_rms).max(1e-9).log10()) as f32
}

/// Computes approximate THD+N (dB) at `freq` using exact least-squares sine/cosine projection.
fn measure_thd_n_db(params: &HadUpParams, freq: f32, amp: f32) -> f32 {
    let mut dsp = DspChain::new(SR);
    dsp.apply_params(params.clone());
    dsp.snap_smoothers();

    let total = 48_000usize; // 1.0 s (exact integer cycles for integer Hz)
    let mut buf = Vec::with_capacity(total * 2);
    for i in 0..total {
        let s = (std::f32::consts::TAU * freq * i as f32 / SR).sin() * amp;
        buf.push(s);
        buf.push(s);
    }
    dsp.process_interleaved_stereo(&mut buf);

    let start = total / 2;
    let n = (total - start) as f64;
    let mut sum_sin = 0.0_f64;
    let mut sum_cos = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    for i in start..total {
        let w = std::f64::consts::TAU * (freq as f64) * (i as f64) / (SR as f64);
        let y = buf[i * 2] as f64;
        sum_sin += y * w.sin();
        sum_cos += y * w.cos();
        sum_sq += y * y;
    }
    let a = 2.0 * sum_sin / n;
    let b = 2.0 * sum_cos / n;
    let fund_sq = 0.5 * (a * a + b * b);
    let total_sq = sum_sq / n;
    let resid_sq = (total_sq - fund_sq).max(1e-18);
    (10.0 * (resid_sq / fund_sq.max(1e-18)).log10()) as f32
}

#[test]
fn sound_lab_preset_response_and_thdn_report() {
    let freqs = [40.0, 80.0, 160.0, 320.0, 640.0, 1_000.0, 2_000.0, 3_200.0, 6_400.0, 12_000.0, 16_000.0];
    let presets = builtin_presets();

    println!("\n=== HADUP SOUND LAB @ 48 kHz (-12 dBFS sine) ===");
    for p in &presets {
        let gains: Vec<String> = freqs
            .iter()
            .map(|&f| format!("{f:>5.0}:{:+5.2}", measure_tone_gain_db(&p.params, f, 0.25)))
            .collect();
        let thdn_1k = measure_thd_n_db(&p.params, 1_000.0, 0.25);
        let thdn_100 = measure_thd_n_db(&p.params, 100.0, 0.25);
        println!("Preset {:<8} | THD+N 100Hz={:+6.1}dB 1kHz={:+6.1}dB", p.id, thdn_100, thdn_1k);
        println!("  FR(dB): {}", gains.join("  "));
        if p.id == "normal" {
            for &f in &freqs {
                let g = measure_tone_gain_db(&p.params, f, 0.25);
                assert!(g.abs() < 1.0, "Normal preset drifted {g:+.2} dB at {f} Hz");
            }
            assert!(thdn_1k < -45.0, "Normal preset THD+N too high at 1 kHz: {thdn_1k:.1} dB");
        }
    }
}

#[test]
fn sound_lab_true_peak_and_stereo_correlation() {
    let gaming = builtin_presets()
        .into_iter()
        .find(|p| p.id == "gaming")
        .unwrap();
    let mut dsp = DspChain::new(SR);
    dsp.apply_params(gaming.params);
    dsp.snap_smoothers();

    // Hot multi-tone program (+0 dBFS peaks)
    let total = 24_000usize;
    let mut buf = Vec::with_capacity(total * 2);
    for i in 0..total {
        let t = i as f32 / SR;
        let l = 0.7 * (std::f32::consts::TAU * 65.0 * t).sin()
            + 0.6 * (std::f32::consts::TAU * 1_850.0 * t).sin()
            + 0.4 * (std::f32::consts::TAU * 7_400.0 * t).sin();
        let r = 0.7 * (std::f32::consts::TAU * 65.0 * t).sin()
            + 0.6 * (std::f32::consts::TAU * 1_850.0 * t).sin()
            - 0.4 * (std::f32::consts::TAU * 7_400.0 * t).sin();
        buf.push(l);
        buf.push(r);
    }
    let (_il, _ir, out_l, out_r, gr) = dsp.process_interleaved_stereo(&mut buf);
    let max_pk = out_l.max(out_r);
    println!("Hot multi-tone Gaming: out_peak={max_pk:.4} ({:+.2} dBFS), limiter_gr={gr:.4}", 20.0 * max_pk.max(1e-6).log10());
    assert!(max_pk <= 0.97, "Limiter allowed peak {max_pk} above -0.3 dBTP!");
    assert!(buf.iter().all(|s| s.is_finite()));
}

#[test]
fn sound_lab_autoeq_auto_preamp_prevents_clipping() {
    let txt = "\
Filter 1: ON LSC Fc 100 Hz Gain 5.5 dB Q 0.70
Filter 2: ON PK Fc 3200 Hz Gain 3.0 dB Q 1.40
";
    let p = sonic_dsp::parse_autoeq_txt(txt, "No Preamp Test").expect("parse");
    assert!(
        (p.params.master_gain_db - (-5.5)).abs() < 1e-3,
        "expected auto preamp -5.5 dB, got {}",
        p.params.master_gain_db
    );
    // Explicit Preamp (even lowercase) overrides auto-headroom
    let txt_exp = "preamp: -2.0 dB\nFilter 1: ON PK Fc 1000 Hz Gain 6.0 dB Q 1.0\n";
    let p2 = sonic_dsp::parse_autoeq_txt(txt_exp, "Explicit Preamp").expect("parse");
    assert!((p2.params.master_gain_db - (-2.0)).abs() < 1e-3);
}

#[test]
fn sound_lab_limiter_fs4_aligned_catches_spike() {
    let mut lim = sonic_dsp::SoftLimiter::new(SR);
    let mut max_out = 0.0_f32;
    for i in 0..4096 {
        // 12 kHz (fs/4) phase-shifted 45 deg produces 1.414x inter-sample peaks
        let s = (std::f32::consts::TAU * 12_000.0 * i as f32 / SR + std::f32::consts::FRAC_PI_4).sin() * 0.99;
        let (l, r) = lim.process_stereo(s, s);
        max_out = max_out.max(l.abs()).max(r.abs());
    }
    assert!(max_out <= 0.967, "aligned limiter exceeded -0.3 dBTP: {max_out}");
    assert!(lim.gr_peak > 0.05, "expected GR > 0.05 on fs/4 inter-sample wave");
}

#[test]
fn sound_lab_volume_leveling_decays_to_unity_when_disabled() {
    let mut dynp = sonic_dsp::DynamicProcessor::new(SR);
    // Drive quiet audio with leveling on so AGC lifts gain well above 1.0
    for _ in 0..24_000 {
        let _ = dynp.process_stereo(0.05, 0.05, 0.0, 1.0);
    }
    let engaged = dynp.level_gain();
    assert!(engaged > 1.2, "expected AGC boost > 1.2 on quiet signal, got {engaged}");
    // Disable leveling -> gain must smoothly return toward 1.0
    for _ in 0..4_000 {
        let _ = dynp.process_stereo(0.05, 0.05, 0.0, 0.0);
    }
    let decayed = dynp.level_gain();
    assert!(decayed < 1.02, "expected AGC gain to decay to unity, got {decayed}");
}

#[test]
fn sound_lab_ambience_flushes_stale_tail_when_disabled() {
    let mut chain = sonic_dsp::DspChain::new(SR);
    let mut p = sonic_dsp::HadUpParams::default();
    p.ambience = 1.0;
    chain.apply_params(p.clone());
    // Charge reverb tail heavily
    let mut buf = vec![0.0_f32; 4096 * 2];
    for i in 0..4096 {
        let s = (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin() * 0.8;
        buf[i * 2] = s;
        buf[i * 2 + 1] = s;
    }
    let _ = chain.process_interleaved_stereo(&mut buf);
    // Turn ambience off and let 12 ms smoother settle past 1e-4 (so reverb resets)
    p.ambience = 0.0;
    chain.apply_params(p.clone());
    let mut sil = vec![0.0_f32; 16_384 * 2];
    let _ = chain.process_interleaved_stereo(&mut sil);
    // Re-enable with pure silence -> must emit ZERO stale burst
    p.ambience = 1.0;
    chain.apply_params(p);
    let mut probe = vec![0.0_f32; 2048 * 2];
    let (_, _, ol, or, _) = chain.process_interleaved_stereo(&mut probe);
    assert!(ol.max(or) < 1e-6, "stale reverb tail leaked after disable: L={ol} R={or}");
}

#[test]
fn sound_lab_crossfeed_and_loudness_match_reset_cleanly() {
    let mut chain = sonic_dsp::DspChain::new(SR);
    let mut p = sonic_dsp::HadUpParams::default();
    p.crossfeed = 1.0;
    p.loudness_match = true;
    p.master_gain_db = 9.0;
    chain.apply_params(p.clone());

    // Drive loud tone so crossfeed delay line + K-weighted meters fill up
    let mut buf = vec![0.0_f32; 4096 * 2];
    for i in 0..4096 {
        let s = (std::f32::consts::TAU * 500.0 * i as f32 / SR).sin() * 0.4;
        buf[i * 2] = s;
        buf[i * 2 + 1] = 0.0;
    }
    let _ = chain.process_interleaved_stereo(&mut buf);
    assert!(chain.match_gain_db() < -2.0, "expected negative match gain, got {}", chain.match_gain_db());

    // Disable crossfeed & loudness_match, feed silence briefly
    p.crossfeed = 0.0;
    p.loudness_match = false;
    chain.apply_params(p.clone());
    let mut sil = vec![0.0_f32; 8192 * 2];
    let _ = chain.process_interleaved_stereo(&mut sil);
    assert!(chain.match_gain_db().abs() < 0.15, "expected match gain decay to 0 dB, got {}", chain.match_gain_db());

    // Re-enable crossfeed on pure silence -> zero stale crossfeed burst
    p.crossfeed = 1.0;
    chain.apply_params(p);
    let mut probe = vec![0.0_f32; 256 * 2];
    let (_, _, ol, or, _) = chain.process_interleaved_stereo(&mut probe);
    assert!(ol.max(or) < 1e-6, "stale crossfeed leaked after disable: L={ol} R={or}");
}
