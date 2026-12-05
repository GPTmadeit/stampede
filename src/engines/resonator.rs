//! Physical Resonator: a bank of up to 12 two-pole modal resonators tuned to the measured or
//! theoretical mode ratios of real objects. Excited by impulses / noise bursts on triggers (MIDI,
//! percussion hits, kick hits) and optionally fed continuously by another sound source.

use crate::dsp::*;
use crate::xparams::{ResoExciter, ResoModel, ResoParams, ResoTrigger};
use nih_plug::prelude::Enum;

pub const MODES: usize = 12;

/// Mode frequency ratios per model.
const RATIOS: [[f32; MODES]; 8] = [
    // Membrane (ideal circular membrane, Bessel zeros)
    [1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501, 3.600, 3.652, 4.060, 4.154],
    // Metal plate
    [1.0, 1.63, 2.71, 3.04, 3.67, 4.46, 5.33, 6.09, 6.71, 7.60, 8.42, 9.30],
    // Metal bar (free-free beam)
    [1.0, 2.756, 5.404, 8.933, 13.344, 18.638, 24.81, 31.87, 39.81, 48.63, 58.33, 68.92],
    // Tube (closed at one end: odd harmonics)
    [1.0, 3.0, 5.0, 7.0, 9.0, 11.0, 13.0, 15.0, 17.0, 19.0, 21.0, 23.0],
    // String (harmonic; stiffness stretches it)
    [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0],
    // Drumhead (tuned tom with air loading pulls modes toward harmonic)
    [1.0, 1.50, 1.98, 2.44, 2.89, 3.33, 3.75, 4.16, 4.58, 5.00, 5.42, 5.84],
    // Hollow body (wooden box)
    [1.0, 1.42, 2.11, 2.81, 3.62, 4.30, 5.24, 6.01, 6.93, 7.75, 8.70, 9.60],
    // Resonant surface (glass / stone slab)
    [1.0, 2.32, 4.25, 6.63, 9.38, 12.22, 15.40, 18.9, 22.6, 26.5, 30.6, 35.0],
];

#[derive(Clone, Copy)]
pub struct ResoSnap {
    pub on: bool,
    pub level: f32,
    pub model: ResoModel,
    pub trigger: ResoTrigger,
    pub lane: usize,
    pub exciter: ResoExciter,
    pub freq: f32,
    pub key_track: bool,
    pub decay_ms: f32,
    pub damping: f32,
    pub stiffness: f32,
    pub material: f32,
    pub exc_amount: f32,
    pub exc_noise: f32,
    pub bright: f32,
    pub density: usize,
    pub inharm: f32,
    pub pan: f32,
    pub width: f32,
}

impl ResoSnap {
    pub fn read(p: &ResoParams) -> Self {
        Self {
            on: p.on.value(),
            level: p.level.value(),
            model: p.model.value(),
            trigger: p.trigger.value(),
            lane: p.lane.value().max(0) as usize,
            exciter: p.exciter.value(),
            freq: p.freq.value(),
            key_track: p.key_track.value(),
            decay_ms: p.decay.value(),
            damping: p.damping.value(),
            stiffness: p.stiffness.value(),
            material: p.material.value(),
            exc_amount: p.exc_amount.value(),
            exc_noise: p.exc_noise.value(),
            bright: p.brightness.value(),
            density: p.density.value().clamp(1, MODES as i32) as usize,
            inharm: p.inharmonicity.value(),
            pan: p.pan.value(),
            width: p.width.value(),
        }
    }

    pub fn takes_midi(&self) -> bool {
        matches!(self.trigger, ResoTrigger::Midi | ResoTrigger::MidiPerc | ResoTrigger::All)
    }
    pub fn takes_perc(&self, lane: usize) -> bool {
        matches!(self.trigger, ResoTrigger::Perc | ResoTrigger::MidiPerc | ResoTrigger::All)
            && (self.lane == 0 || self.lane == lane + 1)
    }
    pub fn takes_kick(&self) -> bool {
        matches!(self.trigger, ResoTrigger::Kick | ResoTrigger::All)
    }
}

#[derive(Clone, Copy, Default)]
struct Mode {
    a1: f32,
    a2: f32,
    gain: f32,
    /// Gain for continuous audio: (1 - r) keeps the peak response near unity at any decay.
    again: f32,
    y1: f32,
    y2: f32,
    pl: f32,
    pr: f32,
    live: bool,
}

pub struct Resonator {
    sr: f32,
    modes: [Mode; MODES],
    note_ratio: f32,
    impulse: f32,
    noise_env: f32,
    noise_dec: f32,
    exc_lp: OnePole,
    rng: Rng,
    /// The settings the coefficients were computed for.
    key: [f32; 10],
    pub meter: f32,
    pub hits: u32,
}

impl Resonator {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            modes: [Mode::default(); MODES],
            note_ratio: 1.0,
            impulse: 0.0,
            noise_env: 0.0,
            noise_dec: 0.999,
            exc_lp: OnePole::default(),
            rng: Rng::new(0x5E50),
            key: [-1.0; 10],
            meter: 0.0,
            hits: 0,
        }
    }

    pub fn reset(&mut self) {
        for m in self.modes.iter_mut() {
            m.y1 = 0.0;
            m.y2 = 0.0;
        }
        self.impulse = 0.0;
        self.noise_env = 0.0;
        self.meter = 0.0;
    }

    pub fn trigger(&mut self, s: &ResoSnap, vel: f32, note: Option<u8>, pitch_offset: f32) {
        if s.key_track {
            if let Some(n) = note {
                self.note_ratio = semis_to_ratio(n as f32 - 60.0 + pitch_offset);
            } else {
                self.note_ratio = semis_to_ratio(pitch_offset);
            }
        }
        self.impulse += vel * s.exc_amount * (1.0 - s.exc_noise * 0.6);
        self.noise_env = vel * s.exc_noise.max(if s.exciter == ResoExciter::Noise { 0.8 } else { 0.0 });
        let burst_ms = if s.exciter == ResoExciter::Noise { 30.0 } else { 4.0 + (1.0 - s.bright) * 10.0 };
        self.noise_dec = (-6.9 / (burst_ms * 0.001 * self.sr)).exp();
        self.hits = self.hits.wrapping_add(1);
    }

    /// Recomputes the mode coefficients if anything that affects them moved.
    pub fn retune(&mut self, s: &ResoSnap, freq_mod_st: f32, decay_mod: f32, bright_mod: f32) {
        let key = [
            s.freq * self.note_ratio,
            freq_mod_st,
            s.decay_ms,
            decay_mod,
            s.damping + s.stiffness * 10.0,
            s.material + s.inharm * 10.0,
            s.bright + bright_mod,
            s.density as f32 + 100.0 * s.model.to_index() as f32,
            s.width + s.pan * 10.0,
            0.0,
        ];
        if key.iter().zip(&self.key).all(|(a, b)| (a - b).abs() < 1e-4) {
            return;
        }
        self.key = key;
        let sr = self.sr;
        let base = s.freq * self.note_ratio * semis_to_ratio(freq_mod_st);
        let decay = s.decay_ms * 2f32.powf(decay_mod * 2.0);
        let bright = (s.bright + bright_mod).clamp(0.0, 1.0);
        let ratios = &RATIOS[s.model.to_index()];
        let max_ratio = ratios[s.density - 1].max(1.0);
        for (n, m) in self.modes.iter_mut().enumerate() {
            let mut ratio = ratios[n];
            ratio *= (1.0 + s.stiffness * 0.015 * (n * n) as f32).sqrt();
            if s.inharm > 0.0 && n > 0 {
                ratio *= 1.0 + s.inharm * (hash_unit(n as u32, s.model.to_index() as u32, 77, 3) - 0.5) * 0.35;
            }
            let f = base * ratio;
            if n >= s.density || f >= sr * 0.45 {
                m.live = false;
                continue;
            }
            m.live = true;
            let rel = (ratio - 1.0) / max_ratio;
            let t60 = decay / (1.0 + s.damping * 6.0 * rel * (1.5 - s.material));
            let r = (-6.9 / (t60.max(5.0) * 0.001 * sr)).exp();
            let w = std::f32::consts::TAU * f / sr;
            m.a1 = 2.0 * r * w.cos();
            m.a2 = r * r;
            // sin(w) normalises the impulse response to unit amplitude.
            let tilt = 1.0 / (1.0 + n as f32 * (1.0 - bright) * 1.2);
            let mat = if n == 0 { 1.0 } else { 0.45 + 0.55 * s.material.max(bright * 0.5) };
            m.gain = w.sin() * tilt * mat;
            m.again = (1.0 - r) * 2.0 * tilt * mat;
            let side = if n % 2 == 0 { -1.0 } else { 1.0 };
            let pan = (s.pan + side * s.width * (0.3 + 0.7 * n as f32 / MODES as f32)).clamp(-1.0, 1.0);
            let (pl, pr) = pan_gains(pan);
            m.pl = pl;
            m.pr = pr;
        }
        let live = self.modes.iter().filter(|m| m.live).count().max(1) as f32;
        let norm = 1.0 / live.sqrt();
        for m in self.modes.iter_mut() {
            m.gain *= norm;
            m.again *= norm;
        }
    }

    /// `audio` is the continuous excitation (already selected by the caller).
    #[inline]
    pub fn process(&mut self, s: &ResoSnap, audio: f32) -> (f32, f32) {
        let mut e = self.impulse;
        self.impulse = 0.0;
        if self.noise_env > 1e-4 {
            e += self.rng.bipolar() * self.noise_env * 0.5;
            self.noise_env *= self.noise_dec;
        }
        let lp = 0.05 + 0.95 * s.bright * s.bright;
        let x = self.exc_lp.lp(e, lp) * (1.0 + (1.0 - lp) * 4.0);
        let a = if matches!(s.exciter, ResoExciter::Synth | ResoExciter::Perc | ResoExciter::External) {
            audio * s.exc_amount * 2.0
        } else {
            0.0
        };
        let (mut l, mut r) = (0.0, 0.0);
        for m in self.modes.iter_mut() {
            if !m.live {
                continue;
            }
            let y = m.gain * x + m.again * a + m.a1 * m.y1 - m.a2 * m.y2;
            m.y2 = m.y1;
            m.y1 = y;
            l += y * m.pl;
            r += y * m.pr;
        }
        let l = fast_tanh(l * s.level * 1.2);
        let r = fast_tanh(r * s.level * 1.2);
        self.meter = self.meter * 0.999 + (l.abs() + r.abs()) * 0.0005;
        if !l.is_finite() || !r.is_finite() {
            self.reset();
            return (0.0, 0.0);
        }
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membrane_rings_at_its_frequency_and_decays() {
        let sr = 48_000.0;
        let p = ResoParams::default();
        let mut s = ResoSnap::read(&p);
        s.density = 1;
        s.key_track = false;
        let mut r = Resonator::new(sr);
        r.retune(&s, 0.0, 0.0, 0.0);
        r.trigger(&s, 1.0, None, 0.0);
        let out: Vec<f32> = (0..48_000).map(|_| r.process(&s, 0.0).0).collect();
        assert!(out.iter().all(|v| v.is_finite()));
        let seg = &out[2400..12_000];
        let zc = seg.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / (seg.len() as f32 / sr);
        assert!((zc - s.freq).abs() < s.freq * 0.05, "rings at {zc}, expected {}", s.freq);
        let early = out[1000..3000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let late = out[40_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(late < early * 0.2, "should decay: {early} -> {late}");
    }

    #[test]
    fn every_model_is_stable_with_audio_input() {
        use nih_plug::prelude::Enum;
        let sr = 48_000.0;
        for i in 0..ResoModel::variants().len() {
            let p = ResoParams::default();
            let mut s = ResoSnap::read(&p);
            s.model = ResoModel::from_index(i);
            s.exciter = ResoExciter::Synth;
            s.decay_ms = 8000.0;
            s.damping = 0.0;
            let mut r = Resonator::new(sr);
            r.retune(&s, 0.0, 0.0, 0.0);
            let mut rng = Rng::new(3);
            for n in 0..48_000 {
                if n % 6000 == 0 {
                    r.trigger(&s, 1.0, Some(60), 0.0);
                }
                let (l, rr) = r.process(&s, rng.bipolar());
                assert!(l.is_finite() && rr.is_finite() && l.abs() <= 1.01);
            }
        }
    }
}
