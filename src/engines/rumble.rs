//! Rumble Engine: the classic techno rumble (kick -> distortion -> long reverb -> filters -> pump),
//! plus feedback, pitch/feedback/filter movement, texture, compression and a low/high split that
//! keeps the sub mono and clean while the upper rumble gets dirty and wide.

use crate::dsp::*;
use crate::xparams::{RumbleParams, RumbleSource, ShapeType};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
pub struct RumbleSnap {
    pub on: bool,
    pub level: f32,
    pub source: RumbleSource,
    pub sync: bool,
    pulse_beats: f64,
    size: f32,
    fb: f32,
    drive: f32,
    dtype: ShapeType,
    lp: f32,
    lp_k: f32,
    hp: f32,
    comp: f32,
    width: f32,
    tex: f32,
    noise: f32,
    pmod: f32,
    mod_beats: f64,
    vol_mod: f32,
    vol_beats: f64,
    fmove: f32,
    fbmod: f32,
    pump: f32,
    pump_rel: f32,
    mb: bool,
    sub_freq: f32,
    emph: f32,
}

impl RumbleSnap {
    pub fn read(p: &RumbleParams, sr: f32) -> Self {
        Self {
            on: p.on.value(),
            level: p.level.value(),
            source: p.source.value(),
            sync: p.sync.value(),
            pulse_beats: p.pulse_div.value().beats(),
            size: p.decay.value(),
            fb: p.feedback.value(),
            drive: p.drive.value(),
            dtype: p.drive_type.value(),
            lp: p.lowpass.value(),
            lp_k: 2.0 - 1.85 * p.resonance.value(),
            hp: p.highpass.value(),
            comp: p.compression.value(),
            width: p.width.value(),
            tex: p.texture.value(),
            noise: p.noise.value(),
            pmod: p.pitch_mod.value(),
            mod_beats: p.mod_div.value().beats(),
            vol_mod: p.vol_mod.value(),
            vol_beats: p.vol_div.value().beats(),
            fmove: p.filter_move.value(),
            fbmod: p.feedback_mod.value(),
            pump: p.pump.value(),
            pump_rel: smooth_coef(30.0 + 400.0 * p.pump_release.value(), sr),
            mb: p.multiband.value(),
            sub_freq: p.sub_freq.value(),
            emph: p.emphasis.value(),
        }
    }
}

pub struct Rumble {
    sr: f32,
    reverb: Reverb,
    fb_state: f32,
    fb_lp: OnePole,
    lp: [Svf; 2],
    hp: [Svf; 2],
    emph: [Biquad; 2],
    emph_key: (f32, f32),
    pdelay: DelayLine,
    xover: [Crossover; 2],
    comp: Follower,
    noise_lp: OnePole,
    tex_lp: OnePole,
    rng: Rng,
    pulse_ph: f32,
    pulse_env: f32,
    pulse_penv: f32,
    last_pulse: i64,
    pump_env: f32,
    vol_smooth: f32,
    pub meter: f32,
}

impl Rumble {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            reverb: Reverb::new(sr),
            fb_state: 0.0,
            fb_lp: OnePole::default(),
            lp: Default::default(),
            hp: Default::default(),
            emph: Default::default(),
            emph_key: (0.0, -1.0),
            pdelay: DelayLine::new((0.05 * sr) as usize + 4),
            xover: Default::default(),
            comp: {
                let mut f = Follower::default();
                f.set(5.0, 150.0, sr);
                f
            },
            noise_lp: OnePole::default(),
            tex_lp: OnePole::default(),
            rng: Rng::new(0xB0B),
            pulse_ph: 0.0,
            pulse_env: 0.0,
            pulse_penv: 0.0,
            last_pulse: i64::MIN,
            pump_env: 0.0,
            vol_smooth: 1.0,
            meter: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.reverb.clear();
        self.pdelay.clear();
        self.fb_state = 0.0;
        self.lp = Default::default();
        self.hp = Default::default();
        self.pump_env = 0.0;
        self.meter = 0.0;
    }

    /// `input` is the selected source (kick, sidechain or synth), `kick_hit` is true on the sample
    /// a kick starts. Returns the stereo rumble.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        s: &RumbleSnap,
        input: f32,
        kick_hit: bool,
        beat: f64,
        cut_mod_oct: f32,
        fb_mod: f32,
        level_mod: f32,
    ) -> (f32, f32) {
        let sr = self.sr;
        // Independent pulse: a low thump on the grid, also the pump trigger when not kick-synced.
        let step = (beat / s.pulse_beats).floor() as i64;
        let new_step = step != self.last_pulse;
        self.last_pulse = step;
        let mut x = input;
        if s.source == RumbleSource::Pulse {
            if new_step {
                self.pulse_env = 1.0;
                self.pulse_penv = 1.0;
            }
            let f = s.sub_freq * (1.0 + 2.5 * self.pulse_penv);
            self.pulse_ph = (self.pulse_ph + f / sr).fract();
            x = (self.pulse_ph * TAU).sin() * self.pulse_env;
            self.pulse_env *= 0.9997;
            self.pulse_penv *= 0.998;
        }
        let pump_trigger = if s.sync && s.source == RumbleSource::Kick { kick_hit } else { new_step };

        // Pre-distortion feeds the reverb with harmonics so the tail "growls".
        x = shape_sample(s.dtype, x * 1.4, s.drive);

        // Pitch modulation: a slowly swept delay before the reverb.
        let lfo = (beat / s.mod_beats).fract() as f32;
        self.pdelay.write(x);
        if s.pmod > 0.0 {
            let d = (0.004 + 0.012 * s.pmod * (0.5 + 0.5 * (lfo * TAU).sin())) * sr;
            x = self.pdelay.read(d);
        }

        let fb = (s.fb + s.fbmod * 0.4 * ((lfo + 0.25) * TAU).sin() + fb_mod * 0.5).clamp(0.0, 0.97);
        let rev_in = x * 2.5 + fast_tanh(self.fb_state * fb * 1.5);
        let (wl, wr) = self.reverb.process(rev_in, rev_in, s.size, 0.75);
        let (mut l, mut r) = (wl * 6.0, wr * 6.0);
        self.fb_state = self.fb_lp.lp((l + r) * 0.5, 0.05);

        // Filters, with movement.
        let oct = s.fmove * 2.0 * (lfo * TAU).sin() + cut_mod_oct;
        let fc = (s.lp * 2f32.powf(oct)).clamp(25.0, sr * 0.45);
        let g = (std::f32::consts::PI * fc / sr).tan();
        let gh = (std::f32::consts::PI * s.hp.min(sr * 0.45) / sr).tan();
        if (s.sub_freq, s.lp) != self.emph_key {
            for b in self.emph.iter_mut() {
                b.set_peak(s.sub_freq, 1.1, 9.0, sr);
            }
            self.emph_key = (s.sub_freq, s.lp);
        }
        let mut io = [l, r];
        for ch in 0..2 {
            let y = self.lp[ch].process(io[ch], g, s.lp_k).lp;
            let y = self.hp[ch].process(y, gh, 1.4).hp;
            io[ch] = y;
        }
        // Low-end emphasis: blend in a +9 dB peak at the sub frequency.
        l = io[0];
        r = io[1];
        let el = self.emph[0].process(l);
        let er = self.emph[1].process(r);
        let em = s.emph;
        l += (el - l) * em;
        r += (er - r) * em;

        // Texture: slow grainy amplitude wobble + a noise component that follows the rumble.
        if s.tex > 0.0 || s.noise > 0.0 {
            let n = self.rng.bipolar();
            let grain = self.tex_lp.lp(n, 0.002) * 12.0;
            let g = 1.0 + s.tex * grain.clamp(-0.8, 0.8);
            let lvl = (l.abs() + r.abs()) * 0.5;
            let nz = self.noise_lp.lp(self.rng.bipolar(), 0.08) * s.noise * lvl * 3.0;
            l = l * g + nz;
            r = r * g - nz;
        }

        // Split: mono, clean low end; dirty, wide highs.
        if s.mb {
            let (ll, lh) = self.xover[0].split(l);
            let (rl, rh) = self.xover[1].split(r);
            let low = (ll + rl) * 0.5;
            let hl = shape_sample(ShapeType::Tape, lh, 0.2 + s.drive * 0.4);
            let hr = shape_sample(ShapeType::Tape, rh, 0.2 + s.drive * 0.4);
            l = low + hl;
            r = low + hr;
        }
        let mid = (l + r) * 0.5;
        let side = (l - r) * 0.5 * s.width * 2.0;
        l = mid + side;
        r = mid - side;

        // Compression.
        if s.comp > 0.0 {
            let e = self.comp.process(mid);
            let gain = (1.0 + s.comp * 1.5) / (1.0 + s.comp * 8.0 * e);
            l *= gain;
            r *= gain;
        }

        // Pump on the kick (or the pulse grid).
        if pump_trigger {
            self.pump_env = 1.0;
        }
        self.pump_env -= self.pump_env * s.pump_rel;
        let pg = 1.0 - s.pump * self.pump_env;

        // Rhythmic volume modulation.
        let vph = (beat / s.vol_beats).fract() as f32;
        let vt = 1.0 - s.vol_mod * (0.5 - 0.5 * (vph * TAU).cos());
        self.vol_smooth += (vt - self.vol_smooth) * 0.01;

        let gain = pg * self.vol_smooth * (s.level + level_mod).clamp(0.0, 1.5);
        l = (l * gain).clamp(-3.0, 3.0);
        r = (r * gain).clamp(-3.0, 3.0);
        self.meter = self.meter * 0.999 + (l.abs() + r.abs()) * 0.0005;
        (l, r)
    }

    pub fn set_split(&mut self, hz: f32) {
        for x in self.xover.iter_mut() {
            x.set(hz, self.sr);
        }
    }
}
