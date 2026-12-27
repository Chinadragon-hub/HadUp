pub mod devices;
pub mod pipeline;
pub mod spectrum;

pub use devices::{
    choose_auto_route_target, enumerate_devices, find_vbcable_render_device,
    is_bluetooth_or_headset_name, is_hands_free_name, is_safe_route_output, is_virtual_cable_name,
    match_device_by_name, pick_safe_render_device, set_default_render_device, AudioDeviceInfo,
    DeviceEventWatcher, DeviceList,
};
pub use pipeline::{
    compute_drift_skip, compute_drift_skip_ms, query_safe_buffer_ms, query_shared_engine_period,
    sanitize_buffer_inplace, AudioEngine, EngineConfig, EngineMode, EngineTelemetry, RateAdjuster,
    SharedEnginePeriod, StereoResampler, TelemetryReader,
};
pub use spectrum::{SpectrumAnalyzer, SpectrumState, FFT_SIZE, NUM_BINS};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_enum_and_vbcable_safety() {
        let list = enumerate_devices().expect("enumerate_devices failed");
        if list.render.is_empty() && list.capture.is_empty() {
            // Headless CI runners (e.g. GitHub Actions windows-latest) have no audio endpoints.
            println!("Skipping device assertion: no audio endpoints present in this environment.");
            return;
        }
        assert!(!list.render.is_empty(), "expected at least one render device");
        assert!(!list.capture.is_empty(), "expected at least one capture device");
        let real_render: Vec<_> = list.render.iter().filter(|d| !d.is_virtual_cable).collect();
        assert!(!real_render.is_empty(), "expected at least one non-virtual-cable render device");
        println!(
            "Render devices: {} ({} real), Capture devices: {} ({} virtual cable)",
            list.render.len(),
            real_render.len(),
            list.capture.len(),
            list.capture.iter().filter(|d| d.is_virtual_cable).count()
        );
    }

    #[test]
    fn spectrum_analyzer_detects_1khz_tone() {
        let state = SpectrumState::new();
        let mut analyzer = SpectrumAnalyzer::new(48_000.0);
        let mut buf = Vec::with_capacity(4096);
        for i in 0..2048 {
            let s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin() * 0.6;
            buf.push(s);
            buf.push(s);
        }
        analyzer.push_interleaved(&buf, &state);
        let bins = state.read();
        let peak_bin = bins
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        assert!(peak_bin.1 > &0.6, "1kHz tone should light up spectrum strongly, got {:?}", peak_bin);
        println!("1kHz FFT peak bin={}/{} mag={:.3}", peak_bin.0, NUM_BINS, peak_bin.1);
    }
}
