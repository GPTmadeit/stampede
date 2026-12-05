//! Kick Designer: four layers (sub, body, transient, noise/click) that share one pitch envelope and
//! start phase, so they sum into a single coherent kick. "Character" is a model that bends the
//! internal behaviour (envelope shapes, resonances, partials, distortion), scaled by an amount.

use crate::dsp::*;
use crate::xparams::{KickCharacter, KickParams, KickWave, ShapeType};
use std::f32::consts::TAU;

/// -60 dB decay coefficient for `ms`.
#[inline]
fn dec(ms: f32, sr: f32) -> f32 {
    (-6.9 / (ms.max(0.1) * 0.001 * sr)).exp()
}

#[derive(Clone, Copy)]
pub struct KickSnap {
    pub on: bool,
    pub level: f32,
    pub vel_sens: f32,
    pub fund: f32,
    pub key_track: bool,
    pamt: f32,
    pdec1: f32,
    pdec2: f32,
    pcurve: f32,
    wave: KickWave,
    phase0: f32,
    att_inc: f32,
    hold: u32,
    dec_fast: f32,
    dec_slow: f32,
    tail: f32,
    sub_lvl: f32,
    sub_ratio: f32,
    sub_dec: f32,
    sub_drv: f32,
    body_lvl: f32,
    body_ratio: f32,
    body_res: f32,
    body_dec: f32,
    body_drv: f32,
    tr_lvl: f32,
    tr_freq: f32,
    tr_dec: f32,
    tr_drv: f32,
    click: f32,
    click_dec: f32,
    noise_lvl: f32,
    noise_g: f32,
    noise_dec: f32,
    dist: f32,
    dist_type: ShapeType,
    sat: f32,
    ring: f32,
    organic: f32,
    hollow: f32,
    industrial: f32,
    pub decay_ms: f32,
}

impl KickSnap {
    pub fn read(p: &KickParams, sr: f32) -> Self {
        Self::read_as(p, sr, p.character.value())
    }

    pub fn read_as(p: &KickParams, sr: f32, ch: KickCharacter) -> Self {
        let a = p.character_amount.value();
        let k = |c: KickCharacter| if ch == c { a } else { 0.0 };
        let (deep, punchy, hard, ind, hollow, metal, organic) = (
            k(KickCharacter::Deep),
            k(KickCharacter::Punchy),
            k(KickCharacter::Hard),
            k(KickCharacter::Industrial),
            k(KickCharacter::Hollow),
            k(KickCharacter::Metallic),
            k(KickCharacter::Organic),
        );
        let decay_ms = p.decay.value() * (1.0 + deep * 0.8) * (1.0 - punchy * 0.45);
        let pdec = p.pitch_decay.value() * (1.0 - punchy * 0.4) * (1.0 + deep * 0.3);
        let tr_freq = p.tr_freq.value() * (1.0 + metal * 0.6);
        Self {
            on: p.on.value(),
            level: p.level.value(),
            vel_sens: p.vel_sens.value(),
            fund: p.fundamental.value() * (1.0 - deep * 0.12),
            key_track: p.key_track.value(),
            pamt: p.pitch_amount.value() + hard * 12.0 - deep * 6.0,
            // The pitch decay is a time constant (1/e), the way kick designers usually quote it.
            pdec1: (-1.0 / (pdec.max(0.5) * 0.001 * sr)).exp(),
            pdec2: (-1.0 / (pdec.max(0.5) * 0.00025 * sr)).exp(),
            pcurve: p.pitch_curve.value(),
            wave: p.wave.value(),
            phase0: p.phase.value() / 360.0,
            att_inc: {
                let ms = p.attack.value();
                if ms <= 0.05 {
                    1.0
                } else {
                    1.0 / (ms * 0.001 * sr)
                }
            },
            hold: (p.hold.value() * (1.0 - punchy * 0.5) * 0.001 * sr) as u32,
            dec_fast: dec(decay_ms * 0.55, sr),
            dec_slow: dec(decay_ms * 1.6, sr),
            tail: p.tail.value(),
            sub_lvl: p.sub_level.value() * (1.0 + deep * 0.4) * (1.0 - hollow * 0.4),
            sub_ratio: semis_to_ratio(p.sub_tune.value()),
            sub_dec: dec(p.sub_decay.value() * (1.0 + deep * 0.8), sr),
            sub_drv: p.sub_drive.value(),
            body_lvl: p.body_level.value() * (1.0 - deep * 0.4),
            body_ratio: semis_to_ratio(p.body_tune.value()),
            body_res: (p.body_res.value() + hollow * 0.6).min(1.0),
            body_dec: dec(p.body_decay.value() * (1.0 + hollow * 0.5), sr),
            body_drv: (p.body_drive.value() + ind * 0.3).min(1.0),
            tr_lvl: p.tr_level.value() * (1.0 + punchy * 0.7 + metal * 0.3) * (1.0 - deep * 0.5),
            tr_freq,
            tr_dec: dec(p.tr_decay.value() * (1.0 + organic * 0.6), sr),
            tr_drv: (p.tr_drive.value() + hard * 0.3).min(1.0),
            click: p.click.value() * (1.0 - organic * 0.5) * (1.0 + punchy * 0.5),
            click_dec: dec(0.8, sr),
            noise_lvl: p.noise_level.value() + ind * 0.25 + organic * 0.12,
            noise_g: (std::f32::consts::PI * (p.noise_tone.value() * (1.0 - organic * 0.6)).min(sr * 0.45) / sr).tan(),
            noise_dec: dec(p.noise_decay.value(), sr),
            dist: (p.distortion.value() + hard * 0.35 + ind * 0.25).min(1.0),
            dist_type: if ind > 0.5 && p.distortion.value() < 0.05 { ShapeType::Fold } else { p.dist_type.value() },
            sat: (p.saturation.value() + punchy * 0.25 + deep * 0.1).min(1.0),
            ring: metal * 0.7,
            organic,
            hollow,
            industrial: ind,
            decay_ms,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Attack,
    Hold,
    Decay,
}

pub struct Kick {
    sr: f32,
    stage: Stage,
    t: u32,
    vel: f32,
    key_ratio: f32,
    penv1: f32,
    penv2: f32,
    amp: f32,
    dfast: f32,
    dslow: f32,
    sub_env: f32,
    body_env: f32,
    tr_env: f32,
    noise_env: f32,
    click_env: f32,
    ph_sub: f32,
    ph_body: f32,
    ph_tr: f32,
    ph_ring: f32,
    ph_p1: f32,
    ph_p2: f32,
    body_svf: Svf,
    noise_svf: Svf,
    notch: Biquad,
    notch_f: f32,
    rng: Rng,
    os: Oversampler2x,
    dc: DcBlock,
    xfade: f32,
    last_out: f32,
    /// Master envelope (for the rumble, sidechain and the mod matrix).
    pub env_out: f32,
    /// Current fundamental in Hz, including the pitch envelope (for the sub harmonic generator).
    pub freq_now: f32,
    pub hits: u32,
}

impl Kick {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            stage: Stage::Idle,
            t: 0,
            vel: 1.0,
            key_ratio: 1.0,
            penv1: 0.0,
            penv2: 0.0,
            amp: 0.0,
            dfast: 0.0,
            dslow: 0.0,
            sub_env: 0.0,
            body_env: 0.0,
            tr_env: 0.0,
            noise_env: 0.0,
            click_env: 0.0,
            ph_sub: 0.0,
            ph_body: 0.0,
            ph_tr: 0.0,
            ph_ring: 0.0,
            ph_p1: 0.0,
            ph_p2: 0.0,
            body_svf: Svf::default(),
            noise_svf: Svf::default(),
            notch: Biquad::default(),
            notch_f: 0.0,
            rng: Rng::new(0xC1C4),
            os: Oversampler2x::default(),
            dc: DcBlock::default(),
            xfade: 0.0,
            last_out: 0.0,
            env_out: 0.0,
            freq_now: 50.0,
            hits: 0,
        }
    }

    pub fn reset(&mut self) {
        let sr = self.sr;
        *self = Self::new(sr);
    }

    pub fn active(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Starts a hit. `note` sets the pitch when key tracking is on (C1 = the fundamental).
    pub fn trigger(&mut self, s: &KickSnap, vel: f32, note: Option<u8>) {
        // Short crossfade from whatever was still sounding, so retriggers don't click.
        self.xfade = self.last_out;
        self.stage = Stage::Attack;
        self.t = 0;
        self.vel = 1.0 - s.vel_sens + s.vel_sens * vel;
        self.key_ratio = match (s.key_track, note) {
            (true, Some(n)) => semis_to_ratio(n as f32 - 36.0),
            _ => 1.0,
        };
        self.penv1 = 1.0;
        self.penv2 = 1.0;
        self.amp = if s.att_inc >= 1.0 { 1.0 } else { 0.0 };
        self.dfast = 1.0;
        self.dslow = 1.0;
        self.sub_env = 1.0;
        self.body_env = 1.0;
        self.tr_env = 1.0;
        self.noise_env = 1.0;
        self.click_env = 1.0;
        self.ph_sub = s.phase0;
        self.ph_body = s.phase0;
        self.ph_tr = 0.0;
        self.ph_ring = 0.0;
        self.ph_p1 = s.phase0;
        self.ph_p2 = s.phase0;
        self.hits = self.hits.wrapping_add(1);
    }

    #[inline]
    fn body_wave(w: KickWave, ph: f32) -> f32 {
        let s = (ph * TAU).sin();
        match w {
            KickWave::Sine => s,
            KickWave::Triangle => {
                if ph < 0.25 {
                    ph * 4.0
                } else if ph < 0.75 {
                    2.0 - ph * 4.0
                } else {
                    ph * 4.0 - 4.0
                }
            }
            // Low-order additive versions: no aliasing even with a fast pitch sweep.
            KickWave::SoftSquare => s + (ph * TAU * 3.0).sin() / 3.0 + (ph * TAU * 5.0).sin() / 5.0,
            KickWave::SoftSaw => s - (ph * TAU * 2.0).sin() / 2.0 + (ph * TAU * 3.0).sin() / 3.0,
            KickWave::Fold => (s * 2.2 * std::f32::consts::FRAC_PI_2).sin(),
        }
    }

    /// One sample. `pitch_mod` in semitones, `drive_mod` adds to the distortion, `level_mul` scales.
    #[inline]
    pub fn process(&mut self, s: &KickSnap, pitch_mod: f32, drive_mod: f32, decay_mul: f32) -> f32 {
        if self.stage == Stage::Idle {
            self.env_out = 0.0;
            self.xfade *= 0.9;
            self.last_out = self.xfade;
            return self.xfade;
        }
        let sr = self.sr;
        let f0 = s.fund * self.key_ratio * semis_to_ratio(pitch_mod);
        let pe = self.penv1 * (1.0 - s.pcurve) + self.penv2 * s.pcurve;
        // Curve: 0 = slow exponential sweep, 1 = fast snap down.
        self.penv1 *= s.pdec1;
        self.penv2 *= s.pdec2;
        let f = (f0 * semis_to_ratio(s.pamt * pe)).min(sr * 0.45);
        self.freq_now = f;

        // Master envelope.
        let dm = if decay_mul != 1.0 { decay_mul.clamp(0.25, 4.0) } else { 1.0 };
        match self.stage {
            Stage::Attack => {
                self.amp += s.att_inc;
                if self.amp >= 1.0 {
                    self.amp = 1.0;
                    self.stage = Stage::Hold;
                }
            }
            Stage::Hold => {
                if self.t >= s.hold {
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                let (df, ds) = if dm == 1.0 { (s.dec_fast, s.dec_slow) } else { (s.dec_fast.powf(1.0 / dm), s.dec_slow.powf(1.0 / dm)) };
                self.dfast *= df;
                self.dslow *= ds;
                self.amp = self.dfast * (1.0 - s.tail) + self.dslow * s.tail;
                if self.amp < 1e-4 {
                    self.stage = Stage::Idle;
                }
            }
            Stage::Idle => {}
        }
        self.t += 1;
        let amp = self.amp;

        // Sub
        self.ph_sub = (self.ph_sub + f * s.sub_ratio / sr).fract();
        let mut sub = (self.ph_sub * TAU).sin();
        if s.sub_drv > 0.0 {
            let g = 1.0 + s.sub_drv * 5.0;
            sub = fast_tanh(sub * g) / fast_tanh(g);
        }
        self.sub_env *= s.sub_dec;
        let sub = sub * self.sub_env * s.sub_lvl;

        // Body
        let fb = (f * s.body_ratio).min(sr * 0.45);
        self.ph_body = (self.ph_body + fb / sr).fract();
        let mut raw = Self::body_wave(s.wave, self.ph_body);
        if s.ring > 0.0 {
            self.ph_ring = (self.ph_ring + fb * 2.76 / sr).fract();
            raw *= 1.0 - s.ring + s.ring * (self.ph_ring * TAU).sin() * 1.3;
        }
        if s.organic > 0.0 {
            // Membrane partials that die quickly: the skin of a hand drum.
            self.ph_p1 = (self.ph_p1 + fb * 1.594 / sr).fract();
            self.ph_p2 = (self.ph_p2 + fb * 2.136 / sr).fract();
            let e = self.body_env * self.body_env;
            raw += s.organic * 0.5 * e * ((self.ph_p1 * TAU).sin() * 0.6 + (self.ph_p2 * TAU).sin() * 0.4);
        }
        let mut body = raw;
        if s.body_res > 0.0 {
            let g = (std::f32::consts::PI * fb / sr).tan();
            let k = 2.0 - 1.9 * s.body_res;
            let bp = self.body_svf.process(raw, g, k).bp;
            body = raw * (1.0 - s.body_res) + bp * s.body_res * (1.5 + s.body_res * 3.0);
        }
        if s.body_drv > 0.0 {
            let g = 1.0 + s.body_drv * 8.0;
            body = fast_tanh(body * g) / fast_tanh(g).max(0.5);
        }
        self.body_env *= s.body_dec;
        let body = body * self.body_env * s.body_lvl;

        // Transient: a short pitched blip that sweeps down.
        self.ph_tr = (self.ph_tr + (s.tr_freq * (1.0 + 2.0 * self.tr_env)).min(sr * 0.45) / sr).fract();
        let mut tr = (self.ph_tr * TAU).sin();
        if s.tr_drv > 0.0 {
            tr = fast_tanh(tr * (1.0 + s.tr_drv * 6.0));
        }
        let tr = tr * self.tr_env * s.tr_lvl;
        self.tr_env *= s.tr_dec;

        // Click + noise layer
        let n = self.rng.bipolar();
        let click = self.click_env * s.click * (0.6 * n + if self.t < 3 { 0.9 } else { 0.0 });
        self.click_env *= s.click_dec;
        let mut noise = 0.0;
        if s.noise_lvl > 0.0 {
            let o = self.noise_svf.process(n, s.noise_g, 1.2);
            noise = (o.lp * 0.6 + o.bp * 0.8) * self.noise_env * s.noise_lvl;
            self.noise_env *= s.noise_dec;
        }

        let mut x = (sub + body + tr + click + noise) * amp;

        if s.hollow > 0.0 {
            let nf = f0 * 1.5;
            if (nf - self.notch_f).abs() > 0.5 {
                self.notch.set_notch(nf, 1.2, sr);
                self.notch_f = nf;
            }
            let y = self.notch.process(x);
            x += (y - x) * s.hollow * 0.7;
        }
        if s.sat > 0.0 {
            let g = 1.0 + s.sat * 4.0;
            x = fast_tanh(x * g) / fast_tanh(g).max(0.6);
        }
        let dist = (s.dist + drive_mod).clamp(0.0, 1.0);
        if dist > 0.001 {
            let t = s.dist_type;
            let wet = self.os.process(x, |v| shape_sample(t, v, dist));
            x = wet;
        }
        if s.industrial > 0.0 {
            let y = shape_sample(ShapeType::Crush, x, 0.4 + s.industrial * 0.4);
            x += (y - x) * s.industrial * 0.5;
        }
        let x = self.dc.process(x) * 0.75 * self.vel + self.xfade;
        self.xfade *= 0.9;
        self.env_out = amp;
        self.last_out = x;
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xparams::KickParams;

    fn render(p: &KickParams, n: usize) -> Vec<f32> {
        let sr = 48_000.0;
        let s = KickSnap::read(p, sr);
        let mut k = Kick::new(sr);
        k.trigger(&s, 1.0, None);
        (0..n).map(|_| k.process(&s, 0.0, 0.0, 1.0)).collect()
    }

    fn zero_cross_hz(x: &[f32], sr: f32) -> f32 {
        let c = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        c as f32 / (x.len() as f32 / sr)
    }

    #[test]
    fn kick_sweeps_down_to_fundamental() {
        let p = KickParams::default();
        let out = render(&p, 24_000);
        assert!(out.iter().all(|v| v.is_finite()));
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.3 && peak < 2.0, "peak {peak}");
        // Early part is much higher in pitch than the tail.
        let early = zero_cross_hz(&out[200..1400], 48_000.0);
        let late = zero_cross_hz(&out[9600..19200], 48_000.0);
        assert!(early > late * 1.8, "early {early} late {late}");
        assert!((late - 48.0).abs() < 12.0, "tail pitch {late}");
    }

    #[test]
    fn every_character_is_stable() {
        use nih_plug::prelude::Enum;
        let sr = 48_000.0;
        for i in 0..KickCharacter::variants().len() {
            let p = KickParams::default();
            let s = KickSnap::read_as(&p, sr, KickCharacter::from_index(i));
            let mut k = Kick::new(sr);
            k.trigger(&s, 1.0, None);
            for _ in 0..24_000 {
                let v = k.process(&s, 0.0, 0.0, 1.0);
                assert!(v.is_finite() && v.abs() < 3.0, "character {i}: {v}");
            }
        }
    }

    #[test]
    fn kick_ends() {
        let p = KickParams::default();
        let sr = 48_000.0;
        let s = KickSnap::read(&p, sr);
        let mut k = Kick::new(sr);
        k.trigger(&s, 1.0, None);
        for _ in 0..(sr as usize * 4) {
            k.process(&s, 0.0, 0.0, 1.0);
        }
        assert!(!k.active());
    }
}
