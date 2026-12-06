//! Tribal Percussion voices: each lane plays one synthesized instrument built from up to three
//! decaying modal partials with a pitch drop, a filtered noise "skin" and a click. The models
//! follow the spectra of the real drums (membrane modes for congas/frame drums, wood bar modes for
//! woodblocks, inharmonic plate modes for metal), with tune / decay / tone on every lane.
//!
//! A lane can also play a loaded sample (see `samples.rs`), alone or layered with the model:
//! tune repitches it, decay shortens it, tone turns into a low-pass / high-pass sweep.

use crate::dsp::*;
use crate::samples::SampleData;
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
    pub sample_mix: f32,
    pub sample_start: f32,
    pub sample_reverse: bool,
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
            sample_mix: p.sample_mix.value(),
            sample_start: p.sample_start.value(),
            sample_reverse: p.sample_reverse.value(),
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
    smp: SampleVoice,
}

/// Playback of a lane's sample.
#[derive(Clone, Copy, Default)]
struct SampleVoice {
    active: bool,
    pos: f64,
    inc: f64,
    gain: f32,
    env: f32,
    coef: f32,
    /// 0 = off, 1 = low-pass, 2 = high-pass
    filt: u8,
    g: f32,
    f: [Svf; 2],
    xfade: [f32; 2],
    last: [f32; 2],
}

#[inline]
fn dec(ms: f32, sr: f32) -> f32 {
    (-6.9 / (ms.max(0.5) * 0.001 * sr)).exp()
}

impl PercVoice {
    /// `tune_mod` in semitones, `decay_mod` / `tone_mod` add to the 0..1 knobs. `smp` is the
    /// lane's loaded sample, if any.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger(
        &mut self,
        s: &LaneSnap,
        smp: Option<&SampleData>,
        vel: f32,
        accent: f32,
        tune_mod: f32,
        decay_mod: f32,
        tone_mod: f32,
        sr: f32,
    ) {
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

        // ---- sample layer: below 50% mix the model stays at full level, above it the sample does.
        match smp {
            Some(d) if s.sample_mix > 0.0 && !d.is_empty() => {
                let synth = (2.0 * (1.0 - s.sample_mix)).min(1.0);
                if synth <= 0.0 {
                    self.active = false;
                } else if synth < 1.0 {
                    for g in self.gain.iter_mut() {
                        *g *= synth;
                    }
                    self.ngain *= synth;
                    self.cgain *= synth;
                }
                let decay = (s.decay + decay_mod).clamp(0.0, 1.0);
                // Accents lift the model's tone but would high-pass a sample, so they don't apply here.
                let tone = (s.tone + tone_mod).clamp(0.0, 1.0);
                self.smp.start(d, s, (2.0 * s.sample_mix).min(1.0) * amp, ratio, decay, tone, sr);
            }
            _ => self.smp.active = false,
        }
    }

    /// Returns the synthesized model (mono) and the sample layer (stereo).
    #[inline]
    pub fn process(&mut self, rng: &mut Rng, smp: Option<&SampleData>) -> (f32, [f32; 2]) {
        let y = self.process_model(rng);
        let s = if self.smp.active || self.smp.xfade[0] != 0.0 || self.smp.xfade[1] != 0.0 {
            self.smp.process(smp)
        } else {
            [0.0; 2]
        };
        (y, s)
    }

    #[inline]
    fn process_model(&mut self, rng: &mut Rng) -> f32 {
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
        self.active || self.smp.active
    }

    /// Playback position of the sample layer as a fraction of `len`, if playing.
    pub fn sample_pos(&self, len: usize) -> Option<f32> {
        (self.smp.active && len > 0).then(|| (self.smp.pos / len as f64) as f32)
    }
}

impl SampleVoice {
    #[allow(clippy::too_many_arguments)]
    fn start(&mut self, d: &SampleData, s: &LaneSnap, gain: f32, ratio: f32, decay: f32, tone: f32, sr: f32) {
        self.xfade = self.last;
        let len = d.len();
        let rate = d.sr as f64 / sr as f64 * ratio as f64;
        let start = (s.sample_start.clamp(0.0, 0.99) as f64 * len as f64).floor();
        if s.sample_reverse {
            self.pos = len as f64 - 1.0 - start;
            self.inc = -rate;
        } else {
            self.pos = start;
            self.inc = rate;
        }
        self.gain = gain;
        self.env = 1.0;
        // Decay at 50% or more plays the whole sample; below it fades out sooner and sooner.
        self.coef = if decay >= 0.5 {
            1.0
        } else {
            let natural = ((len as f64 - start) / rate / sr as f64).max(0.001) as f32;
            let t = 0.015 * ((natural * 2.0) / 0.015).max(1.0).powf(decay / 0.5);
            dec(t * 1000.0, sr)
        };
        // Tone: 45-55% is flat, lower closes a low-pass, higher opens a high-pass.
        let (filt, hz) = if tone < 0.45 {
            (1, 250.0 * 80f32.powf(tone / 0.45))
        } else if tone > 0.55 {
            (2, 20.0 * 150f32.powf((tone - 0.55) / 0.45))
        } else {
            (0, 1000.0)
        };
        if filt != self.filt {
            self.f = [Svf::default(); 2];
        }
        self.filt = filt;
        self.g = (std::f32::consts::PI * hz.min(sr * 0.45) / sr).tan();
        self.active = true;
    }

    #[inline]
    fn process(&mut self, smp: Option<&SampleData>) -> [f32; 2] {
        let mut out = self.xfade;
        self.xfade[0] *= 0.85;
        self.xfade[1] *= 0.85;
        if self.xfade[0].abs() < 1e-6 && self.xfade[1].abs() < 1e-6 {
            self.xfade = [0.0; 2];
        }
        if self.active {
            match smp {
                Some(d) if self.pos >= 0.0 && self.pos < d.len() as f64 => {
                    let mut v = [d.read(false, self.pos), d.read(true, self.pos)];
                    self.pos += self.inc;
                    let g = self.gain * self.env;
                    self.env *= self.coef;
                    for (c, x) in v.iter_mut().enumerate() {
                        *x *= g;
                        if self.filt != 0 {
                            let o = self.f[c].process(*x, self.g, 1.4);
                            *x = if self.filt == 1 { o.lp } else { o.hp };
                        }
                        out[c] += *x;
                    }
                    if self.env < 1e-4 {
                        self.active = false;
                    }
                }
                _ => self.active = false,
            }
        }
        self.last = out;
        out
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
            v.trigger(&s, None, 1.0, 1.0, 0.0, 0.0, 0.0, sr);
            let out: Vec<f32> = (0..(sr as usize * 3)).map(|_| v.process(&mut rng, None).0).collect();
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(out.iter().all(|x| x.is_finite()));
            assert!(peak > 0.05 && peak < 3.0, "instrument {i} peak {peak}");
            assert!(!v.active(), "instrument {i} never ends");
        }
    }

    fn ramp_sample() -> SampleData {
        // A 1 kHz burst, 2400 samples at 48 kHz, stereo with the right channel inverted.
        let l: Vec<f32> = (0..2400).map(|i| (i as f32 * TAU * 1000.0 / 48_000.0).sin() * 0.8).collect();
        let r: Vec<f32> = l.iter().map(|v| -v).collect();
        SampleData::from_channels("burst.wav", 48_000.0, l, r)
    }

    fn render(v: &mut PercVoice, d: &SampleData, n: usize) -> Vec<(f32, [f32; 2])> {
        let mut rng = Rng::new(3);
        (0..n).map(|_| v.process(&mut rng, Some(d))).collect()
    }

    #[test]
    fn sample_replaces_the_model_at_full_mix() {
        let p: PercLaneParams = crate::xparams::XParams::default().perc_lanes.into_iter().next().unwrap();
        let s = LaneSnap::read(&p);
        assert_eq!(s.sample_mix, 1.0);
        let d = ramp_sample();
        let mut v = PercVoice::default();
        v.trigger(&s, Some(&d), 1.0, 0.0, 0.0, 0.0, 0.0, 48_000.0);
        let out = render(&mut v, &d, 4000);
        assert!(out.iter().all(|o| o.0 == 0.0), "model is silent at 100% sample mix");
        let len = out.iter().rposition(|o| o.1[0].abs() > 1e-3).unwrap();
        assert!((2300..2420).contains(&len), "plays the whole sample once, ended at {len}");
        assert!((out[100].1[0] + out[100].1[1]).abs() < 1e-5, "stereo kept");
        assert!(!v.active());
    }

    #[test]
    fn sample_tune_reverse_start_and_decay() {
        let p: PercLaneParams = crate::xparams::XParams::default().perc_lanes.into_iter().next().unwrap();
        let d = ramp_sample();
        let ends = |s: LaneSnap, tune: f32| {
            let mut v = PercVoice::default();
            v.trigger(&s, Some(&d), 1.0, 0.0, tune, 0.0, 0.0, 48_000.0);
            render(&mut v, &d, 6000).iter().rposition(|o| o.1[0].abs() > 1e-3).unwrap()
        };
        let base = LaneSnap::read(&p);
        let up = ends(base, 12.0);
        assert!((1150..1220).contains(&up), "an octave up is half as long: {up}");
        let late = ends(LaneSnap { sample_start: 0.5, ..base }, 0.0);
        assert!((1150..1220).contains(&late), "starting halfway: {late}");
        let rev = ends(LaneSnap { sample_reverse: true, ..base }, 0.0);
        assert!((2300..2420).contains(&rev), "reverse plays the whole sample: {rev}");
        let short = ends(LaneSnap { decay: 0.0, ..base }, 0.0);
        assert!(short < 1500, "decay 0 cuts it short: {short}");
        // Half mix: both layers at full level.
        let mut v = PercVoice::default();
        v.trigger(&LaneSnap { sample_mix: 0.5, ..base }, Some(&d), 1.0, 0.0, 0.0, 0.0, 0.0, 48_000.0);
        let out = render(&mut v, &d, 2000);
        assert!(out.iter().any(|o| o.0.abs() > 0.1) && out.iter().any(|o| o.1[0].abs() > 0.5));
        // No sample loaded: the model plays as before.
        let mut v = PercVoice::default();
        v.trigger(&base, None, 1.0, 0.0, 0.0, 0.0, 0.0, 48_000.0);
        let mut rng = Rng::new(3);
        assert!((0..2000).map(|_| v.process(&mut rng, None)).any(|o| o.0.abs() > 0.1));
    }
}
