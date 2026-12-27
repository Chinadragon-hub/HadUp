use std::sync::atomic::{AtomicU32, Ordering};
use rustfft::{num_complex::Complex, FftPlanner};

pub const FFT_SIZE: usize = 4096;
pub const NUM_BINS: usize = 48;

/// Lock-free 48-band logarithmic spectrum snapshot written by the audio analyzer and read by UI.
pub struct SpectrumState {
    bins: [AtomicU32; NUM_BINS],
}

impl Default for SpectrumState {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumState {
    pub fn new() -> Self {
        Self {
            bins: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
        }
    }

    pub fn write(&self, values: &[f32; NUM_BINS]) {
        for (i, &v) in values.iter().enumerate() {
            self.bins[i].store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn read(&self) -> [f32; NUM_BINS] {
        let mut out = [0.0_f32; NUM_BINS];
        for i in 0..NUM_BINS {
            out[i] = f32::from_bits(self.bins[i].load(Ordering::Relaxed));
        }
        out
    }
}

/// Reusable FFT analyzer (runs on the audio thread or a tiny helper buffer; allocates once on init).
pub struct SpectrumAnalyzer {
    fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    window: [f32; FFT_SIZE],
    ring: [f32; FFT_SIZE],
    ring_pos: usize,
    samples_since_fft: usize,
    scratch: Vec<Complex<f32>>,
    input: Vec<Complex<f32>>,
    smoothed: [f32; NUM_BINS],
    bin_edges: [(usize, usize); NUM_BINS],
}

impl SpectrumAnalyzer {
    pub fn new(sample_rate: f32) -> Self {
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let mut window = [0.0_f32; FFT_SIZE];
        for (i, w) in window.iter_mut().enumerate() {
            // Hann window
            *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
        }
        let bin_edges = compute_log_edges(sample_rate);
        let scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
        Self {
            fft,
            window,
            ring: [0.0; FFT_SIZE],
            ring_pos: 0,
            samples_since_fft: 0,
            scratch,
            input: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            smoothed: [0.0; NUM_BINS],
            bin_edges,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.bin_edges = compute_log_edges(sample_rate);
    }

    /// Feed interleaved stereo samples and periodically publish updated 48-band levels.
    pub fn push_interleaved(&mut self, stereo: &[f32], out: &SpectrumState) {
        for frame in stereo.chunks_exact(2) {
            self.ring[self.ring_pos] = 0.5 * (frame[0] + frame[1]);
            self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
            self.samples_since_fft += 1;
        }
        // Refresh spectrum roughly every ~768 frames (~62.5 Hz @ 48 kHz) for smooth 60 fps UI
        if self.samples_since_fft >= 768 {
            self.samples_since_fft = 0;
            self.compute_and_publish(out);
        }
    }

    fn compute_and_publish(&mut self, out: &SpectrumState) {
        for i in 0..FFT_SIZE {
            let s = self.ring[(self.ring_pos + i) % FFT_SIZE];
            self.input[i] = Complex::new(s * self.window[i], 0.0);
        }
        self.fft.process_with_scratch(&mut self.input, &mut self.scratch);

        let inv_norm = 2.0 / FFT_SIZE as f32;
        for b in 0..NUM_BINS {
            let (lo, hi) = self.bin_edges[b];
            let mut max_mag = 0.0_f32;
            for k in lo..hi.max(lo + 1) {
                let c = self.input[k];
                let mag = (c.re * c.re + c.im * c.im).sqrt() * inv_norm;
                if mag > max_mag {
                    max_mag = mag;
                }
            }
            // Map -62 dBFS .. -2 dBFS -> 0.0 .. 1.0 with slight high-frequency tilt for natural visual balance
            let db = 20.0 * max_mag.max(1e-5).log10() + (b as f32) * 0.16;
            let norm = ((db + 62.0) / 60.0).clamp(0.0, 1.0);
            // Fast attack, smooth decay
            let prev = self.smoothed[b];
            let val = if norm > prev {
                prev * 0.25 + norm * 0.75
            } else {
                prev * 0.80 + norm * 0.20
            };
            self.smoothed[b] = val;
        }
        out.write(&self.smoothed);
    }
}

fn compute_log_edges(sample_rate: f32) -> [(usize, usize); NUM_BINS] {
    let sr = sample_rate.max(8_000.0);
    let f_min = 32.0_f32;
    let f_max = (sr * 0.45).min(18_000.0);
    let ratio = f_max / f_min;
    let half = FFT_SIZE / 2;
    let mut edges = [(1usize, 2usize); NUM_BINS];
    for i in 0..NUM_BINS {
        let f0 = f_min * ratio.powf(i as f32 / NUM_BINS as f32);
        let f1 = f_min * ratio.powf((i + 1) as f32 / NUM_BINS as f32);
        let k0 = ((f0 * FFT_SIZE as f32) / sr).floor() as usize;
        let k1 = ((f1 * FFT_SIZE as f32) / sr).ceil() as usize;
        let lo = k0.clamp(1, half - 2);
        let hi = k1.clamp(lo + 1, half - 1);
        edges[i] = (lo, hi);
    }
    edges
}
