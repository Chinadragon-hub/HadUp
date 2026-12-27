use crate::biquad::flush_denormal;

/// Fixed-size, zero-allocation stereo Ambience engine (4 parallel damped combs + 2 series allpasses).
/// Carefully tuned for subtle spatial depth without smearing footsteps or vocals.
const COMB_TUNING_48K: [usize; 4] = [1213, 1367, 1523, 1699];
const ALLPASS_TUNING_48K: [usize; 2] = [241, 353];
const STEREO_SPREAD: usize = 23;

const MAX_COMB: usize = 4096;
const MAX_AP: usize = 1024;

#[derive(Clone)]
struct Comb {
    buf: [f32; MAX_COMB],
    len: usize,
    idx: usize,
    filter_store: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self { buf: [0.0; MAX_COMB], len: len.clamp(16, MAX_COMB - 1), idx: 0, filter_store: 0.0 }
    }
    fn set_len(&mut self, len: usize) {
        self.len = len.clamp(16, MAX_COMB - 1);
        if self.idx >= self.len {
            self.idx = 0;
        }
    }
    fn reset(&mut self) {
        self.buf[..self.len].fill(0.0);
        self.idx = 0;
        self.filter_store = 0.0;
    }
    #[inline(always)]
    fn process(&mut self, input: f32, feedback: f32, damp1: f32, damp2: f32) -> f32 {
        let out = self.buf[self.idx];
        self.filter_store = flush_denormal(out * damp2 + self.filter_store * damp1);
        self.buf[self.idx] = flush_denormal(input + self.filter_store * feedback);
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        out
    }
}

#[derive(Clone)]
struct AllPass {
    buf: [f32; MAX_AP],
    len: usize,
    idx: usize,
}

impl AllPass {
    fn new(len: usize) -> Self {
        Self { buf: [0.0; MAX_AP], len: len.clamp(8, MAX_AP - 1), idx: 0 }
    }
    fn set_len(&mut self, len: usize) {
        self.len = len.clamp(8, MAX_AP - 1);
        if self.idx >= self.len {
            self.idx = 0;
        }
    }
    fn reset(&mut self) {
        self.buf[..self.len].fill(0.0);
        self.idx = 0;
    }
    #[inline(always)]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let out = -input + buf_out;
        self.buf[self.idx] = flush_denormal(input + buf_out * 0.5);
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        out
    }
}

pub struct AmbienceReverb {
    comb_l: [Comb; 4],
    comb_r: [Comb; 4],
    ap_l: [AllPass; 2],
    ap_r: [AllPass; 2],
    active: bool,
}

impl AmbienceReverb {
    pub fn new(sample_rate: f32) -> Self {
        let scale = (sample_rate.max(8_000.0) / 48_000.0).clamp(0.25, 2.2);
        let comb_l = COMB_TUNING_48K.map(|n| Comb::new((n as f32 * scale) as usize));
        let comb_r = COMB_TUNING_48K.map(|n| Comb::new(((n + STEREO_SPREAD) as f32 * scale) as usize));
        let ap_l = ALLPASS_TUNING_48K.map(|n| AllPass::new((n as f32 * scale) as usize));
        let ap_r = ALLPASS_TUNING_48K.map(|n| AllPass::new(((n + STEREO_SPREAD) as f32 * scale) as usize));
        Self { comb_l, comb_r, ap_l, ap_r, active: false }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let scale = (sample_rate.max(8_000.0) / 48_000.0).clamp(0.25, 2.2);
        for (i, &n) in COMB_TUNING_48K.iter().enumerate() {
            self.comb_l[i].set_len((n as f32 * scale) as usize);
            self.comb_r[i].set_len(((n + STEREO_SPREAD) as f32 * scale) as usize);
        }
        for (i, &n) in ALLPASS_TUNING_48K.iter().enumerate() {
            self.ap_l[i].set_len((n as f32 * scale) as usize);
            self.ap_r[i].set_len(((n + STEREO_SPREAD) as f32 * scale) as usize);
        }
    }

    pub fn reset(&mut self) {
        for c in self.comb_l.iter_mut().chain(self.comb_r.iter_mut()) {
            c.reset();
        }
        for a in self.ap_l.iter_mut().chain(self.ap_r.iter_mut()) {
            a.reset();
        }
        self.active = false;
    }

    /// `amount` in `0.0..=1.0` (wet mix stays tasteful: max ~0.24 so mix remains crisp).
    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32, amount: f32) -> (f32, f32) {
        if amount < 1e-4 {
            if self.active {
                self.reset();
            }
            return (l, r);
        }
        self.active = true;
        let mono_in = (l + r) * 0.032;
        let feedback = 0.62 + 0.16 * amount;
        let damp1 = 0.48 - 0.14 * amount;
        let damp2 = 1.0 - damp1;

        let mut wet_l = 0.0;
        let mut wet_r = 0.0;
        for i in 0..4 {
            wet_l += self.comb_l[i].process(mono_in, feedback, damp1, damp2);
            wet_r += self.comb_r[i].process(mono_in, feedback, damp1, damp2);
        }
        for i in 0..2 {
            wet_l = self.ap_l[i].process(wet_l);
            wet_r = self.ap_r[i].process(wet_r);
        }
        let wet_mix = amount * 0.24;
        (l + wet_l * wet_mix, r + wet_r * wet_mix)
    }
}
