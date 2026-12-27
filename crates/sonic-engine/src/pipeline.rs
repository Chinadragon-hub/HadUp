use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use sonic_dsp::{AtomicParams, DspChain};
use wasapi::{
    get_default_device, DeviceCollection, Direction, SampleType, StreamMode, WaveFormat,
};

use crate::spectrum::{SpectrumAnalyzer, SpectrumState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineMode {
    /// Captures any Windows playback device via WASAPI Loopback -> live FFT & metering (zero extra drivers).
    LoopbackMonitor,
    /// Full real-time DSP routing: Input/Virtual Cable Capture -> DspChain -> Output Device.
    EnhanceRoute,
    /// Built-in stereo acoustic audition signal -> DspChain -> Output Device (hear presets instantly).
    TestTone,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub mode: EngineMode,
    pub capture_device_id: Option<String>,
    pub render_device_id: Option<String>,
    pub buffer_ms: u32, // 10, 20, or 40 ms
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            mode: EngineMode::LoopbackMonitor,
            capture_device_id: None,
            render_device_id: None,
            buffer_ms: 30,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct EngineTelemetry {
    pub running: bool,
    pub sample_rate: u32,
    pub buffer_ms: u32,
    pub dsp_cpu_pct: f32,
    pub dsp_us_per_block: f32,
    pub underruns: u64,
    pub drift_skips: u64,
    pub recoveries: u64,
    pub last_recovery_ms: u32,
    pub active_output: String,
    pub status: String,
    pub error: Option<String>,
}

struct SharedTelemetry {
    running: AtomicBool,
    sample_rate: AtomicU32,
    buffer_ms: AtomicU32,
    dsp_cpu_bits: AtomicU32,
    dsp_us_bits: AtomicU32,
    underruns: AtomicU64,
    drift_skips: AtomicU64,
    recoveries: AtomicU64,
    last_recovery_ms: AtomicU32,
    active_output: Mutex<String>,
    status: Mutex<String>,
    error: Mutex<Option<String>>,
}

impl Default for SharedTelemetry {
    fn default() -> Self {
        Self {
            running: AtomicBool::new(false),
            sample_rate: AtomicU32::new(48_000),
            buffer_ms: AtomicU32::new(30),
            dsp_cpu_bits: AtomicU32::new(0.0_f32.to_bits()),
            dsp_us_bits: AtomicU32::new(0.0_f32.to_bits()),
            underruns: AtomicU64::new(0),
            drift_skips: AtomicU64::new(0),
            recoveries: AtomicU64::new(0),
            last_recovery_ms: AtomicU32::new(0),
            active_output: Mutex::new(String::new()),
            status: Mutex::new("Stopped".into()),
            error: Mutex::new(None),
        }
    }
}

impl SharedTelemetry {
    fn set_active_output(&self, name: impl Into<String>) {
        if let Ok(mut o) = self.active_output.lock() {
            *o = name.into();
        }
    }
    fn set_status(&self, msg: impl Into<String>) {
        if let Ok(mut s) = self.status.lock() {
            *s = msg.into();
        }
    }
    fn set_error(&self, msg: Option<String>) {
        if let Ok(mut e) = self.error.lock() {
            *e = msg;
        }
    }
    fn snapshot(&self) -> EngineTelemetry {
        EngineTelemetry {
            running: self.running.load(Ordering::Relaxed),
            sample_rate: self.sample_rate.load(Ordering::Relaxed),
            buffer_ms: self.buffer_ms.load(Ordering::Relaxed),
            dsp_cpu_pct: f32::from_bits(self.dsp_cpu_bits.load(Ordering::Relaxed)),
            dsp_us_per_block: f32::from_bits(self.dsp_us_bits.load(Ordering::Relaxed)),
            underruns: self.underruns.load(Ordering::Relaxed),
            drift_skips: self.drift_skips.load(Ordering::Relaxed),
            recoveries: self.recoveries.load(Ordering::Relaxed),
            last_recovery_ms: self.last_recovery_ms.load(Ordering::Relaxed),
            active_output: self.active_output.lock().map(|o| o.clone()).unwrap_or_default(),
            status: self.status.lock().map(|s| s.clone()).unwrap_or_default(),
            error: self.error.lock().ok().and_then(|e| e.clone()),
        }
    }
}

/// Pure clock-drift cap computation: returns number of stale samples to skip (frame-aligned)
/// when ring buffer occupancy exceeds 12x the render block size.
pub fn compute_drift_skip(occupied: usize, needed: usize) -> Option<usize> {
    if needed == 0 {
        return None;
    }
    let cap = needed.saturating_mul(12);
    if occupied > cap {
        let target_keep = needed.saturating_mul(4);
        let raw_skip = occupied.saturating_sub(target_keep);
        let aligned = raw_skip & !1;
        if aligned > 0 { Some(aligned) } else { None }
    } else {
        None
    }
}

/// Fixed-millisecond clock-drift cap: prevents latency from ballooning at larger buffer sizes
/// (e.g. 720 ms at buffer_ms=60 with the old 12x multiplier) and returns frame-aligned skip count.
pub fn compute_drift_skip_ms(occupied: usize, needed: usize, sr: usize, buffer_ms: u32) -> Option<usize> {
    if needed == 0 || sr == 0 {
        return None;
    }
    let bms = buffer_ms.clamp(10, 80) as usize;
    let max_samples = ((sr * 2 * (bms * 2 + 40)) / 1000).max(needed.saturating_mul(4));
    if occupied > max_samples {
        let target_keep = ((sr * 2 * (bms + 20)) / 1000).max(needed.saturating_mul(2));
        let raw_skip = occupied.saturating_sub(target_keep);
        let aligned = raw_skip & !1;
        if aligned > 0 { Some(aligned) } else { None }
    } else {
        None
    }
}

/// Minimal stereo biquad low-pass stage for anti-aliasing downsampling (`in_sr > out_sr`).
/// Zero-order modified Bessel function `I_0(x)` for Kaiser window synthesis (init-only).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x * 0.5;
    for k in 1..=50 {
        let r = half / (k as f64);
        term *= r * r;
        sum += term;
        if term < 1e-13 * sum {
            break;
        }
    }
    sum
}

const SINC_TAPS_MAX: usize = 48;
const SINC_TAPS_DRIFT: usize = 32;
const SINC_PHASES: usize = 256;

/// PI asynchronous clock-drift rate adjuster (inspired by CamillaDSP's `RateAdjuster`).
/// Gently nudges the resampler step ratio within `±0.3%` (~±5 cents, inaudible) so two independent
/// audio clocks (e.g. VB-Cable <-> Realtek / AirPods Pro) stay locked with ZERO drift skips/clicks.
#[derive(Clone, Copy, Debug)]
pub struct RateAdjuster {
    target_samples: f64,
    integral: f64,
    kp: f64,
    ki: f64,
    max_adjust: f64,
    current_ratio: f64,
}

impl RateAdjuster {
    pub fn new(target_samples: usize) -> Self {
        Self {
            target_samples: target_samples.max(256) as f64,
            integral: 0.0,
            kp: 0.000_06,
            ki: 0.000_002,
            max_adjust: 0.003, // ±0.3% max pitch change (~5 cents)
            current_ratio: 1.0,
        }
    }

    /// Update controller from current ring-buffer occupancy and return capture-side ratio.
    /// Positive occupancy error (buffer filling up) -> increase `step` (>1.0) so capture outputs fewer samples.
    pub fn update(&mut self, occupied: usize) -> f64 {
        let err = (occupied as f64 - self.target_samples) / self.target_samples;
        // Deadband around target so steady locked streams stay bit-exact at 1.0.
        if err.abs() < 0.04 {
            self.current_ratio += (1.0 - self.current_ratio) * 0.05;
            return self.current_ratio;
        }
        self.integral = (self.integral + err).clamp(-50.0, 50.0);
        let adj = (self.kp * err * 10.0 + self.ki * self.integral * 10.0).clamp(-self.max_adjust, self.max_adjust);
        self.current_ratio = 1.0 + adj;
        self.current_ratio
    }

    pub fn ratio(&self) -> f64 {
        self.current_ratio
    }

    pub fn reset(&mut self) {
        self.integral = 0.0;
        self.current_ratio = 1.0;
    }
}

/// Real-time interleaved stereo Kaiser-windowed polyphase sinc resampler (inspired by `HEnquist/rubato`).
/// Zero heap allocations in `process_interleaved`: uses 48 taps when downsampling (48k -> 44.1k,
/// flat to 18 kHz, >80 dB alias rejection) and fast 16 taps for same-rate clock-drift correction.
pub struct StereoResampler {
    in_sr: f64,
    out_sr: f64,
    taps: usize,
    base_step: f64,
    step: f64,
    pos: f64,
    /// Precomputed normalized table: `[phase * taps + tap]` (linearly interpolated between phases).
    table: Vec<f32>,
    /// Sliding stereo circular history buffer (2× length so taps stay contiguous without modulo per tap).
    hist_l: [f32; SINC_TAPS_MAX * 2],
    hist_r: [f32; SINC_TAPS_MAX * 2],
    write_pos: usize,
    primed: usize,
}

impl StereoResampler {
    pub fn new(in_sr: u32, out_sr: u32) -> Self {
        let i = in_sr.max(8_000) as f64;
        let o = out_sr.max(8_000) as f64;
        let base_step = i / o;
        let is_downsample = i > o + 0.5;
        let taps = if is_downsample { SINC_TAPS_MAX } else { SINC_TAPS_DRIFT };
        let cutoff = if is_downsample {
            (0.455 * (o / i)).clamp(0.05, 0.49)
        } else {
            0.46
        };
        let beta = 7.5_f64;
        let i0_beta = bessel_i0(beta);
        let half_len = (taps as f64) * 0.5;
        let mut table = vec![0.0_f32; (SINC_PHASES + 1) * taps];

        for p in 0..SINC_PHASES {
            let frac = (p as f64) / (SINC_PHASES as f64);
            let mut sum = 0.0_f64;
            let base = p * taps;
            for k in 0..taps {
                let x = (k as f64) - (half_len - 1.0) - frac;
                let sinc = if x.abs() < 1e-9 {
                    2.0 * cutoff
                } else {
                    let arg = std::f64::consts::TAU * cutoff * x;
                    arg.sin() / (std::f64::consts::PI * x)
                };
                let norm_pos = x / half_len;
                let win = if norm_pos.abs() >= 1.0 {
                    0.0
                } else {
                    bessel_i0(beta * (1.0 - norm_pos * norm_pos).sqrt()) / i0_beta
                };
                let w = sinc * win;
                table[base + k] = w as f32;
                sum += w;
            }
            let inv_sum = if sum.abs() > 1e-12 { (1.0 / sum) as f32 } else { 1.0 };
            for k in 0..taps {
                table[base + k] *= inv_sum;
            }
        }
        let guard_base = SINC_PHASES * taps;
        for k in 0..taps {
            // At frac = 1.0, x = (k - 1) - (half_len - 1), matching phase 0 shifted right by 1 tap.
            table[guard_base + k] = if k > 0 { table[k - 1] } else { 0.0 };
        }

        Self {
            in_sr: i,
            out_sr: o,
            taps,
            base_step,
            step: base_step,
            pos: 0.0,
            table,
            hist_l: [0.0; SINC_TAPS_MAX * 2],
            hist_r: [0.0; SINC_TAPS_MAX * 2],
            write_pos: 0,
            primed: 0,
        }
    }

    /// Dynamically adjust resampling step ratio for asynchronous clock-drift compensation.
    pub fn set_rate_adjust(&mut self, ratio: f64) {
        let r = if ratio.is_finite() { ratio.clamp(0.995, 1.005) } else { 1.0 };
        self.step = self.base_step * r;
    }

    pub fn is_passthrough(&self) -> bool {
        (self.in_sr - self.out_sr).abs() < 0.5 && (self.step - 1.0).abs() < 1e-6
    }

    pub fn process_interleaved(&mut self, input: &[f32], out: &mut Vec<f32>) {
        out.clear();
        if self.is_passthrough() {
            out.extend_from_slice(input);
            return;
        }
        let taps = self.taps;
        let est = ((input.len() as f64) / self.step).ceil() as usize + 8;
        out.reserve(est);
        for chunk in input.chunks_exact(2) {
            let wp = self.write_pos;
            self.hist_l[wp] = chunk[0];
            self.hist_r[wp] = chunk[1];
            self.hist_l[wp + taps] = chunk[0];
            self.hist_r[wp + taps] = chunk[1];
            self.write_pos = (wp + 1) % taps;

            if self.primed < taps {
                self.primed += 1;
                continue;
            }
            while self.pos < 1.0 {
                let sp = self.pos * (SINC_PHASES as f64);
                let p0 = (sp.floor() as usize).min(SINC_PHASES - 1);
                let alpha = (sp - p0 as f64) as f32;
                let one_minus_a = 1.0 - alpha;
                let b0 = p0 * taps;
                let b1 = (p0 + 1) * taps;
                let start = self.write_pos;

                let mut acc_l = 0.0_f32;
                let mut acc_r = 0.0_f32;
                for k in 0..taps {
                    let c = self.table[b0 + k] * one_minus_a + self.table[b1 + k] * alpha;
                    acc_l += self.hist_l[start + k] * c;
                    acc_r += self.hist_r[start + k] * c;
                }
                out.push(if acc_l.is_finite() { acc_l } else { 0.0 });
                out.push(if acc_r.is_finite() { acc_r } else { 0.0 });
                self.pos += self.step;
            }
            self.pos -= 1.0;
        }
    }
}

/// RAII guard elevating audio threads into Windows MMCSS "Pro Audio" scheduling class.
struct MmcssGuard {
    #[cfg(windows)]
    handle: isize,
}

impl MmcssGuard {
    #[cfg(windows)]
    fn enter(task_name: &str) -> Self {
        #[link(name = "avrt")]
        extern "system" {
            fn AvSetMmThreadCharacteristicsW(task_name: *const u16, task_index: *mut u32) -> isize;
            fn AvSetMmThreadPriority(avrt_handle: isize, priority: i32) -> i32;
        }
        const AVRT_PRIORITY_CRITICAL: i32 = 2;
        let wide: Vec<u16> = task_name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut task_idx: u32 = 0;
        let handle = unsafe { AvSetMmThreadCharacteristicsW(wide.as_ptr(), &mut task_idx) };
        if handle != 0 {
            unsafe {
                let _ = AvSetMmThreadPriority(handle, AVRT_PRIORITY_CRITICAL);
            }
        }
        Self { handle }
    }

    #[cfg(not(windows))]
    fn enter(_task_name: &str) -> Self {
        Self {}
    }
}

impl Drop for MmcssGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.handle != 0 {
            #[link(name = "avrt")]
            extern "system" {
                fn AvRevertMmThreadCharacteristics(avrt_handle: isize) -> i32;
            }
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(self.handle);
            }
        }
    }
}

/// Shared-mode audio engine period constraints queried from `IAudioClient3::GetSharedModeEnginePeriod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedEnginePeriod {
    pub sample_rate: u32,
    pub default_frames: u32,
    pub fundamental_frames: u32,
    pub min_frames: u32,
    pub max_frames: u32,
}

impl SharedEnginePeriod {
    pub fn min_ms(&self) -> u32 {
        if self.sample_rate == 0 {
            return 3;
        }
        ((self.min_frames as u64 * 1000 + self.sample_rate as u64 - 1) / self.sample_rate as u64)
            .clamp(1, 40) as u32
    }

    pub fn default_ms(&self) -> u32 {
        if self.sample_rate == 0 {
            return 10;
        }
        ((self.default_frames as u64 * 1000 + self.sample_rate as u64 - 1) / self.sample_rate as u64)
            .clamp(1, 80) as u32
    }
}

/// Attempts to query the endpoint's exact shared-mode engine period via `IAudioClient3`.
/// Returns `None` on non-Windows platforms or if the driver does not expose `IAudioClient3`.
#[cfg(windows)]
pub fn query_shared_engine_period(render_device_id: Option<&str>) -> Option<SharedEnginePeriod> {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioClient3, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoTaskMemFree, CLSCTX_ALL,
    };
    use windows_core::PCWSTR;

    let _ = wasapi::initialize_mta();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = if let Some(id) = render_device_id {
            let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
            enumerator.GetDevice(PCWSTR(wide.as_ptr())).ok()?
        } else {
            enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?
        };
        let client3: IAudioClient3 = device.Activate(CLSCTX_ALL, None).ok()?;
        let fmt_ptr = client3.GetMixFormat().ok()?;
        let sample_rate = (*fmt_ptr).nSamplesPerSec;
        let (mut def_f, mut fund_f, mut min_f, mut max_f) = (0u32, 0u32, 0u32, 0u32);
        let res = client3.GetSharedModeEnginePeriod(
            fmt_ptr,
            &mut def_f,
            &mut fund_f,
            &mut min_f,
            &mut max_f,
        );
        CoTaskMemFree(Some(fmt_ptr.cast()));
        res.ok()?;
        if min_f == 0 || sample_rate == 0 {
            return None;
        }
        Some(SharedEnginePeriod {
            sample_rate,
            default_frames: def_f,
            fundamental_frames: fund_f,
            min_frames: min_f,
            max_frames: max_f,
        })
    }
}

#[cfg(not(windows))]
pub fn query_shared_engine_period(_render_device_id: Option<&str>) -> Option<SharedEnginePeriod> {
    None
}

/// Queries the render endpoint's minimum hardware period via `IAudioClient3::GetSharedModeEnginePeriod`
/// (with automatic fallback to `IAudioClient::GetDevicePeriod`) and returns a safe buffer duration.
pub fn query_safe_buffer_ms(render_device_id: Option<&str>, requested_ms: u32) -> u32 {
    let req = requested_ms.clamp(10, 80);
    if let Some(p) = query_shared_engine_period(render_device_id) {
        return req.max(p.min_ms().clamp(3, 40));
    }
    let _ = wasapi::initialize_mta();
    let Ok(dev) = open_device_by_id(Direction::Render, render_device_id) else {
        return req;
    };
    let Ok(client) = dev.get_iaudioclient() else {
        return req;
    };
    let Ok((_default_hns, min_hns)) = client.get_device_period() else {
        return req;
    };
    let min_ms = ((min_hns.max(0) + 9_999) / 10_000) as u32;
    req.max(min_ms.clamp(3, 40))
}

/// In-place NaN/Inf sanitizer for audio output buffers; returns count of replaced samples.
pub fn sanitize_buffer_inplace(buf: &mut [f32]) -> usize {
    let mut fixed = 0usize;
    for s in buf.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
            fixed += 1;
        }
    }
    fixed
}

fn sleep_interruptible(stop: &AtomicBool, total_ms: u64) -> bool {
    let mut elapsed = 0u64;
    while elapsed < total_ms {
        if stop.load(Ordering::Acquire) {
            return true;
        }
        let step = (total_ms - elapsed).min(20);
        thread::sleep(std::time::Duration::from_millis(step));
        elapsed += step;
    }
    stop.load(Ordering::Acquire)
}

#[derive(Clone)]
pub struct TelemetryReader {
    inner: Arc<SharedTelemetry>,
}

impl TelemetryReader {
    pub fn snapshot(&self) -> EngineTelemetry {
        self.inner.snapshot()
    }
}

pub struct AudioEngine {
    pub params: Arc<AtomicParams>,
    pub spectrum: Arc<SpectrumState>,
    pub pre_spectrum: Arc<SpectrumState>,
    ui_visible: Arc<AtomicBool>,
    telemetry: Arc<SharedTelemetry>,
    stop_flag: Option<Arc<AtomicBool>>,
    handles: Vec<JoinHandle<()>>,
}

impl AudioEngine {
    pub fn new(params: Arc<AtomicParams>, spectrum: Arc<SpectrumState>) -> Self {
        Self::new_with_pre(params, spectrum, Arc::new(SpectrumState::new()))
    }

    pub fn new_with_pre(
        params: Arc<AtomicParams>,
        spectrum: Arc<SpectrumState>,
        pre_spectrum: Arc<SpectrumState>,
    ) -> Self {
        Self {
            params,
            spectrum,
            pre_spectrum,
            ui_visible: Arc::new(AtomicBool::new(true)),
            telemetry: Arc::new(SharedTelemetry::default()),
            stop_flag: None,
            handles: Vec::new(),
        }
    }

    /// Gate FFT spectrum analysis so hidden-in-tray audio routing spends 0% CPU on FFTs.
    pub fn set_ui_visible(&self, visible: bool) {
        self.ui_visible.store(visible, Ordering::Relaxed);
    }

    pub fn is_running(&self) -> bool {
        self.telemetry.running.load(Ordering::Relaxed)
    }

    pub fn telemetry(&self) -> EngineTelemetry {
        self.telemetry.snapshot()
    }

    pub fn telemetry_reader(&self) -> TelemetryReader {
        TelemetryReader {
            inner: self.telemetry.clone(),
        }
    }

    pub fn stop(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Release);
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
        self.telemetry.running.store(false, Ordering::Relaxed);
        self.telemetry.set_active_output("");
        self.telemetry.set_status("Stopped");
    }

    pub fn start(&mut self, cfg: EngineConfig) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_flag = Some(stop.clone());
        self.telemetry.set_error(None);
        self.telemetry.underruns.store(0, Ordering::Relaxed);
        self.telemetry.drift_skips.store(0, Ordering::Relaxed);
        self.telemetry.buffer_ms.store(cfg.buffer_ms, Ordering::Relaxed);
        self.telemetry.running.store(true, Ordering::Relaxed);

        let params = self.params.clone();
        let spectrum = self.spectrum.clone();
        let pre_spectrum = self.pre_spectrum.clone();
        let ui_visible = self.ui_visible.clone();
        let tel = self.telemetry.clone();

        match cfg.mode {
            EngineMode::LoopbackMonitor => {
                tel.set_status("Starting loopback monitor...");
                let h = thread::Builder::new()
                    .name("hadup-loopback".into())
                    .spawn(move || {
                        run_loopback_healing(cfg, stop, params, pre_spectrum, spectrum, ui_visible, tel.clone());
                        tel.running.store(false, Ordering::Relaxed);
                    })
                    .expect("spawn loopback thread");
                self.handles.push(h);
            }
            EngineMode::TestTone => {
                tel.set_status("Playing acoustic audition loop...");
                let h = thread::Builder::new()
                    .name("hadup-audition".into())
                    .spawn(move || {
                        run_test_tone_healing(cfg, stop, params, pre_spectrum, spectrum, ui_visible, tel.clone());
                        tel.running.store(false, Ordering::Relaxed);
                    })
                    .expect("spawn audition thread");
                self.handles.push(h);
            }
            EngineMode::EnhanceRoute => {
                tel.set_status("Starting real-time enhancer route...");
                let target_sr = 48_000usize;
                let rb_ms = (cfg.buffer_ms.max(20) as usize) * 10;
                let rb_samples = (target_sr * 2 * rb_ms.max(320)) / 1000;
                let rb = HeapRb::<f32>::new(rb_samples.max(32_768));
                let (prod, cons) = rb.split();
                let route_render_sr = Arc::new(AtomicU32::new(0));
                let rate_adj_bits = Arc::new(AtomicU32::new(1.0_f32.to_bits()));

                let stop_cap = stop.clone();
                let tel_cap = tel.clone();
                let cfg_cap = cfg.clone();
                let ren_sr_cap = route_render_sr.clone();
                let rate_adj_cap = rate_adj_bits.clone();

                let h_ren = thread::Builder::new()
                    .name("hadup-render".into())
                    .spawn(move || {
                        run_route_render_healing(cfg, stop, cons, params, pre_spectrum, spectrum, ui_visible, tel.clone(), route_render_sr, rate_adj_bits);
                        tel.running.store(false, Ordering::Relaxed);
                    })
                    .expect("spawn render thread");

                let h_cap = thread::Builder::new()
                    .name("hadup-capture".into())
                    .spawn(move || {
                        run_route_capture_healing(cfg_cap, stop_cap, prod, tel_cap, ren_sr_cap, rate_adj_cap);
                    })
                    .expect("spawn capture thread");

                self.handles.push(h_cap);
                self.handles.push(h_ren);
            }
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn open_device_by_id(dir: Direction, id: Option<&str>) -> Result<wasapi::Device, String> {
    if let Some(target_id) = id.filter(|s| !s.is_empty()) {
        if let Ok(col) = DeviceCollection::new(&dir) {
            if let Ok(count) = col.get_nbr_devices() {
                for i in 0..count {
                    if let Ok(dev) = col.get_device_at_index(i) {
                        if dev.get_id().ok().as_deref() == Some(target_id) {
                            return Ok(dev);
                        }
                    }
                }
            }
        }
    }
    get_default_device(&dir).map_err(|e| format!("Failed to open default device: {e}"))
}

/// Strictly opens a safe real (non-virtual-cable) render device for `EnhanceRoute`.
/// Never falls back to Windows default playback (`CABLE Input`), preventing silent
/// anti-feedback recovery loops when a Bluetooth/USB device disconnects.
fn open_safe_route_render_device(preferred_id: Option<&str>) -> Result<(wasapi::Device, String), String> {
    let devs = crate::devices::enumerate_devices()?;
    let target_id = crate::devices::pick_safe_render_device(&devs, preferred_id)
        .ok_or_else(|| "No safe real audio output device available".to_string())?;
    let col = DeviceCollection::new(&Direction::Render)
        .map_err(|e| format!("Render DeviceCollection: {e}"))?;
    let count = col
        .get_nbr_devices()
        .map_err(|e| format!("Render device count: {e}"))?;
    for i in 0..count {
        if let Ok(dev) = col.get_device_at_index(i) {
            if dev.get_id().ok().as_deref() == Some(target_id.as_str()) {
                let dev_name = dev
                    .get_friendlyname()
                    .unwrap_or_else(|_| "Default Output".into());
                if crate::devices::is_virtual_cable_name(&dev_name) {
                    return Err(format!(
                        "Blocked feedback loop: cannot route EnhanceRoute to virtual cable '{dev_name}'"
                    ));
                }
                return Ok((dev, dev_name));
            }
        }
    }
    Err(format!("Selected render endpoint disappeared: {target_id}"))
}

#[inline(always)]
fn f32_stereo_format(sample_rate: usize) -> WaveFormat {
    WaveFormat::new(32, 32, &SampleType::Float, sample_rate, 2, None)
}

#[inline(always)]
fn read_bytes_as_f32(bytes: &[u8], out: &mut Vec<f32>) {
    out.clear();
    let count = bytes.len() / 4;
    out.reserve(count);
    for chunk in bytes.chunks_exact(4) {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
}

#[inline(always)]
fn write_f32_to_bytes(samples: &[f32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 4);
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
}

fn run_loopback_healing(
    cfg: EngineConfig,
    stop: Arc<AtomicBool>,
    params: Arc<AtomicParams>,
    pre_spectrum: Arc<SpectrumState>,
    spectrum: Arc<SpectrumState>,
    ui_visible: Arc<AtomicBool>,
    tel: Arc<SharedTelemetry>,
) {
    let mut attempt = 0u32;
    while !stop.load(Ordering::Acquire) {
        let t_start = Instant::now();
        match run_loopback(&cfg, &stop, &params, &pre_spectrum, &spectrum, &ui_visible, &tel) {
            Ok(()) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                attempt = 0;
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
                tel.last_recovery_ms.store(t_start.elapsed().as_millis().min(99_999) as u32, Ordering::Relaxed);
                tel.set_status("Reconnecting output...");
            }
            Err(e) => {
                attempt = attempt.saturating_add(1);
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
                tel.set_error(Some(e));
                tel.set_status("Reconnecting...");
            }
        }
        let backoff = if attempt <= 2 { 120 } else { 280 };
        if sleep_interruptible(&stop, backoff) {
            break;
        }
    }
}

fn run_route_capture_healing(
    cfg: EngineConfig,
    stop: Arc<AtomicBool>,
    mut prod: ringbuf::HeapProd<f32>,
    tel: Arc<SharedTelemetry>,
    render_sr: Arc<AtomicU32>,
    rate_adj_bits: Arc<AtomicU32>,
) {
    let mut attempt = 0u32;
    while !stop.load(Ordering::Acquire) {
        match run_route_capture(&cfg, &stop, &mut prod, &tel, &render_sr, &rate_adj_bits) {
            Ok(()) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                attempt = 0;
            }
            Err(e) => {
                attempt = attempt.saturating_add(1);
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
                tel.set_error(Some(e));
            }
        }
        let backoff = if attempt <= 2 { 120 } else { 280 };
        if sleep_interruptible(&stop, backoff) {
            break;
        }
    }
}

fn run_route_render_healing(
    cfg: EngineConfig,
    stop: Arc<AtomicBool>,
    mut cons: ringbuf::HeapCons<f32>,
    params: Arc<AtomicParams>,
    pre_spectrum: Arc<SpectrumState>,
    spectrum: Arc<SpectrumState>,
    ui_visible: Arc<AtomicBool>,
    tel: Arc<SharedTelemetry>,
    render_sr: Arc<AtomicU32>,
    rate_adj_bits: Arc<AtomicU32>,
) {
    let mut attempt = 0u32;
    while !stop.load(Ordering::Acquire) {
        let t_start = Instant::now();
        match run_route_render(&cfg, &stop, &mut cons, &params, &pre_spectrum, &spectrum, &ui_visible, &tel, &render_sr, &rate_adj_bits) {
            Ok(()) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                attempt = 0;
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
                tel.last_recovery_ms.store(t_start.elapsed().as_millis().min(99_999) as u32, Ordering::Relaxed);
                tel.set_status("Reconnecting output...");
            }
            Err(e) => {
                attempt = attempt.saturating_add(1);
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
                tel.set_error(Some(e));
                tel.set_status("Reconnecting...");
            }
        }
        let occ = cons.occupied_len();
        if occ > 0 {
            cons.skip(occ);
        }
        let backoff = if attempt <= 2 { 120 } else { 280 };
        if sleep_interruptible(&stop, backoff) {
            break;
        }
    }
}

fn run_test_tone_healing(
    cfg: EngineConfig,
    stop: Arc<AtomicBool>,
    params: Arc<AtomicParams>,
    pre_spectrum: Arc<SpectrumState>,
    spectrum: Arc<SpectrumState>,
    ui_visible: Arc<AtomicBool>,
    tel: Arc<SharedTelemetry>,
) {
    while !stop.load(Ordering::Acquire) {
        match run_test_tone(&cfg, &stop, &params, &pre_spectrum, &spectrum, &ui_visible, &tel) {
            Ok(()) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                tel.recoveries.fetch_add(1, Ordering::Relaxed);
                tel.set_error(Some(e));
            }
        }
        if sleep_interruptible(&stop, 160) {
            break;
        }
    }
}

fn run_loopback(
    cfg: &EngineConfig,
    stop: &AtomicBool,
    params: &AtomicParams,
    pre_spectrum: &SpectrumState,
    spectrum: &SpectrumState,
    ui_visible: &AtomicBool,
    tel: &SharedTelemetry,
) -> Result<(), String> {
    let _mmcss = MmcssGuard::enter("Pro Audio");
    let _ = wasapi::initialize_mta();
    let device = open_device_by_id(Direction::Render, cfg.render_device_id.as_deref())?;
    let dev_name = device.get_friendlyname().unwrap_or_else(|_| "Default Output".into());

    let mut client = device.get_iaudioclient().map_err(|e| format!("AudioClient: {e}"))?;
    let mix = client.get_mixformat().map_err(|e| format!("MixFormat: {e}"))?;
    let sr = mix.get_samplespersec() as usize;
    let desired = f32_stereo_format(sr);
    let buffer_hns = (cfg.buffer_ms.clamp(5, 80) as i64) * 10_000;

    client
        .initialize_client(
            &desired,
            &Direction::Capture,
            &StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: buffer_hns,
            },
        )
        .map_err(|e| format!("Loopback init failed: {e}"))?;

    let event = client.set_get_eventhandle().map_err(|e| format!("Event handle: {e}"))?;
    let cap = client.get_audiocaptureclient().map_err(|e| format!("CaptureClient: {e}"))?;
    client.start_stream().map_err(|e| format!("Start stream: {e}"))?;

    tel.set_error(None);
    tel.sample_rate.store(sr as u32, Ordering::Relaxed);
    tel.set_active_output(&dev_name);
    tel.set_status(format!("Monitoring: {dev_name}"));

    let mut dsp = DspChain::new(sr as f32);
    let mut pre_analyzer = SpectrumAnalyzer::new(sr as f32);
    let mut analyzer = SpectrumAnalyzer::new(sr as f32);
    let mut pkt_buf: Vec<u8> = vec![0u8; 16_384];
    let mut raw: Vec<u8> = Vec::with_capacity(16_384);
    let mut samples: Vec<f32> = Vec::with_capacity(4096);

    while !stop.load(Ordering::Acquire) {
        let _ = event.wait_for_event(100);
        // Drain up to 32 queued packets into contiguous Vec<u8> and zero silent-flagged buffers.
        let mut cap_err = false;
        raw.clear();
        for _ in 0..32 {
            let next_sz = match cap.get_next_packet_size() {
                Ok(sz) => sz,
                Err(_) => {
                    cap_err = true;
                    break;
                }
            };
            if matches!(next_sz, Some(0)) {
                break;
            }
            let need_bytes = next_sz.unwrap_or(1024) as usize * 8;
            if pkt_buf.len() < need_bytes {
                pkt_buf.resize(need_bytes, 0);
            }
            match cap.read_from_device(&mut pkt_buf) {
                Ok((frames_read, info)) => {
                    let bytes_read = frames_read as usize * 8;
                    if bytes_read == 0 {
                        break;
                    }
                    if info.flags.silent {
                        raw.resize(raw.len() + bytes_read, 0);
                    } else {
                        raw.extend_from_slice(&pkt_buf[..bytes_read]);
                    }
                    if next_sz.is_none() {
                        break;
                    }
                }
                Err(_) => {
                    cap_err = true;
                    break;
                }
            }
        }
        if cap_err {
            break;
        }
        let avail_bytes = (raw.len() / 8) * 8; // stereo f32 = 8 bytes/frame
        if avail_bytes == 0 {
            continue;
        }
        read_bytes_as_f32(&raw[..avail_bytes], &mut samples);

        let frames = samples.len() / 2;
        if frames == 0 {
            continue;
        }

        let vis = ui_visible.load(Ordering::Relaxed);
        if vis {
            pre_analyzer.push_interleaved(&samples, pre_spectrum);
        }
        // Measure DSP cost live even in Monitor mode so user sees real HadUp CPU numbers
        let t0 = Instant::now();
        dsp.sync_from_atomic(params);
        let (in_l, in_r, out_l, out_r, gr) = dsp.process_interleaved_stereo(&mut samples);
        sanitize_buffer_inplace(&mut samples);
        let elapsed_us = t0.elapsed().as_secs_f32() * 1_000_000.0;
        let block_us = (frames as f32 / sr as f32) * 1_000_000.0;
        let cpu_pct = (elapsed_us / block_us.max(1.0)) * 100.0;

        tel.dsp_us_bits.store(elapsed_us.to_bits(), Ordering::Relaxed);
        tel.dsp_cpu_bits.store(cpu_pct.to_bits(), Ordering::Relaxed);
        params.store_meters(in_l, in_r, out_l, out_r, gr);
        params.store_match_gain_db(dsp.match_gain_db());
        if vis {
            analyzer.push_interleaved(&samples, spectrum);
        }
    }

    let _ = client.stop_stream();
    Ok(())
}

fn run_route_capture(
    cfg: &EngineConfig,
    stop: &AtomicBool,
    prod: &mut ringbuf::HeapProd<f32>,
    tel: &SharedTelemetry,
    render_sr: &AtomicU32,
    rate_adj_bits: &AtomicU32,
) -> Result<(), String> {
    let _mmcss = MmcssGuard::enter("Pro Audio");
    let _ = wasapi::initialize_mta();
    // Wait briefly for render thread to publish its exact hardware sample rate so both ends match.
    let mut waited_ms = 0u32;
    while render_sr.load(Ordering::Acquire) == 0 && !stop.load(Ordering::Acquire) && waited_ms < 1500 {
        thread::sleep(std::time::Duration::from_millis(10));
        waited_ms += 10;
    }
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let target_sr = {
        let r = render_sr.load(Ordering::Acquire);
        if r > 0 { r } else { tel.sample_rate.load(Ordering::Relaxed) }
    }
    .clamp(44_100, 96_000) as usize;

    let device = open_device_by_id(Direction::Capture, cfg.capture_device_id.as_deref())?;
    let mut client = device.get_iaudioclient().map_err(|e| format!("Capture AudioClient: {e}"))?;
    let buffer_hns = (cfg.buffer_ms.clamp(10, 80) as i64) * 10_000;

    let mut actual_cap_sr = target_sr;
    if client
        .initialize_client(
            &f32_stereo_format(target_sr),
            &Direction::Capture,
            &StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: buffer_hns,
            },
        )
        .is_err()
    {
        actual_cap_sr = 48_000;
        let mut fallback_client = device.get_iaudioclient().map_err(|e| format!("Capture AudioClient retry: {e}"))?;
        fallback_client
            .initialize_client(
                &f32_stereo_format(actual_cap_sr),
                &Direction::Capture,
                &StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: buffer_hns,
                },
            )
            .map_err(|e| format!("Capture init failed: {e}"))?;
        client = fallback_client;
    }

    let event = client.set_get_eventhandle().map_err(|e| format!("Capture event: {e}"))?;
    let cap = client.get_audiocaptureclient().map_err(|e| format!("CaptureClient: {e}"))?;
    client.start_stream().map_err(|e| format!("Capture start: {e}"))?;

    let mut resampler = StereoResampler::new(actual_cap_sr as u32, target_sr as u32);
    let mut pkt_buf: Vec<u8> = vec![0u8; 32_768];
    let mut samples: Vec<f32> = Vec::with_capacity(8_192);
    let mut resampled: Vec<f32> = Vec::with_capacity(8_192);
    let mut raw: Vec<u8> = Vec::with_capacity(32_768);

    while !stop.load(Ordering::Acquire) {
        let cur_target = render_sr.load(Ordering::Acquire);
        if cur_target > 0 && cur_target as usize != target_sr {
            // Output device changed sample rate; reopen capture to stay locked.
            break;
        }
        let _ = event.wait_for_event(100);
        // Drain up to 32 queued packets into contiguous Vec<u8> (zero VecDeque double-copy).
        let mut cap_err = false;
        raw.clear();
        for _ in 0..32 {
            let next_sz = match cap.get_next_packet_size() {
                Ok(sz) => sz,
                Err(e) => {
                    tel.set_error(Some(format!("Capture packet size error: {e}")));
                    cap_err = true;
                    break;
                }
            };
            if matches!(next_sz, Some(0)) {
                break;
            }
            let need_bytes = next_sz.unwrap_or(1024) as usize * 8;
            if pkt_buf.len() < need_bytes {
                pkt_buf.resize(need_bytes, 0);
            }
            match cap.read_from_device(&mut pkt_buf) {
                Ok((frames_read, info)) => {
                    let bytes_read = frames_read as usize * 8;
                    if bytes_read == 0 {
                        break;
                    }
                    if info.flags.silent {
                        raw.resize(raw.len() + bytes_read, 0);
                    } else {
                        raw.extend_from_slice(&pkt_buf[..bytes_read]);
                    }
                    if next_sz.is_none() {
                        break;
                    }
                }
                Err(e) => {
                    tel.set_error(Some(format!("Capture read error: {e}")));
                    cap_err = true;
                    break;
                }
            }
        }
        if cap_err {
            break;
        }
        let avail_bytes = (raw.len() / 8) * 8;
        if avail_bytes == 0 {
            continue;
        }
        read_bytes_as_f32(&raw[..avail_bytes], &mut samples);
        sanitize_buffer_inplace(&mut samples);
        let adj = f32::from_bits(rate_adj_bits.load(Ordering::Relaxed)) as f64;
        resampler.set_rate_adjust(adj);
        if resampler.is_passthrough() {
            let _ = prod.push_slice(&samples);
        } else {
            resampler.process_interleaved(&samples, &mut resampled);
            if !resampled.is_empty() {
                let _ = prod.push_slice(&resampled);
            }
        }
    }

    let _ = client.stop_stream();
    Ok(())
}

fn run_route_render(
    cfg: &EngineConfig,
    stop: &AtomicBool,
    cons: &mut ringbuf::HeapCons<f32>,
    params: &AtomicParams,
    pre_spectrum: &SpectrumState,
    spectrum: &SpectrumState,
    ui_visible: &AtomicBool,
    tel: &SharedTelemetry,
    render_sr: &AtomicU32,
    rate_adj_bits: &AtomicU32,
) -> Result<(), String> {
    let _mmcss = MmcssGuard::enter("Pro Audio");
    let _ = wasapi::initialize_mta();
    let (device, dev_name) = open_safe_route_render_device(cfg.render_device_id.as_deref())?;

    let mut client = device.get_iaudioclient().map_err(|e| format!("Render AudioClient: {e}"))?;
    let mix = client.get_mixformat().map_err(|e| format!("Render MixFormat: {e}"))?;
    let mut sr = (mix.get_samplespersec() as usize).clamp(8_000, 192_000);
    let buffer_hns = (cfg.buffer_ms.clamp(10, 80) as i64) * 10_000;

    if client
        .initialize_client(
            &f32_stereo_format(sr),
            &Direction::Render,
            &StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: buffer_hns,
            },
        )
        .is_err()
    {
        sr = 48_000usize;
        let mut fallback_client = device.get_iaudioclient().map_err(|e| format!("Render AudioClient retry: {e}"))?;
        fallback_client
            .initialize_client(
                &f32_stereo_format(sr),
                &Direction::Render,
                &StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: buffer_hns,
                },
            )
            .map_err(|e| format!("Render init failed: {e}"))?;
        client = fallback_client;
    }

    let event = client.set_get_eventhandle().map_err(|e| format!("Render event: {e}"))?;
    let ren = client.get_audiorenderclient().map_err(|e| format!("RenderClient: {e}"))?;
    let max_frames = client.get_buffer_size().map_err(|e| format!("BufferFrameCount: {e}"))? as usize;

    // Publish exact negotiated rate before starting capture handshake.
    render_sr.store(sr as u32, Ordering::Release);
    tel.sample_rate.store(sr as u32, Ordering::Relaxed);

    client.start_stream().map_err(|e| format!("Render start: {e}"))?;
    tel.set_error(None);
    tel.set_active_output(&dev_name);
    tel.set_status(format!("Enhancing -> {dev_name}"));

    let mut dsp = DspChain::new(sr as f32);
    let mut pre_analyzer = SpectrumAnalyzer::new(sr as f32);
    let mut analyzer = SpectrumAnalyzer::new(sr as f32);
    let mut block: Vec<f32> = Vec::with_capacity(max_frames * 2);
    let mut byte_buf: Vec<u8> = Vec::with_capacity(max_frames * 8);
    let extra_cushion = (sr * 2 * 10) / 1000; // +10 ms startup cushion avoids cold-start underrun
    let prefill_samples = ((sr * 2 * cfg.buffer_ms.clamp(15, 40) as usize) / 1000)
        .max(max_frames * 2)
        + extra_cushion;
    let mut primed = false;
    let mut last_out = (0.0_f32, 0.0_f32);
    // Center PI target at prefill_samples so locked streams stay bit-exact at ratio=1.0 (0% resampler CPU).
    let mut rate_adj = RateAdjuster::new(prefill_samples);

    while !stop.load(Ordering::Acquire) {
        let _ = event.wait_for_event(100);
        let pad = match client.get_current_padding() {
            Ok(p) => p as usize,
            Err(e) => return Err(format!("Render padding error: {e}")),
        };
        let frames = max_frames.saturating_sub(pad);
        if frames == 0 {
            continue;
        }
        let needed = frames * 2;
        if primed {
            let ratio = rate_adj.update(cons.occupied_len()) as f32;
            rate_adj_bits.store(ratio.to_bits(), Ordering::Relaxed);
        } else {
            rate_adj_bits.store(1.0_f32.to_bits(), Ordering::Relaxed);
        }
        let did_skip = if let Some(skip) = compute_drift_skip_ms(cons.occupied_len(), needed, sr, cfg.buffer_ms) {
            cons.skip(skip);
            rate_adj.reset();
            rate_adj_bits.store(1.0_f32.to_bits(), Ordering::Relaxed);
            tel.drift_skips.fetch_add(1, Ordering::Relaxed);
            true
        } else {
            false
        };

        block.resize(needed, 0.0);
        if !primed {
            if cons.occupied_len() < prefill_samples {
                block.fill(0.0);
            } else {
                primed = true;
                let got = cons.pop_slice(&mut block);
                if got < needed {
                    block[got..].fill(0.0);
                }
            }
        } else {
            let got = cons.pop_slice(&mut block);
            if got < needed {
                let tail_frames = (needed - got) / 2;
                let fade_frames = tail_frames.min(16);
                let (fl, fr) = if got >= 2 {
                    (block[got - 2], block[got - 1])
                } else {
                    last_out
                };
                if fade_frames > 0 {
                    let inv = 1.0 / (fade_frames as f32 + 1.0);
                    for f in 0..fade_frames {
                        let gain = 1.0 - (f as f32 + 1.0) * inv;
                        let i = got + f * 2;
                        block[i] = fl * gain;
                        block[i + 1] = fr * gain;
                    }
                }
                let silence_start = (got + fade_frames * 2).min(needed);
                block[silence_start..].fill(0.0);
                last_out = (0.0, 0.0);
                if cons.occupied_len() == 0 {
                    tel.underruns.fetch_add(1, Ordering::Relaxed);
                    primed = false;
                }
            }
        }

        // Apply short 64-frame (~1.3 ms) linear crossfade after a drift skip to eliminate hard clicks.
        if did_skip && frames >= 2 {
            let fade_frames = frames.min(64);
            let inv = 1.0 / fade_frames as f32;
            for f in 0..fade_frames {
                let t = (f as f32 + 1.0) * inv;
                let i = f * 2;
                block[i] = last_out.0 * (1.0 - t) + block[i] * t;
                block[i + 1] = last_out.1 * (1.0 - t) + block[i + 1] * t;
            }
        }

        let vis = ui_visible.load(Ordering::Relaxed);
        if vis {
            pre_analyzer.push_interleaved(&block, pre_spectrum);
        }
        let t0 = Instant::now();
        dsp.sync_from_atomic(params);
        let (in_l, in_r, out_l, out_r, gr) = dsp.process_interleaved_stereo(&mut block);
        sanitize_buffer_inplace(&mut block);
        if needed >= 2 {
            last_out = (block[needed - 2], block[needed - 1]);
        }
        let elapsed_us = t0.elapsed().as_secs_f32() * 1_000_000.0;
        let block_us = (frames as f32 / sr as f32) * 1_000_000.0;

        write_f32_to_bytes(&block, &mut byte_buf);
        if let Err(e) = ren.write_to_device(frames, &byte_buf, None) {
            return Err(format!("Render write error: {e}"));
        }

        tel.dsp_us_bits.store(elapsed_us.to_bits(), Ordering::Relaxed);
        tel.dsp_cpu_bits.store(((elapsed_us / block_us.max(1.0)) * 100.0).to_bits(), Ordering::Relaxed);
        params.store_meters(in_l, in_r, out_l, out_r, gr);
        params.store_match_gain_db(dsp.match_gain_db());
        if vis {
            analyzer.push_interleaved(&block, spectrum);
        }
    }

    let _ = client.stop_stream();
    Ok(())
}

/// Built-in pleasant stereo acoustic audition loop so the user can immediately A/B
/// Normal / Gaming / Music presets & sliders directly on their headphones/speakers.
fn run_test_tone(
    cfg: &EngineConfig,
    stop: &AtomicBool,
    params: &AtomicParams,
    pre_spectrum: &SpectrumState,
    spectrum: &SpectrumState,
    ui_visible: &AtomicBool,
    tel: &SharedTelemetry,
) -> Result<(), String> {
    let _ = wasapi::initialize_mta();
    let device = open_device_by_id(Direction::Render, cfg.render_device_id.as_deref())?;
    let dev_name = device.get_friendlyname().unwrap_or_else(|_| "Default Output".into());

    let mut client = device.get_iaudioclient().map_err(|e| format!("AudioClient: {e}"))?;
    let mix = client.get_mixformat().map_err(|e| format!("MixFormat: {e}"))?;
    let sr = (mix.get_samplespersec() as usize).clamp(8_000, 192_000);
    let desired = f32_stereo_format(sr);
    let buffer_hns = (cfg.buffer_ms.clamp(5, 80) as i64) * 10_000;

    client
        .initialize_client(
            &desired,
            &Direction::Render,
            &StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: buffer_hns,
            },
        )
        .map_err(|e| format!("Audition init failed: {e}"))?;

    let event = client.set_get_eventhandle().map_err(|e| format!("Event: {e}"))?;
    let ren = client.get_audiorenderclient().map_err(|e| format!("RenderClient: {e}"))?;
    let max_frames = client.get_buffer_size().map_err(|e| format!("BufferFrameCount: {e}"))? as usize;
    client.start_stream().map_err(|e| format!("Start: {e}"))?;

    tel.set_error(None);
    tel.sample_rate.store(sr as u32, Ordering::Relaxed);
    tel.set_active_output(&dev_name);
    tel.set_status(format!("Auditioning -> {dev_name}"));

    let mut dsp = DspChain::new(sr as f32);
    let mut pre_analyzer = SpectrumAnalyzer::new(sr as f32);
    let mut analyzer = SpectrumAnalyzer::new(sr as f32);
    let mut block: Vec<f32> = Vec::with_capacity(max_frames * 2);
    let mut byte_buf: Vec<u8> = Vec::with_capacity(max_frames * 8);

    let mut sample_idx: u64 = 0;
    let sr_f = sr as f32;
    let tau = std::f32::consts::TAU;

    while !stop.load(Ordering::Acquire) {
        let _ = event.wait_for_event(100);
        let pad = client.get_current_padding().unwrap_or(0) as usize;
        let frames = max_frames.saturating_sub(pad);
        if frames == 0 {
            continue;
        }
        block.clear();
        for _ in 0..frames {
            let t = sample_idx as f32 / sr_f;
            sample_idx = sample_idx.wrapping_add(1);

            // Warm musical synth bed + kick pulse + airy shimmer to showcase Bass/Clarity/Surround/Dynamics
            let beat = t % 0.5;
            let kick_env = (-beat * 14.0).exp();
            let kick_f = 54.0 + 70.0 * (-beat * 28.0).exp();
            let kick = (tau * kick_f * beat).sin() * kick_env * 0.28;

            let bar = (t * 0.5) as usize % 4;
            let roots = [110.0, 87.31, 98.0, 130.81];
            let r = roots[bar];
            let pad_l = 0.09 * (tau * r * t).sin() + 0.06 * (tau * (r * 1.5) * t).sin() + 0.04 * (tau * (r * 2.003) * t).sin();
            let pad_r = 0.09 * (tau * (r * 1.002) * t).sin() + 0.06 * (tau * (r * 1.498) * t).sin() + 0.04 * (tau * (r * 2.0) * t).sin();

            // Crisp hi-hat/step tick for testing Gaming footsteps & Clarity
            let step = (t + 0.25) % 0.5;
            let tick_env = (-step * 65.0).exp();
            let pan = (t * 0.8).sin() * 0.5 + 0.5;
            let tick = ((tau * 3100.0 * step).sin() + 0.5 * (tau * 6800.0 * step).sin()) * tick_env * 0.08;

            block.push(kick + pad_l + tick * (1.0 - pan));
            block.push(kick + pad_r + tick * pan);
        }

        let vis = ui_visible.load(Ordering::Relaxed);
        if vis {
            pre_analyzer.push_interleaved(&block, pre_spectrum);
        }
        let t0 = Instant::now();
        dsp.sync_from_atomic(params);
        let (in_l, in_r, out_l, out_r, gr) = dsp.process_interleaved_stereo(&mut block);
        sanitize_buffer_inplace(&mut block);
        let elapsed_us = t0.elapsed().as_secs_f32() * 1_000_000.0;
        let block_us = (frames as f32 / sr_f) * 1_000_000.0;

        write_f32_to_bytes(&block, &mut byte_buf);
        if ren.write_to_device(frames, &byte_buf, None).is_err() {
            break;
        }

        tel.dsp_us_bits.store(elapsed_us.to_bits(), Ordering::Relaxed);
        tel.dsp_cpu_bits.store(((elapsed_us / block_us.max(1.0)) * 100.0).to_bits(), Ordering::Relaxed);
        params.store_meters(in_l, in_r, out_l, out_r, gr);
        params.store_match_gain_db(dsp.match_gain_db());
        if vis {
            analyzer.push_interleaved(&block, spectrum);
        }
    }

    let _ = client.stop_stream();
    Ok(())
}
