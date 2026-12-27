use sonic_engine::StereoResampler;

fn measure_resample_gain_db(freq: f64) -> f64 {
    let in_sr = 48_000u32;
    let out_sr = 44_100u32;
    let mut r = StereoResampler::new(in_sr, out_sr);
    let n_in = 48_000usize; // 1 s
    let amp = 0.25_f64;
    let mut inp = Vec::with_capacity(n_in * 2);
    for i in 0..n_in {
        let s = (std::f64::consts::TAU * freq * i as f64 / in_sr as f64).sin() * amp;
        inp.push(s as f32);
        inp.push(s as f32);
    }
    let mut out = Vec::new();
    r.process_interleaved(&inp, &mut out);
    let frames = out.len() / 2;
    let start = frames / 2;
    let mut sq = 0.0_f64;
    let mut n = 0usize;
    for i in start..frames {
        let y = out[i * 2] as f64;
        sq += y * y;
        n += 1;
    }
    let out_rms = (sq / n as f64).sqrt();
    let in_rms = amp / std::f64::consts::SQRT_2;
    20.0 * (out_rms / in_rms).max(1e-9).log10()
}

fn measure_resample_thdn_db(freq: f64) -> f64 {
    let in_sr = 48_000u32;
    let out_sr = 44_100u32;
    let mut r = StereoResampler::new(in_sr, out_sr);
    let n_in = 48_000usize;
    let amp = 0.5_f64;
    let mut inp = Vec::with_capacity(n_in * 2);
    for i in 0..n_in {
        let s = (std::f64::consts::TAU * freq * i as f64 / in_sr as f64).sin() * amp;
        inp.push(s as f32);
        inp.push(s as f32);
    }
    let mut out = Vec::new();
    r.process_interleaved(&inp, &mut out);
    let frames = out.len() / 2;
    let start = frames / 4;
    let end = (start + 22_050).min(frames.saturating_sub(4));
    let n = (end - start) as f64;
    let mut ss = 0.0_f64;
    let mut sc = 0.0_f64;
    let mut sq = 0.0_f64;
    // Account for initial 4-sample priming delay with free phase fit (sin/cos projection works at any phase!)
    for i in start..end {
        let w = std::f64::consts::TAU * freq * i as f64 / out_sr as f64;
        let y = out[i * 2] as f64;
        ss += y * w.sin();
        sc += y * w.cos();
        sq += y * y;
    }
    let a = 2.0 * ss / n;
    let b = 2.0 * sc / n;
    let fund = 0.5 * (a * a + b * b);
    let tot = sq / n;
    10.0 * ((tot - fund).max(1e-18) / fund.max(1e-18)).log10()
}

#[test]
fn resampler_48k_to_44k1_full_acoustic_report() {
    println!("\n=== STEREO RESAMPLER LAB (48 kHz -> 44.1 kHz) ===");
    for f in [100.0, 1_000.0, 5_000.0, 10_000.0, 15_000.0, 18_000.0, 19_000.0, 20_000.0, 22_500.0, 23_000.0, 23_500.0] {
        let g = measure_resample_gain_db(f);
        println!("  {f:>7.0} Hz : {g:+6.2} dB");
    }
    let thd_1k = measure_resample_thdn_db(1_000.0);
    let thd_10k = measure_resample_thdn_db(10_000.0);
    println!("  THD+N  1 kHz : {thd_1k:+6.2} dB");
    println!("  THD+N 10 kHz : {thd_10k:+6.2} dB");
    assert!(measure_resample_gain_db(18_000.0).abs() < 0.25, "18 kHz droop exceeded 0.25 dB");
    assert!(measure_resample_gain_db(22_500.0) < -70.0, "22.5 kHz alias rejection below 70 dB");
    assert!(thd_1k < -90.0 && thd_10k < -90.0, "THD+N regressed: 1k={thd_1k:.2}, 10k={thd_10k:.2}");
}

#[test]
fn resampler_44k1_to_48k_upsample_and_16tap_drift_lab() {
    // 1. Zero-length input safety
    let mut r_empty = StereoResampler::new(44_100, 48_000);
    let mut out = Vec::new();
    r_empty.process_interleaved(&[], &mut out);
    assert!(out.is_empty());

    // 2. 44.1 kHz -> 48 kHz upsample flatness & THD+N (16-tap Kaiser sinc)
    let measure_up = |freq: f64| -> f64 {
        let mut r = StereoResampler::new(44_100, 48_000);
        let mut inp = Vec::with_capacity(44_100 * 2);
        for i in 0..44_100 {
            let s = (std::f64::consts::TAU * freq * i as f64 / 44_100.0).sin() * 0.25;
            inp.push(s as f32);
            inp.push(s as f32);
        }
        let mut o = Vec::new();
        r.process_interleaved(&inp, &mut o);
        let frames = o.len() / 2;
        let sq: f64 = (frames / 2..frames).map(|i| (o[i * 2] as f64).powi(2)).sum();
        let out_rms = (sq / (frames - frames / 2) as f64).sqrt();
        20.0 * (out_rms / (0.25 / std::f64::consts::SQRT_2)).max(1e-9).log10()
    };
    let g1k = measure_up(1_000.0);
    let g15k = measure_up(15_000.0);
    let g18k = measure_up(18_000.0);
    println!("\n=== UPSAMPLE 44.1 -> 48 kHz (16-tap) === 1k:{g1k:+.2}dB 15k:{g15k:+.2}dB 18k:{g18k:+.2}dB");
    assert!(g1k.abs() < 0.1 && g15k.abs() < 0.3 && g18k.abs() < 0.8);

    // 3. 48 -> 48 kHz 24-tap drift-correction mode (ratio = 1.001) THD+N over exact integer cycles
    let mut rd = StereoResampler::new(48_000, 48_000);
    rd.set_rate_adjust(1.001);
    let mut inp = Vec::with_capacity(72_000 * 2);
    for i in 0..72_000 {
        let s = (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin() * 0.5;
        inp.push(s as f32);
        inp.push(s as f32);
    }
    let mut od = Vec::new();
    rd.process_interleaved(&inp, &mut od);
    let frames = od.len() / 2;
    let start = 12_000usize;
    let end = start + 48_000; // 1.0 s = exact 1001.0 cycles @ 1001 Hz!
    assert!(end < frames, "expected >{end} frames, got {frames}");
    let n = (end - start) as f64;
    let (mut ss, mut sc, mut sq) = (0.0_f64, 0.0_f64, 0.0_f64);
    let eff_freq = 1_000.0 * 1.001;
    for i in start..end {
        let w = std::f64::consts::TAU * eff_freq * i as f64 / 48_000.0;
        let y = od[i * 2] as f64;
        ss += y * w.sin();
        sc += y * w.cos();
        sq += y * y;
    }
    let fund = 0.5 * ((2.0 * ss / n).powi(2) + (2.0 * sc / n).powi(2));
    let thdn = 10.0 * ((sq / n - fund).max(1e-18) / fund.max(1e-18)).log10();
    println!("=== 24-tap drift mode (ratio=1.001) === THD+N 1kHz: {thdn:+.2} dB");
    assert!(thdn < -80.0, "24-tap drift mode THD+N too high: {thdn:.2} dB");
}
