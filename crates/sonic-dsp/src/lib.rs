pub mod biquad;
pub mod dynamics;
pub mod enhancer;
pub mod fac;
pub mod presets;
pub mod reverb;

pub use biquad::{flush_denormal, sanitize_sample, FilterKind, KWeighting, LinkwitzRiley3Band, LinkwitzRiley4, StereoBiquad, StereoSvf};
pub use dynamics::{DynamicProcessor, SoftLimiter, CROSSOVER_HIGH_HZ, CROSSOVER_LOW_HZ, TRUE_PEAK_CEILING};
pub use enhancer::{AtomicParams, DspChain, HadUpParams, DEFAULT_EQ_FREQS, NUM_EQ_BANDS};
pub use fac::{parse_autoeq_txt, parse_fac};
pub use presets::{builtin_presets, Preset};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn bypass_is_bit_transparent() {
        let mut dsp = DspChain::new(48_000.0);
        let mut p = HadUpParams::default();
        p.enabled = false;
        dsp.apply_params(p);
        dsp.snap_smoothers();

        let original: Vec<f32> = (0..1024).map(|i| ((i as f32) * 0.07).sin() * 0.5).collect();
        let mut buf = original.clone();
        dsp.process_interleaved_stereo(&mut buf);
        for (a, b) in original.iter().zip(buf.iter()) {
            assert!((a - b).abs() < 1e-6, "bypass altered sample: {a} vs {b}");
        }
    }

    #[test]
    fn heavy_boost_never_clips_or_nans() {
        let mut dsp = DspChain::new(48_000.0);
        let p = HadUpParams {
            enabled: true,
            clarity: 1.0,
            ambience: 1.0,
            surround: 1.0,
            dynamic_boost: 1.0,
            bass_boost: 1.0,
            eq_enabled: true,
            eq_freqs: DEFAULT_EQ_FREQS,
            eq_gains_db: [12.0; NUM_EQ_BANDS],
            filter_q: 1.0,
            volume_leveling: 1.0,
            crossfeed: 1.0,
            loudness_match: true,
            balance: 0.0,
            master_gain_db: 12.0,
            ..HadUpParams::default()
        };
        dsp.apply_params(p);
        dsp.snap_smoothers();

        let mut buf: Vec<f32> = (0..4096).map(|i| ((i as f32) * 0.03).sin() * 0.95).collect();
        let (_, _, out_l, out_r, _) = dsp.process_interleaved_stereo(&mut buf);
        assert!(out_l <= 0.99 && out_r <= 0.99, "output exceeded limiter ceiling: {out_l}, {out_r}");
        assert!(buf.iter().all(|s| s.is_finite()), "NaN/Inf in DSP output");
    }

    #[test]
    fn parse_real_fac_preset() {
        let sample = "\
CLASS1 : Effect Type
9: Version
AirPods Pro FPS
0: Double Params Flag
1: Total number of elements
55: Main 0
0: Main 1
0: Main 2
25: Main 3
75: Main 4
15: Main 5
10: Number of EQ Bands
1: On/Off Flag
Band 1
   62.5: CF
   -2: Boost/Cut
Band 7
   2519.84: CF
   4: Boost/Cut
";
        let preset = parse_fac(sample).expect("parse .fac");
        assert_eq!(preset.name, "AirPods Pro FPS");
        assert!((preset.params.clarity - 55.0 / 127.0).abs() < 1e-4);
        assert!((preset.params.surround - 25.0 / 127.0).abs() < 1e-4);
        assert!((preset.params.dynamic_boost - 75.0 / 127.0).abs() < 1e-4);
        assert!((preset.params.bass_boost - 15.0 / 127.0).abs() < 1e-4);
        assert_eq!(preset.params.eq_gains_db[0], -2.0);
        assert_eq!(preset.params.eq_gains_db[6], 4.0);
    }

    #[test]
    fn realtime_throughput_benchmark() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), 3);
        let mut dsp = DspChain::new(48_000.0);
        dsp.apply_params(presets[1].params.clone()); // Gaming (all heavy blocks active)
        dsp.snap_smoothers();

        // 480 frames = 10 ms audio quantum at 48 kHz; run 1000 blocks (= 10 seconds of audio)
        let mut buf: Vec<f32> = (0..960).map(|i| ((i as f32) * 0.05).sin() * 0.4).collect();
        let start = Instant::now();
        for _ in 0..1000 {
            dsp.process_interleaved_stereo(&mut buf);
        }
        let elapsed = start.elapsed();
        let realtime_factor = 10.0 / elapsed.as_secs_f64();
        println!("DSP benchmark (Gaming preset, 10s @ 48kHz stereo): {:?} ({realtime_factor:.1}x realtime)", elapsed);
        assert!(elapsed.as_secs_f64() < 2.0, "DSP too slow even in debug mode!");
    }
}
