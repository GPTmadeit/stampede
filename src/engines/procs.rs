//! Insert processors: transient designer, industrial wavefolder, metallic frequency shifter,
//! multiband drive, stereo motion and the sub harmonic generator.

use crate::dsp::*;
use crate::xparams::*;
use std::f32::consts::{PI, TAU};

// ================================================================ transient designer

/// Signal-reactive transient shaper. Two envelope followers (fast and slow) separate the attack
/// from the body: where the fast one leads, the signal is a transient; where the slow one holds
/// on after the fast one has dropped, it is sustain. Gains are derived from that, smoothed by
/// Softness, and can be weighted toward the lows or the highs (Freq Focus).
pub struct Transient {
    sr: f32,
    fast: [Follower; 2],
    slow: [Follower; 2],
    hold: [Follower; 2],
    xover: [Crossover; 2],
    body_lp: [OnePole; 2],
    gain_s: [f32; 2],
    pub meter: f32,
}

#[derive(Clone, Copy)]
pub struct TransientSnap {
    pub on: bool,
    pub target: InsertTarget,
    attack: f32,
    sustain: f32,
    amount: f32,
    body: f32,
    punch: f32,
    soft_coef: f32,
    sat: f32,
    focus: f32,
    out: f32,
    decay: f32,
    xover: f32,
}

impl TransientSnap {
    pub fn read(p: &TransientParams, sr: f32) -> Self {
        Self {
            on: p.on.value(),
            target: p.target.value(),
            attack: p.attack.value(),
            sustain: p.sustain.value(),
            amount: p.amount.value(),
            body: p.body.value(),
            punch: p.punch.value(),
            soft_coef: smooth_coef(0.2 + p.softness.value() * 12.0, sr),
            sat: p.saturation.value(),
            focus: p.focus.value(),
            out: util_db(p.output.value()),
            decay: p.decay.value(),
            xover: p.crossover.value(),
        }
    }
}

#[inline]
fn util_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

impl Transient {
    pub fn new(sr: f32) -> Self {
        let mut t = Self {
            sr,
            fast: Default::default(),
            slow: Default::default(),
            hold: Default::default(),
            xover: Default::default(),
            body_lp: Default::default(),
            gain_s: [1.0; 2],
            meter: 0.0,
        };
        for f in t.fast.iter_mut() {
            f.set(0.3, 25.0, sr);
        }
        t
    }

    pub fn process(&mut self, s: &TransientSnap, x: [f32; 2], amount_mod: f32) -> [f32; 2] {
        let sr = self.sr;
        let amt = (s.amount + amount_mod).clamp(0.0, 2.0);
        let mut out = [0.0; 2];
        for ch in 0..2 {
            self.slow[ch].set(12.0, s.decay, sr);
            self.hold[ch].set(2.0, s.decay * 2.0, sr);
            self.xover[ch].set(s.xover, sr);
            let v = x[ch];
            let f = self.fast[ch].process(v);
            let sl = self.slow[ch].process(v);
            let h = self.hold[ch].process(v);
            let lvl = f.max(1e-5);
            // Attack: how far the fast follower leads the slow one.
            let trans = ((f - sl) / lvl).clamp(0.0, 1.0);
            // Sustain: the long hold follower after the fast one has fallen.
            let sus = ((h - f) / h.max(1e-5)).clamp(0.0, 1.0);
            let g_db = amt * (s.attack * 18.0 * trans + s.punch * 10.0 * trans * trans + s.sustain * 15.0 * sus);
            let target = util_db(g_db.clamp(-36.0, 24.0));
            self.gain_s[ch] += (target - self.gain_s[ch]) * s.soft_coef;
            let g = self.gain_s[ch];
            // Frequency focus: -1 shapes only the lows, +1 only the highs.
            let (lo, hi) = self.xover[ch].split(v);
            let wl = (1.0 - s.focus).clamp(0.0, 1.0);
            let wh = (1.0 + s.focus).clamp(0.0, 1.0);
            let mut y = lo * (1.0 + (g - 1.0) * wl) + hi * (1.0 + (g - 1.0) * wh);
            if s.body != 0.0 {
                // Body: low-mid weight after the hit.
                let b = self.body_lp[ch].lp(y, 0.03);
                y += b * s.body * (0.3 + sus) * 1.5;
            }
            if s.sat > 0.0 {
                let d = 1.0 + s.sat * 6.0 * (0.3 + trans);
                y = y + (fast_tanh(y * d) / d.min(2.0) - y) * s.sat;
            }
            out[ch] = y * s.out;
        }
        self.meter = self.meter * 0.99 + (self.gain_s[0] - 1.0).abs() * 0.01;
        out
    }
}

// ================================================================ wavefolder

#[derive(Clone, Copy)]
pub struct FoldSnap {
    pub on: bool,
    pub target: InsertTarget,
    fold: f32,
    sym: f32,
    drive: f32,
    bias: f32,
    fb: f32,
    pre: f32,
    post_g: f32,
    stages: f32,
    mix: f32,
    out: f32,
    pre_coef: f32,
}

impl FoldSnap {
    pub fn read(p: &FoldParams, sr: f32) -> Self {
        let pre = p.pre_filter.value();
        Self {
            on: p.on.value(),
            target: p.target.value(),
            fold: p.fold.value(),
            sym: p.symmetry.value(),
            drive: p.drive.value(),
            bias: p.bias.value(),
            fb: p.feedback.value(),
            pre,
            pre_coef: onepole_coef(if pre < 0.0 { 200.0 * 50f32.powf(1.0 + pre) } else { 30.0 * 60f32.powf(pre) }, sr).min(1.0),
            post_g: (PI * p.post_filter.value().min(sr * 0.45) / sr).tan(),
            stages: p.intensity.value(),
            mix: p.mix.value(),
            out: util_db(p.output.value()),
        }
    }
}

/// Triangle-ish folder: smooth sine folding at low settings, cascaded for "harmonic intensity".
#[inline]
fn fold1(x: f32) -> f32 {
    (x * PI * 0.5).sin()
}

pub struct Fold {
    os: [Oversampler2x; 2],
    pre: [OnePole; 2],
    post: [Svf; 2],
    fb: [f32; 2],
    dc: [DcBlock; 2],
    pub meter: f32,
}

impl Default for Fold {
    fn default() -> Self {
        Self::new()
    }
}

impl Fold {
    pub fn new() -> Self {
        Self { os: Default::default(), pre: Default::default(), post: Default::default(), fb: [0.0; 2], dc: Default::default(), meter: 0.0 }
    }

    pub fn process(&mut self, s: &FoldSnap, x: [f32; 2], fold_mod: f32, bias_mod: f32) -> [f32; 2] {
        let fold = (s.fold + fold_mod).clamp(0.0, 1.0);
        let bias = (s.bias + bias_mod).clamp(-1.0, 1.0);
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let v = x[ch];
            // Pre-filter: negative = low-pass (darker folds), positive = high-pass (thinner).
            let lp = self.pre[ch].lp(v, s.pre_coef);
            let pre = if s.pre < -0.01 { lp } else if s.pre > 0.01 { v - lp } else { v };
            let gain = (1.0 + s.drive * 6.0) * (1.0 + fold * 5.0);
            let input = pre * gain + bias * 0.8 + self.fb[ch] * s.fb;
            let sym = s.sym;
            let stages = s.stages;
            let y = self.os[ch].process(input, |u| {
                // Asymmetric gain sets the symmetry.
                let u = if u > 0.0 { u * (1.0 + sym * 0.8) } else { u * (1.0 - sym * 0.8) };
                let mut z = fold1(u);
                if stages > 0.0 {
                    z += (fold1(z * (1.0 + stages * 3.0)) - z) * stages;
                }
                if stages > 0.5 {
                    z += (fold1(z * 2.5 + 0.3) - z) * (stages - 0.5);
                }
                z
            });
            self.fb[ch] = y;
            let y = self.dc[ch].process(y);
            let y = self.post[ch].process(y, s.post_g, 1.2).lp;
            out[ch] = (v + (y * 0.8 - v) * s.mix) * s.out;
        }
        self.meter = self.meter * 0.99 + fold * (out[0].abs()).min(1.0) * 0.01;
        out
    }
}

// ================================================================ metallic

#[derive(Clone, Copy)]
pub struct MetalSnap {
    pub on: bool,
    pub target: InsertTarget,
    shift: f32,
    offset: f32,
    ring: f32,
    ring_freq: f32,
    fm: f32,
    rate: f32,
    res: f32,
    tune: f32,
    inharm: f32,
    fb: f32,
    stereo: f32,
    mix: f32,
}

impl MetalSnap {
    pub fn read(p: &MetalParams) -> Self {
        Self {
            on: p.on.value(),
            target: p.target.value(),
            shift: p.shift.value(),
            offset: p.offset.value(),
            ring: p.ring.value(),
            ring_freq: p.ring_freq.value(),
            fm: p.fm.value(),
            rate: p.rate.value(),
            res: p.resonance.value(),
            tune: p.tune.value(),
            inharm: p.inharmonic.value(),
            fb: p.feedback.value(),
            stereo: p.stereo.value(),
            mix: p.mix.value(),
        }
    }
}

/// Inharmonic comb ratios (free bar / plate modes): no shared harmonic series, so the combs ring
/// metallic rather than pitched.
const COMB_RATIOS: [f32; 4] = [1.0, 1.593, 2.756, 3.83];

pub struct Metal {
    sr: f32,
    hilbert: [Hilbert; 2],
    ph: [f32; 2],
    ring_ph: f32,
    mod_ph: f32,
    fm_delay: [DelayLine; 2],
    combs: [[DelayLine; 4]; 2],
    comb_lp: [[OnePole; 4]; 2],
    fb: [f32; 2],
    dc: [DcBlock; 2],
    pub meter: f32,
}

impl Metal {
    pub fn new(sr: f32) -> Self {
        let comb = || std::array::from_fn(|_| DelayLine::new((sr / 50.0) as usize + 4));
        Self {
            sr,
            hilbert: Default::default(),
            ph: [0.0; 2],
            ring_ph: 0.0,
            mod_ph: 0.0,
            fm_delay: [DelayLine::new((0.02 * sr) as usize), DelayLine::new((0.02 * sr) as usize)],
            combs: [comb(), comb()],
            comb_lp: Default::default(),
            fb: [0.0; 2],
            dc: Default::default(),
            meter: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for side in self.combs.iter_mut() {
            for c in side.iter_mut() {
                c.clear();
            }
        }
        self.fb = [0.0; 2];
    }

    pub fn process(&mut self, s: &MetalSnap, x: [f32; 2], shift_mod: f32, mix_mod: f32) -> [f32; 2] {
        let sr = self.sr;
        self.mod_ph = (self.mod_ph + s.rate / sr).fract();
        let m = (self.mod_ph * TAU).sin();
        self.ring_ph = (self.ring_ph + s.ring_freq / sr).fract();
        let ring = (self.ring_ph * TAU).sin();
        let mix = (s.mix + mix_mod).clamp(0.0, 1.0);
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let dry = x[ch];
            // FM: phase-modulate the input with a short swept delay.
            self.fm_delay[ch].write(dry + self.fb[ch] * s.fb);
            let mut v = if s.fm > 0.0 {
                let side = if ch == 0 { m } else { (self.mod_ph * TAU + PI * 0.5 * s.stereo).sin() };
                self.fm_delay[ch].read(2.0 + (1.0 + side) * s.fm * 0.004 * sr)
            } else {
                dry + self.fb[ch] * s.fb
            };
            // Frequency shift: every partial moves by the same Hz, destroying harmonic ratios.
            let hz = s.shift + shift_mod * 1000.0 + if ch == 1 { s.offset + s.stereo * m * 15.0 } else { -s.stereo * m * 15.0 };
            self.ph[ch] = (self.ph[ch] + hz / sr).rem_euclid(1.0);
            let (i, q) = self.hilbert[ch].process(v);
            let a = self.ph[ch] * TAU;
            v = i * a.cos() + q * a.sin();
            // Ring modulation.
            if s.ring > 0.0 {
                v *= 1.0 - s.ring + s.ring * ring * 1.4;
            }
            // Inharmonic resonance: four combs tuned to bar-mode ratios.
            if s.res > 0.0 {
                let mut acc = 0.0;
                for k in 0..4 {
                    let r = 1.0 + (COMB_RATIOS[k] - 1.0) * (0.3 + s.inharm * 0.7) + if ch == 1 { 0.013 * s.stereo } else { 0.0 };
                    let d = (sr / (s.tune * r)).clamp(2.0, sr / 50.0);
                    let y = self.combs[ch][k].read(d);
                    let damp = self.comb_lp[ch][k].lp(y, 0.6);
                    self.combs[ch][k].write(v * 0.25 + damp * (0.75 + s.res * 0.23));
                    acc += y;
                }
                v += acc * s.res * 0.5;
            }
            v = fast_tanh(v);
            self.fb[ch] = self.dc[ch].process(v);
            out[ch] = dry + (v - dry) * mix;
        }
        self.meter = self.meter * 0.99 + mix * out[0].abs().min(1.0) * 0.01;
        out
    }
}

// ================================================================ multiband drive

#[derive(Clone, Copy)]
pub struct MbSnap {
    pub on: bool,
    x_low: f32,
    x_high: f32,
    drive: [f32; 3],
    level: [f32; 3],
    character: ShapeType,
    sat: f32,
    mix: f32,
    out: f32,
}

impl MbSnap {
    pub fn read(p: &MbDriveParams) -> Self {
        Self {
            on: p.on.value(),
            x_low: p.x_low.value(),
            x_high: p.x_high.value().max(p.x_low.value() * 1.5),
            drive: [p.drive_low.value(), p.drive_mid.value(), p.drive_high.value()],
            level: [util_db(p.level_low.value()), util_db(p.level_mid.value()), util_db(p.level_high.value())],
            character: p.character.value(),
            sat: p.saturation.value(),
            mix: p.mix.value(),
            out: util_db(p.output.value()),
        }
    }
}

pub struct MbDrive {
    sr: f32,
    x1: [Crossover; 2],
    x2: [Crossover; 2],
    /// Allpass-compensates the low band for the second split so the bands sum flat.
    comp: [Crossover; 2],
    os: [[Oversampler2x; 3]; 2],
    pub meter: [f32; 3],
}

impl MbDrive {
    pub fn new(sr: f32) -> Self {
        Self { sr, x1: Default::default(), x2: Default::default(), comp: Default::default(), os: Default::default(), meter: [0.0; 3] }
    }

    pub fn process(&mut self, s: &MbSnap, x: [f32; 2], drive_mod: f32) -> [f32; 2] {
        let mut out = [0.0; 2];
        for ch in 0..2 {
            self.x1[ch].set(s.x_low, self.sr);
            self.x2[ch].set(s.x_high, self.sr);
            self.comp[ch].set(s.x_high, self.sr);
            let (low, rest) = self.x1[ch].split(x[ch]);
            let (mid, high) = self.x2[ch].split(rest);
            let (cl, ch2) = self.comp[ch].split(low);
            let low = cl + ch2;
            let bands = [low, mid, high];
            let mut sum = 0.0;
            for b in 0..3 {
                let d = (s.drive[b] + drive_mod).clamp(0.0, 1.0);
                let v = bands[b];
                let y = if d > 0.001 {
                    let c = s.character;
                    let sat = s.sat;
                    // The low band is driven more gently so the sub keeps its weight.
                    let d_eff = if b == 0 { d * 0.6 } else { d };
                    self.os[ch][b].process(v, |u| {
                        let y = shape_sample(c, u, d_eff);
                        // Saturation: even-order warmth.
                        y + sat * 0.2 * (y * y - 0.2)
                    })
                } else {
                    v
                };
                self.meter[b] = self.meter[b] * 0.995 + (y - v).abs() * 0.005;
                sum += y * s.level[b];
            }
            out[ch] = (x[ch] + (sum - x[ch]) * s.mix) * s.out;
        }
        out
    }
}

// ================================================================ stereo motion

#[derive(Clone, Copy)]
pub struct MotionSnap {
    pub on: bool,
    autopan: f32,
    rotate: f32,
    width_mod: f32,
    sync: bool,
    beats: f64,
    hz: f32,
    phase: f32,
    random: f32,
    bass_mono: f32,
}

impl MotionSnap {
    pub fn read(p: &StereoMotionParams) -> Self {
        Self {
            on: p.on.value(),
            autopan: p.autopan.value(),
            rotate: p.rotate.value(),
            width_mod: p.width_mod.value(),
            sync: p.sync.value(),
            beats: p.division.value().beats(),
            hz: p.rate.value(),
            phase: p.phase.value() / 360.0,
            random: p.random.value(),
            bass_mono: p.bass_mono.value(),
        }
    }
}

/// Mono-safe stereo movement: equal-power auto-pan, rotation of the stereo field, width wobble,
/// smoothed random drift, and the lows kept mono below a crossover.
pub struct StereoMotion {
    sr: f32,
    free_ph: f32,
    rnd: f32,
    rnd_target: f32,
    rnd_t: f32,
    rng: Rng,
    side_hp: [Biquad; 2],
    hp_f: f32,
    pub pan_now: f32,
}

impl StereoMotion {
    pub fn new(sr: f32) -> Self {
        Self { sr, free_ph: 0.0, rnd: 0.0, rnd_target: 0.0, rnd_t: 0.0, rng: Rng::new(0x57E0), side_hp: Default::default(), hp_f: 0.0, pan_now: 0.0 }
    }

    pub fn process(&mut self, s: &MotionSnap, x: [f32; 2], beat: f64, pan_mod: f32, rot_mod: f32) -> [f32; 2] {
        let sr = self.sr;
        let ph = if s.sync {
            (beat / s.beats).fract() as f32
        } else {
            self.free_ph = (self.free_ph + s.hz / sr).fract();
            self.free_ph
        };
        self.rnd_t += 1.0 / sr;
        if self.rnd_t > 0.25 {
            self.rnd_t = 0.0;
            self.rnd_target = self.rng.bipolar();
        }
        self.rnd += (self.rnd_target - self.rnd) * 0.0003;
        let lfo = (ph * TAU).sin();
        let lfo2 = ((ph + s.phase) * TAU).sin();
        let pan = (lfo * s.autopan + self.rnd * s.random + pan_mod).clamp(-1.0, 1.0);
        self.pan_now = pan;
        let mid = (x[0] + x[1]) * 0.5;
        let mut side = (x[0] - x[1]) * 0.5;
        if s.bass_mono > 25.0 {
            if (s.bass_mono - self.hp_f).abs() > 0.5 {
                self.side_hp[0].set_hp(s.bass_mono, std::f32::consts::FRAC_1_SQRT_2, sr);
                self.side_hp[1].set_hp(s.bass_mono, std::f32::consts::FRAC_1_SQRT_2, sr);
                self.hp_f = s.bass_mono;
            }
            let s0 = self.side_hp[0].process(side);
            side = self.side_hp[1].process(s0);
        }
        side *= 1.0 + s.width_mod * lfo2;
        // Rotation: turn the M/S pair by a small angle (keeps energy).
        let ang = (lfo2 * s.rotate + rot_mod) * 0.6;
        let (sa, ca) = ang.sin_cos();
        let m2 = mid * ca - side * sa * 0.5;
        let s2 = side * ca + mid * sa * 0.5;
        let l = m2 + s2;
        let r = m2 - s2;
        // Balance-style pan: never phase-flips, so the mono sum only gets quieter on the far side.
        [l * (1.0 - pan).min(1.0), r * (1.0 + pan).min(1.0)]
    }
}

// ================================================================ sub harmonic generator

#[derive(Clone, Copy)]
pub struct SubSnap {
    pub on: bool,
    pub source: SubSource,
    ratio: f32,
    freq: f32,
    wave: crate::params::SubWave,
    level: f32,
    harm: f32,
    sat: f32,
    env: SubEnvMode,
    att: f32,
    dec: f32,
    phase0: f32,
    lock: bool,
    lp_g: f32,
}

impl SubSnap {
    pub fn read(p: &SubHarmParams, sr: f32) -> Self {
        Self {
            on: p.on.value(),
            source: p.source.value(),
            ratio: p.division.value().ratio(),
            freq: p.freq.value(),
            wave: p.wave.value(),
            level: p.level.value(),
            harm: p.harmonic.value(),
            sat: p.saturation.value(),
            env: p.env_mode.value(),
            att: smooth_coef(p.attack.value() / 3.0, sr),
            dec: smooth_coef(p.decay.value() / 3.0, sr),
            phase0: p.phase.value() / 360.0,
            lock: p.phase_lock.value(),
            lp_g: (PI * p.lowpass.value() / sr).tan(),
        }
    }
}

/// Adds controlled low end below a source: an oscillator at a division of the synth's pitch, the
/// kick's (swept) fundamental, a fixed frequency, or a frequency tracked from the input by
/// zero crossings (classic octave-divider). Phase resets on triggers keep it aligned with the
/// kick so it reinforces instead of cancelling.
pub struct SubHarm {
    sr: f32,
    ph: f32,
    ph2: f32,
    env: f32,
    trig_env: f32,
    track_lp: [Svf; 2],
    last_sign: bool,
    since_cross: f32,
    tracked_hz: f32,
    follow: Follower,
    out_lp: Svf,
    pub meter: f32,
}

impl SubHarm {
    pub fn new(sr: f32) -> Self {
        let mut follow = Follower::default();
        follow.set(3.0, 120.0, sr);
        Self {
            sr,
            ph: 0.0,
            ph2: 0.0,
            env: 0.0,
            trig_env: 0.0,
            track_lp: Default::default(),
            last_sign: false,
            since_cross: 0.0,
            tracked_hz: 50.0,
            follow,
            out_lp: Svf::default(),
            meter: 0.0,
        }
    }

    pub fn trigger(&mut self, s: &SubSnap) {
        self.trig_env = 1.0;
        if s.lock {
            self.ph = s.phase0;
            self.ph2 = s.phase0;
        }
    }

    /// `input` is the signal the sub sits under (for tracking / following), `pitch_hz` the
    /// source pitch (synth note or kick), `gate` whether notes are held.
    pub fn process(&mut self, s: &SubSnap, input: f32, pitch_hz: Option<f32>, gate: bool, level_mod: f32) -> f32 {
        let sr = self.sr;
        // Track the input's fundamental from its low-passed zero crossings.
        let g = (PI * 180.0 / sr).tan();
        let t0 = self.track_lp[0].process(input, g, 1.4).lp;
        let lpd = self.track_lp[1].process(t0, g, 1.4).lp;
        self.since_cross += 1.0;
        let sign = lpd > 0.0;
        if sign && !self.last_sign && lpd.abs() < 1.0 {
            if self.since_cross > sr / 400.0 && self.since_cross < sr / 20.0 {
                let hz = sr / self.since_cross;
                self.tracked_hz += (hz - self.tracked_hz) * 0.3;
            }
            self.since_cross = 0.0;
        }
        self.last_sign = sign;
        let base = match s.source {
            SubSource::Fixed => s.freq,
            SubSource::Track => self.tracked_hz,
            _ => pitch_hz.unwrap_or(s.freq),
        };
        let f = (base * s.ratio).clamp(10.0, 300.0);
        self.ph = (self.ph + f / sr).fract();
        self.ph2 = (self.ph2 + f * 0.5 / sr).fract();
        let w = |ph: f32| match s.wave {
            crate::params::SubWave::Sine => (ph * TAU).sin(),
            crate::params::SubWave::Triangle => {
                if ph < 0.5 {
                    4.0 * ph - 1.0
                } else {
                    3.0 - 4.0 * ph
                }
            }
            crate::params::SubWave::Square => fast_tanh((ph * TAU).sin() * 4.0),
        };
        let mut x = w(self.ph) + w(self.ph2) * s.harm * 0.7;
        if s.sat > 0.0 {
            let gg = 1.0 + s.sat * 6.0;
            x = fast_tanh(x * gg) / fast_tanh(gg);
        }
        let target = match s.env {
            SubEnvMode::Follow => (self.follow.process(input) * 3.0).min(1.0),
            SubEnvMode::Trigger => {
                self.trig_env -= self.trig_env * s.dec;
                self.trig_env
            }
            SubEnvMode::Gate => {
                if gate {
                    1.0
                } else {
                    0.0
                }
            }
        };
        let c = if target > self.env { s.att } else { s.dec };
        self.env += (target - self.env) * c;
        let y = self.out_lp.process(x, s.lp_g, 1.3).lp;
        let out = y * self.env * (s.level + level_mod).clamp(0.0, 1.5);
        self.meter = self.meter * 0.999 + out.abs() * 0.001;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_shifter_moves_a_sine() {
        let sr = 48_000.0;
        let p = MetalParams::default();
        let mut s = MetalSnap::read(&p);
        s.shift = 300.0;
        s.offset = 0.0;
        s.res = 0.0;
        s.fb = 0.0;
        s.stereo = 0.0;
        s.mix = 1.0;
        let mut m = Metal::new(sr);
        let out: Vec<f32> = (0..48_000)
            .map(|n| {
                let x = (TAU * 1000.0 * n as f32 / sr).sin() * 0.5;
                m.process(&s, [x, x], 0.0, 0.0)[0]
            })
            .collect();
        let seg = &out[4800..];
        let zc = seg.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / (seg.len() as f32 / sr);
        assert!((zc - 1300.0).abs() < 25.0, "shifted to {zc}");
    }

    #[test]
    fn multiband_is_transparent_without_drive() {
        let sr = 48_000.0;
        let p = MbDriveParams::default();
        let mut s = MbSnap::read(&p);
        s.drive = [0.0; 3];
        let mut mb = MbDrive::new(sr);
        let (mut ein, mut eout) = (0.0f32, 0.0f32);
        for n in 0..48_000 {
            let x = (TAU * 220.0 * n as f32 / sr).sin() + 0.5 * (TAU * 3300.0 * n as f32 / sr).sin();
            let y = mb.process(&s, [x, x], 0.0)[0];
            if n > 4800 {
                ein += x * x;
                eout += y * y;
            }
        }
        assert!((eout / ein - 1.0).abs() < 0.03, "energy ratio {}", eout / ein);
    }

    #[test]
    fn transient_designer_boosts_attacks() {
        let sr = 48_000.0;
        let p = TransientParams::default();
        let mut s = TransientSnap::read(&p, sr);
        s.attack = 1.0;
        s.sustain = 0.0;
        s.punch = 0.0;
        s.focus = 0.0;
        let mut t = Transient::new(sr);
        // A decaying tone burst.
        let input: Vec<f32> = (0..9600).map(|n| (TAU * 200.0 * n as f32 / sr).sin() * (-(n as f32) / 2400.0).exp()).collect();
        let out: Vec<f32> = input.iter().map(|&x| t.process(&s, [x, x], 0.0)[0]).collect();
        let pk = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(pk(&out[..480]) > pk(&input[..480]) * 1.3, "attack not boosted");
        assert!(out.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn fold_and_motion_are_finite() {
        let sr = 48_000.0;
        let mut f = Fold::new();
        let mut fs = FoldSnap::read(&FoldParams::default(), sr);
        fs.stages = 1.0;
        fs.fb = 0.9;
        let mut sm = StereoMotion::new(sr);
        let ms = MotionSnap::read(&StereoMotionParams::default());
        for n in 0..48_000 {
            let x = (TAU * 110.0 * n as f32 / sr).sin();
            let y = f.process(&fs, [x, x], 0.5, 0.5);
            let z = sm.process(&ms, y, n as f64 / 12_000.0, 0.0, 0.0);
            assert!(y[0].is_finite() && z[0].is_finite() && z[1].is_finite());
            assert!(y[0].abs() < 4.0);
        }
    }

    #[test]
    fn sub_harmonic_tracks_an_octave_down() {
        let sr = 48_000.0;
        let mut s = SubSnap::read(&SubHarmParams::default(), sr);
        s.source = SubSource::Track;
        s.env = SubEnvMode::Gate;
        let mut sh = SubHarm::new(sr);
        let out: Vec<f32> = (0..48_000)
            .map(|n| sh.process(&s, (TAU * 110.0 * n as f32 / sr).sin() * 0.5, None, true, 0.0))
            .collect();
        let seg = &out[24_000..];
        let zc = seg.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / (seg.len() as f32 / sr);
        assert!((zc - 55.0).abs() < 4.0, "sub at {zc}");
    }
}
