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
}
