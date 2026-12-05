//! Small DSP building blocks. Everything here is allocation-free after construction.

use std::f32::consts::{PI, TAU};

#[inline]
pub fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

#[inline]
pub fn fast_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Cheap xorshift noise, deterministic per instance.
#[derive(Clone, Copy)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniform in [0, 1).
    #[inline]
    pub fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    /// Uniform in [-1, 1).
    #[inline]
    pub fn bipolar(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// Band-limited (polyBLEP) waveform at phase `p` in [0,1) with phase increment `dt`.
#[inline]
pub fn wave_sample(wave: crate::params::Wave, p: f32, dt: f32, pw: f32) -> f32 {
    use crate::params::Wave;
    match wave {
        Wave::Sine => (p * TAU).sin(),
        Wave::Triangle => {
            let v = if p < 0.5 { 4.0 * p - 1.0 } else { 3.0 - 4.0 * p };
            v
        }
        Wave::Saw => 2.0 * p - 1.0 - poly_blep(p, dt),
        Wave::Square => {
            let mut v = if p < pw { 1.0 } else { -1.0 };
            v += poly_blep(p, dt);
            let mut p2 = p - pw;
            if p2 < 0.0 {
                p2 += 1.0;
            }
            v -= poly_blep(p2, dt);
            v
        }
        // Inharmonic two-operator FM: metallic, hollow percussion tones.
        Wave::Metal => {
            let m = (p * TAU * 3.53).sin();
            (p * TAU + 2.4 * m).sin()
        }
        // Wavefolded sine, rich in odd harmonics; `pw` sets the fold depth.
        Wave::Fold => {
            let x = (p * TAU).sin() * (1.0 + pw * 6.0);
            (x * PI * 0.5).sin()
        }
        // Bell: 1:3.5 FM pair plus a quiet upper partial.
        Wave::Bell => {
            let m = (p * TAU * 3.5).sin();
            0.8 * (p * TAU + 1.6 * m).sin() + 0.2 * (p * TAU * 2.76).sin()
        }
    }
}

/// Waveshaper morph applied per oscillator.
#[inline]
pub fn shape(x: f32, amt: f32) -> f32 {
    if amt <= 0.0001 {
        return x;
    }
    let folded = (x * (1.0 + amt * 5.0) * PI * 0.5).sin();
    x + (folded - x) * amt
}

/// Linear-attack, exponential-decay/release ADSR.
#[derive(Clone, Copy, Default)]
pub struct Adsr {
    pub value: f32,
    stage: Stage,
    attack_inc: f32,
    decay_coef: f32,
    release_coef: f32,
    sustain: f32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Stage {
    #[default]
    Idle,
    Attack,
    Decay,
    Release,
}

#[inline]
fn coef(ms: f32, sr: f32) -> f32 {
    let samples = (ms * 0.001 * sr).max(1.0);
    // Reaches ~-60 dB (0.1%) after `ms`.
    1.0 - (-6.9 / samples).exp()
}

impl Adsr {
    pub fn set(&mut self, a_ms: f32, d_ms: f32, s: f32, r_ms: f32, sr: f32) {
        self.attack_inc = if a_ms <= 0.05 { 1.0 } else { 1.0 / (a_ms * 0.001 * sr) };
        self.decay_coef = coef(d_ms, sr);
        self.release_coef = coef(r_ms, sr);
        self.sustain = s;
    }
    pub fn gate_on(&mut self, from_zero: bool) {
        if from_zero {
            self.value = 0.0;
        }
        self.stage = Stage::Attack;
    }
    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }
    pub fn stage(&self) -> Stage {
        self.stage
    }
    pub fn is_active(&self) -> bool {
        self.stage != Stage::Idle
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.value += self.attack_inc;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.value += (self.sustain - self.value) * self.decay_coef;
            }
            Stage::Release => {
                self.value -= self.value * self.release_coef;
                if self.value < 1.0e-4 {
                    self.value = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.value
    }
}

/// Topology-preserving-transform state variable filter (Cytomic / Simper).
#[derive(Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

pub struct SvfOut {
    pub lp: f32,
    pub bp: f32,
    pub hp: f32,
}

impl Svf {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    #[inline]
    pub fn process(&mut self, x: f32, g: f32, k: f32) -> SvfOut {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        SvfOut { lp: v2, bp: v1, hp: x - k * v1 - v2 }
    }
}

/// Zero-delay-feedback 4-pole ladder with a saturating input stage.
#[derive(Clone, Copy, Default)]
pub struct Ladder {
    s: [f32; 4],
    y: f32,
}

impl Ladder {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// `g` = tan(pi fc / fs), `res` in 0..1 (self-oscillates near 1), `drive` >= 1.
    /// Feedback uses the previous output (one sample of delay), which is plenty
    /// at audio rates and keeps the resonance well behaved under heavy drive.
    #[inline]
    pub fn process(&mut self, x: f32, g: f32, res: f32, drive: f32, acid: bool) -> f32 {
        let k = res * 4.0;
        let gg = g / (1.0 + g);
        // The acid variant feeds back less of the dry signal, keeping the bass under heavy resonance.
        let comp = if acid { 0.5 } else { 0.0 };
        let input = fast_tanh((x * drive - k * (self.y - comp * x)) * 0.8) * 1.25;
        let mut v = input;
        for i in 0..4 {
            let vn = (v - self.s[i]) * gg;
            let y = vn + self.s[i];
            self.s[i] = y + vn;
            v = if acid && i == 0 { fast_tanh(y) } else { y };
        }
        self.y = v;
        v * (1.0 + k * 0.25)
    }
}

/// One-pole lowpass usable as a parameter smoother or tone control.
#[derive(Clone, Copy, Default)]
pub struct OnePole {
    pub z: f32,
}

impl OnePole {
    #[inline]
    pub fn lp(&mut self, x: f32, a: f32) -> f32 {
        self.z += (x - self.z) * a;
        self.z
    }
    #[inline]
    pub fn hp(&mut self, x: f32, a: f32) -> f32 {
        x - self.lp(x, a)
    }
}

/// Coefficient for a one-pole filter with cutoff `fc` Hz.
#[inline]
pub fn onepole_coef(fc: f32, sr: f32) -> f32 {
    1.0 - (-TAU * fc / sr).exp()
}

/// Coefficient for a smoother with time constant `ms`.
#[inline]
pub fn smooth_coef(ms: f32, sr: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (ms * 0.001 * sr)).exp()
    }
}

pub fn lfo_value(shape: crate::params::LfoShape, phase: f32, held: f32) -> f32 {
    use crate::params::LfoShape;
    match shape {
        LfoShape::Sine => (phase * TAU).sin(),
        LfoShape::Triangle => {
            if phase < 0.25 {
                phase * 4.0
            } else if phase < 0.75 {
                2.0 - phase * 4.0
            } else {
                phase * 4.0 - 4.0
            }
        }
        LfoShape::SawUp => phase * 2.0 - 1.0,
        LfoShape::SawDown => 1.0 - phase * 2.0,
        LfoShape::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        LfoShape::SampleHold => held,
    }
}

/// Swing-warped step position. Returns (step index, position within step 0..1).
pub fn swung_step(pos_in_steps: f64, swing: f64) -> (i64, f64) {
    let pair = (pos_in_steps / 2.0).floor();
    let t = pos_in_steps - pair * 2.0;
    let sw = swing.clamp(0.0, 0.75) * 0.5;
    let split = 1.0 + sw;
    if t < split {
        (pair as i64 * 2, t / split)
    } else {
        (pair as i64 * 2 + 1, (t - split) / (2.0 - split))
    }
}

// ---------------------------------------------------------------- effects

pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    pub fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(4)], pos: 0 }
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    #[inline]
    pub fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
    }
    /// Fractional read `delay` samples behind the last write.
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let len = self.buf.len();
        let d = delay.clamp(1.0, (len - 2) as f32);
        let i = d.floor() as usize;
        let f = d - i as f32;
        let a = self.buf[(self.pos + len - i) % len];
        let b = self.buf[(self.pos + len - i - 1) % len];
        a + (b - a) * f
    }
}

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len], pos: 0, store: 0.0 }
    }
    #[inline]
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.buf[self.pos] = x + self.store * feedback;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len], pos: 0 }
    }
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        let out = b - x;
        self.buf[self.pos] = x + b * 0.5;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
        out
    }
}

/// Freeverb-style stereo reverb.
pub struct Reverb {
    combs: [Vec<Comb>; 2],
    aps: [Vec<Allpass>; 2],
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
        const APS: [usize; 4] = [556, 441, 341, 225];
        let scale = sr / 44_100.0;
        let mk = |spread: usize| {
            (
                COMBS.iter().map(|&l| Comb::new(((l + spread) as f32 * scale) as usize)).collect(),
                APS.iter().map(|&l| Allpass::new(((l + spread) as f32 * scale) as usize)).collect(),
            )
        };
        let (cl, al) = mk(0);
        let (cr, ar) = mk(23);
        Self { combs: [cl, cr], aps: [al, ar] }
    }
    pub fn clear(&mut self) {
        for side in self.combs.iter_mut() {
            for c in side.iter_mut() {
                c.buf.fill(0.0);
                c.store = 0.0;
            }
        }
        for side in self.aps.iter_mut() {
            for a in side.iter_mut() {
                a.buf.fill(0.0);
            }
        }
    }
    #[inline]
    pub fn process(&mut self, l: f32, r: f32, size: f32, damp: f32) -> (f32, f32) {
        let input = (l + r) * 0.015;
        let fb = 0.7 + size * 0.28;
        let damp = damp * 0.4;
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            let mut acc = 0.0;
            for c in self.combs[ch].iter_mut() {
                acc += c.process(input, fb, damp);
            }
            for a in self.aps[ch].iter_mut() {
                acc = a.process(acc);
            }
            out[ch] = acc;
        }
        (out[0], out[1])
    }
}

/// Stereo phaser made of first-order allpass stages.
#[derive(Default)]
pub struct Phaser {
    z: [[f32; 12]; 2],
    fb: [f32; 2],
}

impl Phaser {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// `lfo` in -1..1 for each channel.
    #[inline]
    pub fn process(
        &mut self,
        x: [f32; 2],
        lfo: [f32; 2],
        depth: f32,
        feedback: f32,
        stages: usize,
        mix: f32,
        sr: f32,
    ) -> [f32; 2] {
        let mut out = [0.0; 2];
        for ch in 0..2 {
            // Sweep 200 Hz .. ~6 kHz.
            let m = 0.5 + 0.5 * lfo[ch] * depth;
            let fc = 200.0 * 30f32.powf(m);
            let t = (PI * fc / sr).tan();
            let a = (t - 1.0) / (t + 1.0);
            let mut v = x[ch] + self.fb[ch] * feedback * 0.9;
            for i in 0..stages.min(12) {
                let y = a * v + self.z[ch][i];
                self.z[ch][i] = v - a * y;
                v = y;
            }
            self.fb[ch] = v;
            out[ch] = x[ch] * (1.0 - mix * 0.5) + v * mix * 0.5;
        }
        out
    }
}

// ---------------------------------------------------------------- expansion building blocks

/// Integer hash (lowbias32). Used for reproducible randomness: the same seed, lane, step and
/// generation always give the same value, so evolved patterns replay identically in the song.
#[inline]
pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
pub fn hash4(a: u32, b: u32, c: u32, d: u32) -> u32 {
    hash32(a ^ hash32(b.wrapping_add(0x9e37_79b9) ^ hash32(c.wrapping_add(0x85eb_ca6b) ^ hash32(d.wrapping_add(0xc2b2_ae35)))))
}

/// Uniform in [0, 1) from four keys.
#[inline]
pub fn hash_unit(a: u32, b: u32, c: u32, d: u32) -> f32 {
    (hash4(a, b, c, d) >> 8) as f32 / (1u32 << 24) as f32
}

/// The shared nonlinear stage (kick distortion, rumble drive, multiband drive). `amt` 0..1.
/// Output stays roughly within +-1 for inputs within +-1.
#[inline]
pub fn shape_sample(t: crate::xparams::ShapeType, x: f32, amt: f32) -> f32 {
    use crate::xparams::ShapeType;
    let g = 1.0 + amt * 18.0;
    match t {
        ShapeType::Tape => {
            let y = fast_tanh(x * g);
            y / fast_tanh(g).max(0.5)
        }
        ShapeType::Tube => {
            // Asymmetric: positive half compresses earlier, adding even harmonics.
            let y = x * g;
            let y = if y >= 0.0 { fast_tanh(y * 1.2) } else { fast_tanh(y * 0.8) * 1.1 };
            y * 0.95
        }
        ShapeType::Hard => (x * g).clamp(-1.0, 1.0) * 0.9,
        ShapeType::Fold => {
            let y = x * (1.0 + amt * 6.0);
            (y * PI * 0.5).sin()
        }
        ShapeType::Rectify => {
            let y = fast_tanh(x * g);
            (y + amt * (y.abs() - y) * 0.9) * 0.9
        }
        ShapeType::Crush => {
            let steps = 2f32.powf(10.0 - amt * 8.0);
            ((x * g * 0.5).clamp(-1.0, 1.0) * steps).round() / steps
        }
    }
}

/// RBJ biquad, transposed direct form II.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn set(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        let ia = 1.0 / a0;
        self.b0 = b0 * ia;
        self.b1 = b1 * ia;
        self.b2 = b2 * ia;
        self.a1 = a1 * ia;
        self.a2 = a2 * ia;
    }
    fn w(fc: f32, sr: f32) -> (f32, f32) {
        let w = TAU * (fc / sr).clamp(1e-5, 0.49);
        (w.cos(), w.sin())
    }
    pub fn set_lp(&mut self, fc: f32, q: f32, sr: f32) {
        let (c, s) = Self::w(fc, sr);
        let al = s / (2.0 * q.max(0.05));
        self.set((1.0 - c) * 0.5, 1.0 - c, (1.0 - c) * 0.5, 1.0 + al, -2.0 * c, 1.0 - al);
    }
    pub fn set_hp(&mut self, fc: f32, q: f32, sr: f32) {
        let (c, s) = Self::w(fc, sr);
        let al = s / (2.0 * q.max(0.05));
        self.set((1.0 + c) * 0.5, -(1.0 + c), (1.0 + c) * 0.5, 1.0 + al, -2.0 * c, 1.0 - al);
    }
    /// Band-pass with 0 dB peak gain.
    pub fn set_bp(&mut self, fc: f32, q: f32, sr: f32) {
        let (c, s) = Self::w(fc, sr);
        let al = s / (2.0 * q.max(0.05));
        self.set(al, 0.0, -al, 1.0 + al, -2.0 * c, 1.0 - al);
    }
    pub fn set_notch(&mut self, fc: f32, q: f32, sr: f32) {
        let (c, s) = Self::w(fc, sr);
        let al = s / (2.0 * q.max(0.05));
        self.set(1.0, -2.0 * c, 1.0, 1.0 + al, -2.0 * c, 1.0 - al);
    }
    pub fn set_peak(&mut self, fc: f32, q: f32, gain_db: f32, sr: f32) {
        let (c, s) = Self::w(fc, sr);
        let a = 10f32.powf(gain_db / 40.0);
        let al = s / (2.0 * q.max(0.05));
        self.set(1.0 + al * a, -2.0 * c, 1.0 - al * a, 1.0 + al / a, -2.0 * c, 1.0 - al / a);
    }
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// 4th-order Linkwitz-Riley split into (low, high). low + high is allpass (flat magnitude).
#[derive(Clone, Copy, Default)]
pub struct Crossover {
    lp: [Biquad; 2],
    hp: [Biquad; 2],
    fc: f32,
}

impl Crossover {
    pub fn set(&mut self, fc: f32, sr: f32) {
        if (fc - self.fc).abs() < 0.01 {
            return;
        }
        self.fc = fc;
        for b in self.lp.iter_mut() {
            b.set_lp(fc, std::f32::consts::FRAC_1_SQRT_2, sr);
        }
        for b in self.hp.iter_mut() {
            b.set_hp(fc, std::f32::consts::FRAC_1_SQRT_2, sr);
        }
    }
    #[inline]
    pub fn split(&mut self, x: f32) -> (f32, f32) {
        let l0 = self.lp[0].process(x);
        let l = self.lp[1].process(l0);
        let h0 = self.hp[0].process(x);
        let h = self.hp[1].process(h0);
        (l, h)
    }
}

/// 2x oversampling around a nonlinearity: zero-stuffing up, 4th-order Butterworth both ways.
#[derive(Clone, Copy)]
pub struct Oversampler2x {
    up: [Biquad; 2],
    down: [Biquad; 2],
}

impl Default for Oversampler2x {
    fn default() -> Self {
        let mut up = [Biquad::default(); 2];
        let mut down = [Biquad::default(); 2];
        // Cut at 0.45 of the original Nyquist, normalised to the 2x rate.
        for (i, q) in [0.541_196_1, 1.306_563].into_iter().enumerate() {
            up[i].set_lp(0.2, q, 1.0);
            down[i].set_lp(0.2, q, 1.0);
        }
        Self { up, down }
    }
}

impl Oversampler2x {
    #[inline]
    pub fn process(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        let a0 = self.up[0].process(x * 2.0);
        let a = self.up[1].process(a0);
        let b0 = self.up[0].process(0.0);
        let b = self.up[1].process(b0);
        let ya = f(a);
        let yb = f(b);
        let d0 = self.down[0].process(ya);
        self.down[1].process(d0);
        let d1 = self.down[0].process(yb);
        self.down[1].process(d1)
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Pair of allpass chains whose outputs are ~90 degrees apart over 20 Hz..20 kHz
/// (Olli Niemitalo's coefficients). Used by the frequency shifter.
#[derive(Clone, Copy, Default)]
pub struct Hilbert {
    a: [[f32; 4]; 4],
    b: [[f32; 4]; 4],
    b_delay: f32,
}

const HILBERT_A: [f32; 4] = [0.692_387_8, 0.936_065_4, 0.988_229_5, 0.998_748_8];
const HILBERT_B: [f32; 4] = [0.402_192_1, 0.856_171_1, 0.972_290_9, 0.995_288_5];

impl Hilbert {
    #[inline]
    fn chain(state: &mut [[f32; 4]; 4], coefs: &[f32; 4], mut x: f32) -> f32 {
        for (st, &c) in state.iter_mut().zip(coefs) {
            let a = c * c;
            // st = [x1, x2, y1, y2]
            let y = a * (x + st[3]) - st[1];
            st[1] = st[0];
            st[0] = x;
            st[3] = st[2];
            st[2] = y;
            x = y;
        }
        x
    }
    /// Returns (in-phase, quadrature).
    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let i = Self::chain(&mut self.a, &HILBERT_A, x);
        let q = Self::chain(&mut self.b, &HILBERT_B, x);
        // The first chain is delayed by one sample to line the pair up at 90 degrees.
        let i_out = self.b_delay;
        self.b_delay = i;
        (i_out, q)
    }
}

/// In-place iterative radix-2 complex FFT with precomputed tables. Allocates only in `new`.
pub struct Fft {
    n: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<usize>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let rev = (0..n).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        let cos = (0..n / 2).map(|i| (TAU * i as f32 / n as f32).cos()).collect();
        let sin = (0..n / 2).map(|i| (TAU * i as f32 / n as f32).sin()).collect();
        Self { n, cos, sin, rev }
    }
    /// Forward transform when `inverse` is false (unnormalised both ways).
    pub fn run(&self, re: &mut [f32], im: &mut [f32], inverse: bool) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let wr = self.cos[k * step];
                    let wi = sign * self.sin[k * step];
                    let a = start + k;
                    let b = a + half;
                    let xr = re[b] * wr - im[b] * wi;
                    let xi = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len <<= 1;
        }
    }
}

/// Peak-ish envelope follower with separate attack / release.
#[derive(Clone, Copy, Default)]
pub struct Follower {
    pub env: f32,
    att: f32,
    rel: f32,
}

impl Follower {
    pub fn set(&mut self, attack_ms: f32, release_ms: f32, sr: f32) {
        self.att = smooth_coef(attack_ms, sr);
        self.rel = smooth_coef(release_ms, sr);
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let c = if a > self.env { self.att } else { self.rel };
        self.env += (a - self.env) * c;
        self.env
    }
}

/// DC blocker.
#[derive(Clone, Copy, Default)]
pub struct DcBlock {
    x1: f32,
    y1: f32,
}

impl DcBlock {
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + 0.995 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Equal-power pan gains for `pan` in -1..1.
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2)
}

#[inline]
pub fn semis_to_ratio(st: f32) -> f32 {
    (st * (std::f32::consts::LN_2 / 12.0)).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swing_zero_is_straight() {
        assert_eq!(swung_step(3.25, 0.0), (3, 0.25));
        assert_eq!(swung_step(0.0, 0.0), (0, 0.0));
    }

    #[test]
    fn swing_delays_offbeat() {
        let (s, _) = swung_step(1.1, 0.5);
        assert_eq!(s, 0, "offbeat should start late with swing");
        let (s, _) = swung_step(1.3, 0.5);
        assert_eq!(s, 1);
    }

    #[test]
    fn adsr_reaches_sustain_and_releases() {
        let mut e = Adsr::default();
        e.set(1.0, 10.0, 0.5, 10.0, 48_000.0);
        e.gate_on(true);
        for _ in 0..4800 {
            e.next();
        }
        assert!((e.value - 0.5).abs() < 0.01);
        e.gate_off();
        for _ in 0..4800 {
            e.next();
        }
        assert!(!e.is_active());
    }

    #[test]
    fn ladder_is_stable_at_full_resonance() {
        let mut l = Ladder::default();
        let g = (PI * 1000.0 / 48_000.0).tan();
        let mut rng = Rng::new(7);
        let mut peak = 0.0f32;
        for _ in 0..96_000 {
            let y = l.process(rng.bipolar(), g, 1.0, 2.0, true);
            assert!(y.is_finite());
            peak = peak.max(y.abs());
        }
        assert!(peak < 10.0, "peak {peak}");
    }

    #[test]
    fn hilbert_outputs_are_in_quadrature() {
        let sr = 48_000.0;
        for f in [100.0f32, 1000.0, 8000.0] {
            let mut h = Hilbert::default();
            let mut lo = f32::MAX;
            let mut hi = 0.0f32;
            for n in 0..48_000 {
                let x = (TAU * f * n as f32 / sr).sin();
                let (i, q) = h.process(x);
                if n > 4800 {
                    let m = (i * i + q * q).sqrt();
                    lo = lo.min(m);
                    hi = hi.max(m);
                }
            }
            assert!(hi - lo < 0.06, "{f} Hz: magnitude ripple {lo}..{hi}");
        }
    }

    #[test]
    fn fft_round_trips() {
        let fft = Fft::new(256);
        let mut re: Vec<f32> = (0..256).map(|i| ((i * 7) % 13) as f32 - 6.0).collect();
        let orig = re.clone();
        let mut im = vec![0.0; 256];
        fft.run(&mut re, &mut im, false);
        fft.run(&mut re, &mut im, true);
        for (a, b) in re.iter().zip(&orig) {
            assert!((a / 256.0 - b).abs() < 1e-3);
        }
    }

    #[test]
    fn crossover_sums_flat() {
        let sr = 48_000.0;
        let mut x = Crossover::default();
        x.set(500.0, sr);
        // Energy of low+high should equal the input's for a sine anywhere in the band.
        for f in [80.0f32, 500.0, 3000.0] {
            let mut x = x;
            let (mut ein, mut eout) = (0.0f32, 0.0f32);
            for n in 0..48_000 {
                let s = (TAU * f * n as f32 / sr).sin();
                let (l, h) = x.split(s);
                if n > 4800 {
                    ein += s * s;
                    eout += (l + h) * (l + h);
                }
            }
            assert!((eout / ein - 1.0).abs() < 0.02, "{f}: {}", eout / ein);
        }
    }

    #[test]
    fn oversampler_passes_low_frequencies() {
        let mut o = Oversampler2x::default();
        let sr = 48_000.0;
        let mut peak = 0.0f32;
        for n in 0..9600 {
            let y = o.process((TAU * 1000.0 * n as f32 / sr).sin(), |v| v);
            if n > 960 {
                peak = peak.max(y.abs());
            }
        }
        assert!((peak - 1.0).abs() < 0.05, "peak {peak}");
    }
}
