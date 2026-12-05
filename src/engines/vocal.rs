//! Vocal Synthesis Engine: source-filter formant synthesis. A glottal pulse (Rosenberg model, with
//! jitter / shimmer / period doubling for roughness and pulsed aspiration noise for breath) drives
//! five parallel formant resonators whose frequencies come from measured vowel data for adult male
//! and female voices; "Character" interpolates between them continuously. This makes vowel and
//! chant-like timbres. It is not a speech or voice-cloning system and makes no words.
//!
//! In External mode the same formant bank filters the sidechain input instead (with an optional
//! pitch shift), which imposes vowels on any sound.

use crate::dsp::*;
use crate::patterns::{Step, VoxStep};
use crate::xparams::{RitualParams, RitualStyle, VoxLayerParams, VoxParams, VoxSource, VoxTrigger, VOX_LAYERS};
use std::f32::consts::{PI, TAU};

// Formant data, vowels A E I O U. Male (tenor) and female (alto / soprano) from the classic
// Peterson-Barney style tables used in formant synthesis.
const MALE_F: [[f32; 5]; 5] = [
    [650.0, 1080.0, 2650.0, 2900.0, 3250.0],
    [400.0, 1700.0, 2600.0, 3200.0, 3580.0],
    [290.0, 1870.0, 2800.0, 3250.0, 3540.0],
    [400.0, 800.0, 2600.0, 2800.0, 3000.0],
    [350.0, 600.0, 2700.0, 2900.0, 3300.0],
];
const MALE_DB: [[f32; 5]; 5] = [
    [0.0, -6.0, -7.0, -8.0, -22.0],
    [0.0, -14.0, -12.0, -14.0, -20.0],
    [0.0, -15.0, -18.0, -20.0, -30.0],
    [0.0, -10.0, -12.0, -12.0, -26.0],
    [0.0, -20.0, -17.0, -14.0, -26.0],
];
const MALE_BW: [[f32; 5]; 5] = [
    [80.0, 90.0, 120.0, 130.0, 140.0],
    [70.0, 80.0, 100.0, 120.0, 120.0],
    [40.0, 90.0, 100.0, 120.0, 120.0],
    [40.0, 80.0, 100.0, 120.0, 120.0],
    [40.0, 60.0, 100.0, 120.0, 120.0],
];
const FEMALE_F: [[f32; 5]; 5] = [
    [800.0, 1150.0, 2800.0, 3500.0, 4950.0],
    [400.0, 1600.0, 2700.0, 3300.0, 4950.0],
    [350.0, 1700.0, 2700.0, 3700.0, 4950.0],
    [450.0, 800.0, 2830.0, 3500.0, 4950.0],
    [325.0, 700.0, 2530.0, 3500.0, 4950.0],
];
const FEMALE_DB: [[f32; 5]; 5] = [
    [0.0, -4.0, -18.0, -24.0, -30.0],
    [0.0, -12.0, -16.0, -22.0, -30.0],
    [0.0, -12.0, -20.0, -24.0, -30.0],
    [0.0, -9.0, -16.0, -22.0, -30.0],
    [0.0, -12.0, -24.0, -28.0, -30.0],
];
const FEMALE_BW: [[f32; 5]; 5] = [
    [80.0, 90.0, 120.0, 130.0, 140.0],
    [60.0, 80.0, 120.0, 150.0, 200.0],
    [50.0, 100.0, 120.0, 150.0, 200.0],
    [70.0, 80.0, 100.0, 130.0, 135.0],
    [50.0, 60.0, 170.0, 180.0, 200.0],
];

/// Formant frequencies / bandwidths / linear gains for a vowel position (0..4) and character
/// (0 = male, 1 = female).
pub fn formants(vowel: f32, character: f32) -> ([f32; 5], [f32; 5], [f32; 5]) {
    let v = vowel.clamp(0.0, 4.0);
    let i = (v.floor() as usize).min(3);
    let t = v - i as f32;
    let c = character.clamp(0.0, 1.0);
    let mut f = [0.0; 5];
    let mut bw = [0.0; 5];
    let mut g = [0.0; 5];
    for k in 0..5 {
        let geo = |a: f32, b: f32, t: f32| a * (b / a).powf(t);
        let m = geo(MALE_F[i][k], MALE_F[i + 1][k], t);
        let fe = geo(FEMALE_F[i][k], FEMALE_F[i + 1][k], t);
        f[k] = geo(m, fe, c);
        let mb = MALE_BW[i][k] + (MALE_BW[i + 1][k] - MALE_BW[i][k]) * t;
        let fb = FEMALE_BW[i][k] + (FEMALE_BW[i + 1][k] - FEMALE_BW[i][k]) * t;
        bw[k] = mb + (fb - mb) * c;
        let md = MALE_DB[i][k] + (MALE_DB[i + 1][k] - MALE_DB[i][k]) * t;
        let fd = FEMALE_DB[i][k] + (FEMALE_DB[i + 1][k] - FEMALE_DB[i][k]) * t;
        g[k] = 10f32.powf((md + (fd - md) * c).max(-30.0) / 20.0);
    }
    (f, bw, g)
}

#[derive(Clone, Copy)]
pub struct LayerSnap {
    pub on: bool,
    pitch: f32,
    formant: f32,
    vowel: f32,
    character: f32,
    breath: f32,
    intensity: f32,
    att: f32,
    rel: f32,
    pan: f32,
    level: f32,
    choir: usize,
    detune: f32,
}

#[derive(Clone, Copy)]
pub struct VoxSnap {
    pub on: bool,
    pub level: f32,
    pub source: VoxSource,
    pub trigger: VoxTrigger,
    pub root: i32,
    vowel: f32,
    character: f32,
    tract: f32,
    fshift: f32,
    breath: f32,
    nasal: f32,
    rough: f32,
    intensity: f32,
    unvoiced: f32,
    resonance: f32,
    vib_rate: f32,
    vib_depth: f32,
    fmod_rate: f32,
    fmod_depth: f32,
    glide: f32,
    drive: f32,
    ext_pitch: f32,
    pub layers: [LayerSnap; VOX_LAYERS],
    pub ritual: RitualSnap,
}

#[derive(Clone, Copy)]
pub struct RitualSnap {
    pub on: bool,
    pub style: RitualStyle,
    pub intensity: f32,
    pub call_response: bool,
    pub perc_trigger: usize,
    pub perc_prob: f32,
    pub accent_cycle: u32,
    pub organic: f32,
    pub poly: f32,
}

impl RitualSnap {
    pub fn read(p: &RitualParams) -> Self {
        let on = p.on.value();
        Self {
            on,
            style: if on { p.style.value() } else { RitualStyle::Off },
            intensity: p.intensity.value(),
            call_response: on && p.call_response.value(),
            perc_trigger: if on { p.perc_trigger.value().max(0) as usize } else { 0 },
            perc_prob: p.perc_prob.value(),
            accent_cycle: if on { p.accent_cycle.value().max(0) as u32 } else { 0 },
            organic: if on { p.organic.value() } else { 0.0 },
            poly: if on { p.poly_mod.value() } else { 0.0 },
        }
    }
}

impl VoxSnap {
    pub fn read(p: &VoxParams, layers: &[VoxLayerParams; VOX_LAYERS], ritual: &RitualParams, sr: f32) -> Self {
        let ar = |ms: f32| smooth_coef(ms / 3.0, sr);
        Self {
            on: p.on.value(),
            level: p.level.value(),
            source: p.source.value(),
            trigger: p.trigger.value(),
            root: p.root.value(),
            vowel: p.vowel.value(),
            character: p.character.value(),
            tract: p.tract.value(),
            fshift: p.formant_shift.value(),
            breath: p.breath.value(),
            nasal: p.nasality.value(),
            rough: p.roughness.value(),
            intensity: p.intensity.value(),
            unvoiced: p.unvoiced.value(),
            resonance: p.resonance.value(),
            vib_rate: p.vib_rate.value(),
            vib_depth: p.vib_depth.value(),
            fmod_rate: p.fmod_rate.value(),
            fmod_depth: p.fmod_depth.value(),
            glide: smooth_coef(p.glide.value() / 3.0, sr),
            drive: p.drive.value(),
            ext_pitch: p.ext_pitch.value(),
            layers: std::array::from_fn(|i| {
                let l = &layers[i];
                LayerSnap {
                    on: l.on.value(),
                    pitch: l.pitch.value(),
                    formant: l.formant.value(),
                    vowel: l.vowel.value(),
                    character: l.character.value(),
                    breath: l.breath.value(),
                    intensity: l.intensity.value(),
                    att: ar(l.attack.value()),
                    rel: ar(l.release.value()),
                    pan: l.pan.value(),
                    level: l.level.value(),
                    choir: l.choir.value().clamp(1, 4) as usize,
                    detune: l.detune.value(),
                }
            }),
            ritual: RitualSnap::read(ritual),
        }
    }

    pub fn takes_midi(&self) -> bool {
        matches!(self.trigger, VoxTrigger::Midi | VoxTrigger::Both)
    }
    pub fn takes_seq(&self) -> bool {
        matches!(self.trigger, VoxTrigger::Sequencer | VoxTrigger::Both)
    }
}

/// Modulation-bus inputs for the vocal engine (already scaled).
#[derive(Clone, Copy, Default)]
pub struct VoxMods {
    pub formant_st: f32,
    pub vowel: f32,
    pub breath: f32,
    pub intensity: f32,
    pub pitch_st: f32,
}

#[derive(Clone, Copy, Default)]
struct Glottis {
    p: f32,
    prev: f32,
    jitter: f32,
    amp: f32,
    odd: bool,
}

#[derive(Clone, Copy, Default)]
struct Layer {
    glottis: [Glottis; 4],
    formant: [Svf; 5],
    fg: [f32; 5],
    fk: [f32; 5],
    fgain: [f32; 5],
    tilt: OnePole,
    nasal_bp: Svf,
    nasal_notch: Biquad,
    nasal_key: f32,
    env: f32,
    gate: bool,
    pitch: f32,
    target: f32,
    vel: f32,
}

/// Short-delay pitch shifter for the external input.
struct Shifter {
    buf: DelayLine,
    phase: f32,
}

pub struct Vocal {
    sr: f32,
    layers: [Layer; VOX_LAYERS],
    rng: Rng,
    vib_ph: f32,
    fmod_ph: f32,
    drift_ph: f32,
    counter: u32,
    held: [u8; 16],
    n_held: usize,
    midi_gate: bool,
    seq_off: Option<f64>,
    step: VoxStep,
    step_accent: f32,
    shout: f32,
    shift: Shifter,
    trig_count: u32,
    pub level_meter: f32,
    pub vowel_now: f32,
}

impl Vocal {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            layers: [Layer { pitch: 48.0, target: 48.0, vel: 1.0, ..Default::default() }; VOX_LAYERS],
            rng: Rng::new(0x70C),
            vib_ph: 0.0,
            fmod_ph: 0.0,
            drift_ph: 0.0,
            counter: 0,
            held: [0; 16],
            n_held: 0,
            midi_gate: false,
            seq_off: None,
            step: VoxStep::default(),
            step_accent: 0.0,
            shout: 0.0,
            shift: Shifter { buf: DelayLine::new((0.1 * sr) as usize), phase: 0.0 },
            trig_count: 0,
            level_meter: 0.0,
            vowel_now: 0.0,
        }
    }

    /// Back to silence without touching the allocated buffer (safe on the audio thread).
    pub fn reset(&mut self) {
        self.layers = [Layer { pitch: 48.0, target: 48.0, vel: 1.0, ..Default::default() }; VOX_LAYERS];
        self.vib_ph = 0.0;
        self.fmod_ph = 0.0;
        self.drift_ph = 0.0;
        self.counter = 0;
        self.n_held = 0;
        self.midi_gate = false;
        self.seq_off = None;
        self.step = VoxStep::default();
        self.step_accent = 0.0;
        self.shout = 0.0;
        self.shift.buf.clear();
        self.shift.phase = 0.0;
        self.level_meter = 0.0;
        self.vowel_now = 0.0;
    }

    fn start(&mut self, s: &VoxSnap, note: f32, vel: f32, mask: [bool; VOX_LAYERS], legato: bool) {
        self.shout = 1.0;
        self.trig_count = self.trig_count.wrapping_add(1);
        for (i, l) in self.layers.iter_mut().enumerate() {
            if !mask[i] {
                l.gate = false;
                continue;
            }
            let t = note + s.layers[i].pitch;
            l.target = t;
            if !legato || l.env < 0.01 {
                l.pitch = t;
            }
            l.gate = true;
            l.vel = vel;
        }
    }

    pub fn note_on(&mut self, s: &VoxSnap, note: u8, vel: f32) {
        if self.n_held < self.held.len() {
            self.held[self.n_held] = note;
            self.n_held += 1;
        }
        let legato = self.midi_gate;
        self.midi_gate = true;
        self.step = VoxStep { vowel: 0.0, pitch: 0, formant: 0.0, breath: 0.0, rough: 0.0 };
        self.step_accent = if vel > 0.8 { 1.0 } else { 0.0 };
        self.start(s, note as f32, vel, [true; VOX_LAYERS], legato);
    }

    pub fn note_off(&mut self, s: &VoxSnap, note: u8) {
        if let Some(i) = self.held[..self.n_held].iter().position(|&n| n == note) {
            self.held.copy_within(i + 1..self.n_held, i);
            self.n_held -= 1;
        }
        if self.n_held > 0 {
            let prev = self.held[self.n_held - 1];
            for (i, l) in self.layers.iter_mut().enumerate() {
                l.target = prev as f32 + s.layers[i].pitch;
            }
        } else {
            self.midi_gate = false;
            if self.seq_off.is_none() {
                for l in self.layers.iter_mut() {
                    l.gate = false;
                }
            }
        }
    }

    pub fn all_off(&mut self) {
        self.n_held = 0;
        self.midi_gate = false;
        self.seq_off = None;
        for l in self.layers.iter_mut() {
            l.gate = false;
        }
    }

    /// A sequencer (or percussion-triggered) vocal event. `gate_beats` is how long it stays open.
    #[allow(clippy::too_many_arguments)]
    pub fn seq_trigger(&mut self, s: &VoxSnap, step: &Step, ext: &VoxStep, root: f32, beat: f64, gate_beats: f64, mask: [bool; VOX_LAYERS]) {
        self.step = *ext;
        self.step_accent = if step.accent { 1.0 } else { 0.0 };
        self.seq_off = Some(beat + gate_beats.max(0.01));
        let legato = step.slide;
        self.start(s, root + ext.pitch as f32, step.level, mask, legato);
    }

    pub fn trig_count(&self) -> u32 {
        self.trig_count
    }

    #[inline]
    fn glottal(p: f32, oq: f32) -> f32 {
        let tp = oq * 0.66;
        let tn = oq * 0.34;
        if p < tp {
            0.5 * (1.0 - (PI * p / tp).cos())
        } else if p < tp + tn {
            (0.5 * PI * (p - tp) / tn).cos()
        } else {
            0.0
        }
    }

    fn update_formants(&mut self, s: &VoxSnap, li: usize, vowel: f32, shift_st: f32, character: f32) {
        let sr = self.sr;
        let (f, bw, g) = formants(vowel, character);
        let ratio = semis_to_ratio(shift_st) / s.tract;
        let q_scale = 1.6 - s.resonance * 1.3;
        let l = &mut self.layers[li];
        for k in 0..5 {
            let fk = (f[k] * ratio).clamp(60.0, sr * 0.45);
            l.fg[k] = (PI * fk / sr).tan();
            l.fk[k] = (bw[k] * ratio.sqrt() * q_scale / fk).clamp(0.01, 1.5);
            l.fgain[k] = g[k];
        }
        let nk = 900.0 * ratio;
        if (nk - l.nasal_key).abs() > 5.0 {
            l.nasal_notch.set_notch(nk, 2.0, sr);
            l.nasal_key = nk;
        }
    }

    /// Renders one stereo sample. `aux` is the sidechain input (External source).
    pub fn process(&mut self, s: &VoxSnap, m: &VoxMods, aux: f32, beat: f64) -> (f32, f32) {
        let sr = self.sr;
        if let Some(off) = self.seq_off {
            if beat >= off || beat + 64.0 < off {
                self.seq_off = None;
                if !self.midi_gate {
                    for l in self.layers.iter_mut() {
                        l.gate = false;
                    }
                }
            }
        }
        let rt = &s.ritual;
        let ri = rt.intensity;
        self.vib_ph = (self.vib_ph + s.vib_rate / sr).fract();
        self.fmod_ph = (self.fmod_ph + s.fmod_rate / sr).fract();
        self.drift_ph = (self.drift_ph + 0.11 / sr).fract();
        let vib = (self.vib_ph * TAU).sin() * s.vib_depth;
        let fmod = (self.fmod_ph * TAU).sin() * s.fmod_depth * 6.0;
        self.shout *= 0.9996;

        // Ritual style shaping.
        let mut vowel_off = 0.0;
        let mut pitch_off = 0.0;
        let mut amp_mod = 1.0;
        let mut rough_add = 0.0;
        let mut breath_add = 0.0;
        let mut voiced = 1.0;
        let mut shift_add = 0.0;
        let mut int_add = 0.0;
        let mut extra_choir = 0usize;
        match rt.style {
            RitualStyle::Off => {}
            RitualStyle::Chant => {
                vowel_off = (self.drift_ph * TAU).sin() * 0.8 * ri;
                shift_add = -2.5 * ri;
                rough_add = 0.1 * ri;
                extra_choir = (ri * 2.5) as usize;
            }
            RitualStyle::Shout => {
                pitch_off = 7.0 * self.shout * self.shout * ri;
                rough_add = 0.35 * ri;
                int_add = 0.35 * ri;
                amp_mod = (self.shout * 1.6).min(1.0);
            }
            RitualStyle::Breath => {
                voiced = 1.0 - 0.85 * ri;
                breath_add = 0.5 + 0.4 * ri;
            }
            RitualStyle::Pulse => {
                let ph = (beat * 4.0).fract() as f32;
                amp_mod = (1.0 - ph).powf(1.0 + 4.0 * ri);
                vowel_off = ((beat * 4.0).floor() as i64).rem_euclid(3) as f32 * 1.5 * ri;
            }
            RitualStyle::CallResponse => {}
            RitualStyle::Stab => {
                amp_mod = (self.shout * 3.0).min(1.0) * self.shout;
                int_add = 0.3 * ri;
                rough_add = 0.15 * ri;
            }
        }
        if rt.poly > 0.0 {
            // Three against four: two cycles at 3 and 4 beats bend the vowel and formants.
            let a = ((beat / 3.0).fract() as f32 * TAU).sin();
            let b = ((beat / 4.0).fract() as f32 * TAU).sin();
            vowel_off += (a + b) * 0.6 * rt.poly;
            shift_add += a * b * 2.0 * rt.poly;
        }

        let st = self.step;
        let vowel_base = s.vowel + st.vowel * if self.seq_off.is_some() { 1.0 } else { 0.0 } + m.vowel + vowel_off;
        self.vowel_now = vowel_base.clamp(0.0, 4.0);
        let update = self.counter % 16 == 0;
        self.counter = self.counter.wrapping_add(1);

        // External input, pitch shifted.
        let ext = if s.source == VoxSource::External {
            self.shift.buf.write(aux);
            if s.ext_pitch.abs() > 0.01 {
                let ratio = semis_to_ratio(s.ext_pitch);
                let win = 0.04 * sr;
                self.shift.phase = (self.shift.phase + (1.0 - ratio) / win).rem_euclid(1.0);
                let p1 = self.shift.phase;
                let p2 = (p1 + 0.5).fract();
                let a = self.shift.buf.read(4.0 + p1 * win);
                let b = self.shift.buf.read(4.0 + p2 * win);
                let w1 = (PI * p1).sin();
                let w2 = (PI * p2).sin();
                a * w1 * w1 + b * w2 * w2
            } else {
                aux
            }
        } else {
            0.0
        };

        let mut out_l = 0.0;
        let mut out_r = 0.0;
        for li in 0..VOX_LAYERS {
            let ls = s.layers[li];
            if !ls.on {
                continue;
            }
            let character = (s.character + (ls.character - 0.5) * 0.8).clamp(0.0, 1.0);
            if update {
                let vowel = (vowel_base + ls.vowel).clamp(0.0, 4.0);
                let shift = s.fshift + ls.formant + st.formant * 12.0 + m.formant_st + fmod + shift_add;
                self.update_formants(s, li, vowel, shift, character);
            }
            let rough = (s.rough + st.rough + rough_add).clamp(0.0, 1.0);
            let breath = (s.breath + ls.breath + st.breath + m.breath + breath_add).clamp(0.0, 1.0);
            let intensity = (s.intensity * (0.5 + ls.intensity) + m.intensity + int_add + self.step_accent * 0.25).clamp(0.0, 1.0);
            let rng = &mut self.rng;
            let l = &mut self.layers[li];

            let external = s.source == VoxSource::External;
            let gate = if external { true } else { l.gate };
            let c = if gate { ls.att } else { ls.rel };
            l.env += ((if gate { 1.0 } else { 0.0 }) - l.env) * c;
            if l.env < 1e-4 && !gate {
                l.env = 0.0;
                continue;
            }
            l.pitch += (l.target - l.pitch) * s.glide;

            let src;
            if external {
                src = ext * 3.0 + rng.bipolar() * breath * 0.3 * ext.abs().sqrt();
            } else {
                let pitch = l.pitch + vib + m.pitch_st + pitch_off;
                let f0 = 440.0 * semis_to_ratio(pitch - 69.0);
                let oq = 0.65 - 0.3 * intensity;
                let choir = (ls.choir + extra_choir).min(4);
                let mut g_sum = 0.0;
                let mut flow = 0.0;
                for v in 0..choir {
                    let det = if v == 0 { 0.0 } else { ls.detune * [0.0, 1.0, -1.0, 0.5][v] / 100.0 };
                    let f = f0 * semis_to_ratio(det) * l.glottis[v].jitter.max(0.5);
                    let inc = (f / sr).min(0.45);
                    let gl = &mut l.glottis[v];
                    gl.p += inc;
                    if gl.p >= 1.0 {
                        gl.p -= 1.0;
                        gl.jitter = 1.0 + rng.bipolar() * rough * 0.025;
                        gl.odd = !gl.odd;
                        let sub = if gl.odd { 1.0 - rough * 0.45 } else { 1.0 };
                        gl.amp = (1.0 - rng.unit() * rough * 0.35) * sub;
                    }
                    if gl.amp == 0.0 {
                        gl.amp = 1.0;
                        gl.jitter = 1.0;
                    }
                    let g = Self::glottal(gl.p, oq);
                    let d = (g - gl.prev) / inc.max(1e-4) * 0.08;
                    gl.prev = g;
                    flow += d * gl.amp;
                    g_sum += g;
                }
                let norm = 1.0 / (choir as f32).sqrt();
                let aspir = rng.bipolar() * (0.2 + g_sum * norm) * breath * 0.9;
                src = flow * norm * (1.0 - breath * 0.55) * voiced + aspir + rng.bipolar() * s.unvoiced * 0.5;
            }
            // Spectral tilt: soft voices lose their highs.
            let tilt_c = onepole_coef(500.0 + 7000.0 * intensity * intensity, sr).min(1.0);
            let soft = l.tilt.lp(src, tilt_c);
            let src = soft + (src - soft) * intensity * 0.6;

            let mut y = 0.0;
            for k in 0..5 {
                let o = l.formant[k].process(src, l.fg[k], l.fk[k]);
                y += o.bp * l.fk[k] * l.fgain[k];
            }
            if s.nasal > 0.0 {
                let nz = l.nasal_bp.process(src, (PI * 260.0 / sr).tan(), 0.6).bp * 0.6;
                let notched = l.nasal_notch.process(y);
                y = y * (1.0 - s.nasal) + (notched + nz) * s.nasal;
            }
            y *= 5.0 * (0.6 + intensity * 0.8);
            if s.drive > 0.0 {
                let g = 1.0 + s.drive * 10.0;
                y = fast_tanh(y * g) / fast_tanh(g).max(0.4);
            }
            let amp = l.env * ls.level * (0.4 + 0.6 * l.vel) * amp_mod;
            let (pl, pr) = pan_gains(ls.pan);
            out_l += y * amp * pl;
            out_r += y * amp * pr;
        }
        let l = (out_l * s.level).clamp(-3.0, 3.0);
        let r = (out_r * s.level).clamp(-3.0, 3.0);
        if !l.is_finite() || !r.is_finite() {
            self.reset();
            return (0.0, 0.0);
        }
        self.level_meter = self.level_meter * 0.999 + (l.abs() + r.abs()) * 0.0005;
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xparams::XParams;

    /// Energy of `x` near `f` Hz (Goertzel).
    fn power_at(x: &[f32], f: f32, sr: f32) -> f32 {
        let w = TAU * f / sr;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &v in x {
            let s0 = v + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - c * s1 * s2
    }

    fn render(vowel: f32, character: f32) -> Vec<f32> {
        let sr = 48_000.0;
        let x = XParams::default();
        let mut s = VoxSnap::read(&x.vox, &x.vox_layers, &x.ritual, sr);
        s.vowel = vowel;
        s.character = character;
        s.breath = 0.0;
        s.rough = 0.0;
        s.vib_depth = 0.0;
        s.layers[0].breath = 0.0;
        s.layers[0].character = 0.5;
        s.layers[1].on = false;
        let mut v = Vocal::new(sr);
        v.note_on(&s, 45, 1.0); // 110 Hz
        (0..24_000).map(|_| v.process(&s, &VoxMods::default(), 0.0, 0.0).0).collect()
    }

    #[test]
    fn vowels_have_their_formants() {
        let sr = 48_000.0;
        // 'A' has a strong F1 near 650 Hz, 'I' a low F1 (~290) and a high F2 (~1870).
        let a = render(0.0, 0.0);
        let i = render(2.0, 0.0);
        assert!(a.iter().all(|v| v.is_finite()));
        let a_ratio = power_at(&a[4800..], 660.0, sr) / power_at(&a[4800..], 1870.0, sr);
        let i_ratio = power_at(&i[4800..], 660.0, sr) / power_at(&i[4800..], 1870.0, sr);
        assert!(a_ratio > i_ratio * 4.0, "A {a_ratio} vs I {i_ratio}");
    }

    #[test]
    fn character_moves_formants_up() {
        let (fm, _, _) = formants(0.0, 0.0);
        let (ff, _, _) = formants(0.0, 1.0);
        let (fa, _, _) = formants(0.0, 0.5);
        assert!(ff[0] > fm[0] && fa[0] > fm[0] && fa[0] < ff[0]);
    }

    #[test]
    fn every_ritual_style_is_stable() {
        use nih_plug::prelude::Enum;
        let sr = 48_000.0;
        let x = XParams::default();
        for i in 0..RitualStyle::variants().len() {
            let mut s = VoxSnap::read(&x.vox, &x.vox_layers, &x.ritual, sr);
            s.ritual.style = RitualStyle::from_index(i);
            s.ritual.poly = 0.5;
            s.layers[1].on = true;
            s.layers[1].choir = 4;
            s.rough = 1.0;
            let mut v = Vocal::new(sr);
            v.note_on(&s, 40, 1.0);
            let mut peak = 0.0f32;
            for n in 0..24_000 {
                let (l, r) = v.process(&s, &VoxMods::default(), 0.0, n as f64 / 24_000.0);
                assert!(l.is_finite() && r.is_finite());
                peak = peak.max(l.abs());
            }
            assert!(peak > 0.01, "style {i} silent");
        }
    }
}
