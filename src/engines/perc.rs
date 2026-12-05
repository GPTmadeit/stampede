//! Tribal Percussion voices: each lane plays one synthesized instrument built from up to three
//! decaying modal partials with a pitch drop, a filtered noise "skin" and a click. The models
//! follow the spectra of the real drums (membrane modes for congas/frame drums, wood bar modes for
//! woodblocks, inharmonic plate modes for metal), with tune / decay / tone on every lane.

use crate::dsp::*;
use crate::xparams::{PercInstrument, PercLaneParams};
use nih_plug::prelude::Enum;
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct InstDef {
    f: f32,
    ratios: [f32; 3],
    gains: [f32; 3],
    /// Decay multiplier per partial (higher partials die faster).
    pdec: [f32; 3],
    penv_st: f32,
    penv_ms: f32,
    noise: f32,
    nfreq: f32,
    nq: f32,
    /// 0 = low-pass, 1 = band-pass, 2 = high-pass
    ntype: u8,
    ndec_ms: f32,
    dec_ms: f32,
    click: f32,
    drive: f32,
    shaker: bool,
}

const fn def(
    f: f32,
    ratios: [f32; 3],
    gains: [f32; 3],
    pdec: [f32; 3],
    penv: (f32, f32),
    noise: (f32, f32, f32, u8, f32),
    dec_ms: f32,
    click: f32,
    drive: f32,
    shaker: bool,
) -> InstDef {
    InstDef {
        f,
        ratios,
        gains,
        pdec,
        penv_st: penv.0,
        penv_ms: penv.1,
        noise: noise.0,
        nfreq: noise.1,
        nq: noise.2,
        ntype: noise.3,
        ndec_ms: noise.4,
        dec_ms,
        click,
        drive,
        shaker,
    }
}

const INSTRUMENTS: [InstDef; 12] = [
    // Conga: open tone with a slapped skin
    def(196.0, [1.0, 1.52, 2.27], [1.0, 0.35, 0.15], [1.0, 0.6, 0.4], (4.0, 14.0), (0.18, 1800.0, 1.2, 1, 40.0), 280.0, 0.35, 0.0, false),
    // Bongo: higher, tighter
    def(392.0, [1.0, 1.59, 2.42], [1.0, 0.38, 0.2], [1.0, 0.55, 0.35], (6.0, 9.0), (0.22, 3200.0, 1.3, 1, 25.0), 150.0, 0.4, 0.0, false),
    // Tom
    def(110.0, [1.0, 1.5, 2.0], [1.0, 0.25, 0.1], [1.0, 0.7, 0.5], (11.0, 40.0), (0.1, 2400.0, 0.8, 0, 60.0), 450.0, 0.25, 0.1, false),
    // Hand drum (djembe-ish slap)
    def(165.0, [1.0, 2.1, 3.15], [1.0, 0.45, 0.25], [1.0, 0.45, 0.3], (3.0, 18.0), (0.32, 1300.0, 1.0, 1, 50.0), 230.0, 0.45, 0.0, false),
    // Frame drum: low, boomy, lots of skin
    def(88.0, [1.0, 1.594, 2.136], [1.0, 0.5, 0.32], [1.0, 0.8, 0.6], (2.0, 30.0), (0.35, 900.0, 0.9, 1, 120.0), 650.0, 0.2, 0.0, false),
    // Taiko: huge, low, a little driven
    def(58.0, [1.0, 1.48, 2.1], [1.0, 0.42, 0.2], [1.0, 0.7, 0.5], (8.0, 60.0), (0.25, 1500.0, 0.7, 0, 200.0), 950.0, 0.3, 0.35, false),
    // Rim
    def(1700.0, [1.0, 2.4, 3.8], [1.0, 0.5, 0.2], [1.0, 0.6, 0.4], (0.0, 1.0), (0.4, 3500.0, 0.8, 2, 20.0), 45.0, 0.8, 0.0, false),
    // Woodblock (free wooden bar modes)
    def(880.0, [1.0, 2.756, 5.404], [1.0, 0.25, 0.08], [1.0, 0.5, 0.3], (2.0, 5.0), (0.05, 3000.0, 1.0, 1, 10.0), 95.0, 0.3, 0.0, false),
    // Shaker: grainy high noise
    def(0.0, [1.0, 1.0, 1.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], (0.0, 1.0), (1.0, 6500.0, 0.7, 2, 70.0), 70.0, 0.0, 0.0, true),
    // Clave
    def(2500.0, [1.0, 3.93, 6.1], [1.0, 0.15, 0.05], [1.0, 0.4, 0.3], (0.0, 1.0), (0.03, 4000.0, 1.0, 1, 5.0), 75.0, 0.3, 0.0, false),
    // Metal perc: inharmonic plate modes
    def(540.0, [1.0, 2.71, 4.46], [1.0, 0.7, 0.5], [1.0, 0.85, 0.7], (1.0, 8.0), (0.12, 6000.0, 0.8, 2, 30.0), 420.0, 0.4, 0.0, false),
    // Organic impact: low thud with dirt and a big pitch drop
    def(46.0, [1.0, 1.33, 2.7], [1.0, 0.6, 0.35], [1.0, 0.6, 0.4], (14.0, 30.0), (0.55, 800.0, 0.8, 0, 150.0), 320.0, 0.5, 0.45, false),
];

#[derive(Clone, Copy)]
pub struct LaneSnap {
    pub on: bool,
    pub inst: PercInstrument,
    pub tune: f32,
    pub decay: f32,
    pub tone: f32,
    pub level: f32,
    pub pan: f32,
}

impl LaneSnap {
    pub fn read(p: &PercLaneParams) -> Self {
        Self {
            on: p.on.value(),
            inst: p.instrument.value(),
            tune: p.tune.value(),
            decay: p.decay.value(),
            tone: p.tone.value(),
            level: p.level.value(),
            pan: p.pan.value(),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct PercVoice {
    active: bool,
    ph: [f32; 3],
    inc: [f32; 3],
    env: [f32; 3],
    coef: [f32; 3],
    gain: [f32; 3],
    penv: f32,
    pcoef: f32,
    pst: f32,
    nenv: f32,
    ncoef: f32,
    ngain: f32,
    nf: Svf,
    ng: f32,
    nk: f32,
    ntype: u8,
    cenv: f32,
    cgain: f32,
    drive: f32,
    shaker: bool,
    grain: f32,
    xfade: f32,
    last: f32,
    pub flash: f32,
}

#[inline]
fn dec(ms: f32, sr: f32) -> f32 {
    (-6.9 / (ms.max(0.5) * 0.001 * sr)).exp()
}

impl PercVoice {
    /// `tune_mod` in semitones, `decay_mod` / `tone_mod` add to the 0..1 knobs.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger(&mut self, s: &LaneSnap, vel: f32, accent: f32, tune_mod: f32, decay_mod: f32, tone_mod: f32, sr: f32) {
        let d = &INSTRUMENTS[s.inst.to_index()];
        let tone = (s.tone + tone_mod + accent * 0.25).clamp(0.0, 1.0);
        let dmul = 2f32.powf(((s.decay + decay_mod).clamp(0.0, 1.0) - 0.5) * 4.0);
        let ratio = semis_to_ratio(s.tune + tune_mod);
        self.xfade = self.last;
        self.active = true;
        for i in 0..3 {
            let f = (d.f * ratio * d.ratios[i]).min(sr * 0.45);
            self.inc[i] = f / sr;
            self.ph[i] = 0.0;
            self.env[i] = 1.0;
            self.coef[i] = dec(d.dec_ms * dmul * d.pdec[i], sr);
            // Tone tilts the partial balance.
            let tilt = if i == 0 { 1.0 } else { (0.4 + 1.2 * tone).powf(i as f32) };
            self.gain[i] = d.gains[i] * tilt;
        }
        self.penv = 1.0;
        self.pcoef = dec(d.penv_ms, sr);
        self.pst = d.penv_st * (1.0 + accent * 0.3);
        self.nenv = 1.0;
        self.ncoef = dec(d.ndec_ms * dmul.sqrt(), sr);
        self.ngain = d.noise * (0.5 + tone);
        let nf = (d.nfreq * semis_to_ratio((s.tune + tune_mod) * 0.5) * 2f32.powf((tone - 0.5) * 2.0)).clamp(40.0, sr * 0.45);
        self.ng = (std::f32::consts::PI * nf / sr).tan();
        self.nk = 1.0 / d.nq;
        self.ntype = d.ntype;
        self.cenv = 1.0;
        self.cgain = d.click * (0.6 + 0.8 * tone);
        self.drive = d.drive;
        self.shaker = d.shaker;
        // Keep the summed partials near unity whatever the model.
        let total: f32 = self.gain.iter().sum();
        if total > 1.2 {
            for g in self.gain.iter_mut() {
                *g *= 1.2 / total;
            }
        }
        let amp = vel * (1.0 + accent * 0.6);
        for g in self.gain.iter_mut() {
            *g *= amp;
        }
        self.ngain *= amp;
        self.cgain *= amp;
        self.flash = 1.0;
    }

    #[inline]
    pub fn process(&mut self, rng: &mut Rng) -> f32 {
        if !self.active {
            self.xfade *= 0.85;
            self.last = self.xfade;
            return self.xfade;
        }
        let pr = semis_to_ratio(self.pst * self.penv);
        self.penv *= self.pcoef;
        let mut x = 0.0;
        for i in 0..3 {
            self.env[i] *= self.coef[i];
            if self.gain[i] == 0.0 {
                continue;
            }
            self.ph[i] = (self.ph[i] + self.inc[i] * pr).fract();
            x += (self.ph[i] * TAU).sin() * self.env[i] * self.gain[i];
        }
        let n = rng.bipolar();
        let o = self.nf.process(n, self.ng, self.nk);
        let mut noise = match self.ntype {
            0 => o.lp,
            1 => o.bp * 1.6,
            _ => o.hp,
        };
        if self.shaker {
            // Beads hitting the shell: grainy amplitude.
            if rng.unit() < 0.02 {
                self.grain = 0.6 + rng.unit() * 0.8;
            }
            self.grain *= 0.995;
            noise *= self.grain;
            // A soft swell instead of a hard attack.
            noise *= (1.0 - self.nenv).min(0.25) * 4.0 * self.nenv + self.nenv * 0.15;
        }
        x += noise * self.nenv * self.ngain;
        self.nenv *= self.ncoef;
        x += (n * 0.5 + 0.5) * self.cenv * self.cgain;
        self.cenv *= 0.8;
        if self.drive > 0.0 {
            let g = 1.0 + self.drive * 6.0;
            x = fast_tanh(x * g) / fast_tanh(g);
        }
        if self.env[0] < 1e-4 && self.nenv < 1e-4 {
            self.active = false;
        }
        self.flash *= 0.9995;
        let y = x * 0.8 + self.xfade;
        self.xfade *= 0.85;
        self.last = y;
        y
    }

    pub fn active(&self) -> bool {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xparams::PercLaneParams;

    #[test]
    fn every_instrument_sounds_and_stops() {
        let sr = 48_000.0;
        let p: PercLaneParams = crate::xparams::XParams::default().perc_lanes.into_iter().next().unwrap();
        for i in 0..PercInstrument::variants().len() {
            let mut s = LaneSnap::read(&p);
            s.inst = PercInstrument::from_index(i);
            let mut v = PercVoice::default();
            let mut rng = Rng::new(9);
            v.trigger(&s, 1.0, 1.0, 0.0, 0.0, 0.0, sr);
            let out: Vec<f32> = (0..(sr as usize * 3)).map(|_| v.process(&mut rng)).collect();
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(out.iter().all(|x| x.is_finite()));
            assert!(peak > 0.05 && peak < 3.0, "instrument {i} peak {peak}");
            assert!(!v.active(), "instrument {i} never ends");
        }
    }
}
