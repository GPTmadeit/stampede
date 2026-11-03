//! The voice engine and the global modulation / effects chain, independent of the plugin glue so
//! it can be rendered offline in tests.

use crate::dsp::*;
use crate::params::*;
use crate::shared::{Shared, SCOPE_LEN};
use nih_plug::prelude::*;
use std::f32::consts::{PI, TAU};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const MAX_VOICES: usize = 32;
const MAX_UNISON: usize = 7;
const MAX_DELAY_SECONDS: f32 = 6.0;

/// Parameter values read once per block.
#[derive(Clone, Copy)]
struct OscSnap {
    on: bool,
    wave: Wave,
    pitch: f32, // semitone offset incl. octave/semi/fine
    level: f32,
    pan: f32,
    pw: f32,
    shape: f32,
    unison: usize,
    detune: f32,
    spread: f32,
    phase: f32,
    phase_random: f32,
    retrig: bool,
}

impl OscSnap {
    fn read(p: &OscParams) -> Self {
        Self {
            on: p.on.value(),
            wave: p.wave.value(),
            pitch: p.octave.value() as f32 * 12.0 + p.semi.value() as f32 + p.fine.value() / 100.0,
            level: p.level.value(),
            pan: p.pan.value(),
            pw: p.pw.value(),
            shape: p.shape.value(),
            unison: p.unison.value().clamp(1, MAX_UNISON as i32) as usize,
            detune: p.detune.value(),
            spread: p.spread.value(),
            phase: p.phase.value() / 360.0,
            phase_random: p.phase_random.value(),
            retrig: p.retrig.value(),
        }
    }
}

#[derive(Clone, Copy)]
struct LfoSnap {
    on: bool,
    shape: LfoShape,
    sync: bool,
    beats: f64,
    hz: f32,
    dest: LfoDest,
    amount: f32,
    retrig: bool,
    phase: f32,
}

impl LfoSnap {
    fn read(p: &LfoParams) -> Self {
        Self {
            on: p.on.value(),
            shape: p.shape.value(),
            sync: p.sync.value(),
            beats: p.division.value().beats(),
            hz: p.rate_hz.value(),
            dest: p.dest.value(),
            amount: p.amount.value(),
            retrig: p.retrig.value(),
            phase: p.phase.value() / 360.0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Mods {
    cutoff: f32, // octaves
    pitch: f32,  // semitones
    pitch_b: f32,
    pw: f32,
    shape: f32,
    fm: f32,
    res: f32,
    volume: f32,
    pan: f32,
    drive: f32,
}

impl Mods {
    fn add(&mut self, dest: LfoDest, v: f32) {
        match dest {
            LfoDest::Cutoff => self.cutoff += v * 4.0,
            LfoDest::Pitch => self.pitch += v * 12.0,
            LfoDest::OscBPitch => self.pitch_b += v * 12.0,
            LfoDest::PulseWidth => self.pw += v * 0.45,
            LfoDest::Shape => self.shape += v,
            LfoDest::Fm => self.fm += v,
            LfoDest::Resonance => self.res += v,
            LfoDest::Volume => self.volume += v,
            LfoDest::Pan => self.pan += v,
            LfoDest::Drive => self.drive += v,
        }
    }
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    key: u8,
    interval: i32,
    voice_id: Option<i32>,
    channel: u8,
    velocity: f32,
    pitch: f32,
    target_pitch: f32,
    age: u64,
    released: bool,
    phase_a: [f32; MAX_UNISON],
    phase_b: [f32; MAX_UNISON],
    phase_sub: f32,
    noise_lp: f32,
    amp: Adsr,
    filt: Adsr,
    pitch_env: f32,
    svf: [Svf; 2],
    ladder: [Ladder; 2],
    cutoff_smooth: f32,
    fade: f32, // short fade used when a voice is stolen
    stealing: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            key: 60,
            interval: 0,
            voice_id: None,
            channel: 0,
            velocity: 1.0,
            pitch: 60.0,
            target_pitch: 60.0,
            age: 0,
            released: false,
            phase_a: [0.0; MAX_UNISON],
            phase_b: [0.0; MAX_UNISON],
            phase_sub: 0.0,
            noise_lp: 0.0,
            amp: Adsr::default(),
            filt: Adsr::default(),
            pitch_env: 0.0,
            svf: [Svf::default(); 2],
            ladder: [Ladder::default(); 2],
            cutoff_smooth: -1.0,
            fade: 1.0,
            stealing: false,
        }
    }
}

pub struct Engine {
    params: Arc<StampedeParams>,
    pub shared: Arc<Shared>,
    sr: f32,
    voices: [Voice; MAX_VOICES],
    age_counter: u64,
    rng: Rng,
    held: Vec<u8>,
    last_pitch: Option<f32>,
    pitch_bend: f32,
    mod_wheel: f32,
    vibrato_phase: f32,

    // clocks
    pub bpm: f64,
    free_beat: f64,
    host_beat: Option<f64>,
    host_playing: bool,
    beat: f64,

    // global modulators
    lfo_phase: [f32; 2],
    lfo_held: [f32; 2],
    lfo_prev_phase: [f32; 2],
    lfo_val: [f32; 2],
    gate_smooth: f32,
    pseq_smooth: f32,
    duck_smooth: f32,
    ext_env: f32,

    // fx
    drive_tone: [OnePole; 2],
    crush_hold: [f32; 2],
    crush_count: f32,
    phaser: Phaser,
    delay: [DelayLine; 2],
    delay_time: f32,
    delay_lp: [OnePole; 2],
    delay_hp: [OnePole; 2],
    reverb: Reverb,
    reverb_hp: [OnePole; 2],

    // metering for the GUI
    peak: [f32; 2],
    drive_meter: f32,
    delay_meter: f32,
    reverb_meter: f32,
    scope_decim: u32,
}

/// Values that only change once per block.
struct BlockSnap {
    osc: [OscSnap; 2],
    fm: f32,
    ring: f32,
    sub_on: bool,
    sub_wave: SubWave,
    sub_oct: f32,
    sub_level: f32,
    noise_on: bool,
    noise_level: f32,
    noise_coef: f32,
    pitch_env_on: bool,
    pitch_env_amount: f32,
    pitch_env_coef: f32,
    glide_coef: f32,
    bend_range: f32,
    vel_sens: f32,
    filter_on: bool,
    filter_type: FilterType,
    cutoff: f32,
    res: f32,
    fdrive: f32,
    key_track: f32,
    fenv: f32,
    fvel: f32,
    accent: f32,
    lfo: [LfoSnap; 2],
    master: f32,
}

impl Engine {
    pub fn new(params: Arc<StampedeParams>, shared: Arc<Shared>, sr: f32) -> Self {
        let dl = (MAX_DELAY_SECONDS * sr) as usize + 8;
        Self {
            params,
            shared,
            sr,
            voices: [Voice::default(); MAX_VOICES],
            age_counter: 0,
            rng: Rng::new(0x5EED_1234),
            held: Vec::with_capacity(128),
            last_pitch: None,
            pitch_bend: 0.0,
            mod_wheel: 0.0,
            vibrato_phase: 0.0,
            bpm: 140.0,
            free_beat: 0.0,
            host_beat: None,
            host_playing: false,
            beat: 0.0,
            lfo_phase: [0.0; 2],
            lfo_held: [0.0; 2],
            lfo_prev_phase: [0.0; 2],
            lfo_val: [0.0; 2],
            gate_smooth: 1.0,
            pseq_smooth: 0.0,
            duck_smooth: 1.0,
            ext_env: 0.0,
            drive_tone: Default::default(),
            crush_hold: [0.0; 2],
            crush_count: 0.0,
            phaser: Phaser::default(),
            delay: [DelayLine::new(dl), DelayLine::new(dl)],
            delay_time: 0.0,
            delay_lp: Default::default(),
            delay_hp: Default::default(),
            reverb: Reverb::new(sr),
            reverb_hp: Default::default(),
            peak: [0.0; 2],
            drive_meter: 0.0,
            delay_meter: 0.0,
            reverb_meter: 0.0,
            scope_decim: 0,
        }
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            *v = Voice::default();
        }
        self.held.clear();
        self.last_pitch = None;
        self.phaser.clear();
        for d in self.delay.iter_mut() {
            d.clear();
        }
        self.reverb.clear();
        self.shared.clear_notes();
    }

    /// Called once per host buffer with the transport state.
    pub fn set_transport(&mut self, host_tempo: Option<f64>, playing: bool, pos_beats: Option<f64>) {
        let p = &self.params;
        let from_host = p.tempo_source.value() == TempoSource::Host && host_tempo.is_some();
        self.bpm = if from_host {
            host_tempo.unwrap_or(140.0)
        } else {
            p.manual_bpm.value() as f64
        }
        .clamp(20.0, 999.0);
        self.host_playing = playing && pos_beats.is_some();
        // With a manual BPM the clock still starts from the song position, but counts beats at the
        // manual tempo: host beats -> seconds -> manual beats.
        let scale = match host_tempo {
            Some(t) if !from_host && t > 0.0 => self.bpm / t,
            _ => 1.0,
        };
        self.host_beat = if self.host_playing { pos_beats.map(|b| b * scale) } else { None };
        self.shared.bpm.store(self.bpm as f32, Ordering::Relaxed);
        self.shared.bpm_from_host.store(from_host, Ordering::Relaxed);
        self.shared.playing.store(self.host_playing, Ordering::Relaxed);
    }

    pub fn pitch_bend(&mut self, normalized: f32) {
        self.pitch_bend = normalized * 2.0 - 1.0;
    }

    pub fn mod_wheel(&mut self, v: f32) {
        self.mod_wheel = v;
    }

    fn any_sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active && !v.released)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32, voice_id: Option<i32>, channel: u8) {
        self.shared.set_note(note, true);
        self.shared.note_on_count.fetch_add(1, Ordering::Relaxed);
        let p = self.params.clone();
        let mode = p.voice_mode.value();
        let fresh = !self.any_sounding();
        if fresh && !self.host_playing {
            // When jamming with the transport stopped, gate/sidechain/sequencer start on the note.
            self.free_beat = 0.0;
        }
        for (i, l) in [&p.lfo1, &p.lfo2].iter().enumerate() {
            if l.retrig.value() && (fresh || mode == VoiceMode::Poly) {
                self.lfo_phase[i] = 0.0;
            }
        }

        let intervals = p.chord.value().intervals();
        let glide = p.glide.value() > 0.0;

        if mode == VoiceMode::Poly {
            for &iv in intervals {
                let pitch = (note as i32 + iv) as f32;
                let start = match self.last_pitch {
                    Some(lp) if glide && p.glide_always.value() => lp + iv as f32,
                    _ => pitch,
                };
                let idx = self.alloc_voice();
                self.start_voice(idx, note, iv, voice_id, channel, velocity, start, pitch, true);
            }
            self.last_pitch = Some(note as f32);
            return;
        }

        // Mono / legato: one group of voices (one per chord note) follows the newest key.
        self.held.retain(|&n| n != note);
        self.held.push(note);
        let legato = !fresh;
        let retrigger = !legato || mode == VoiceMode::Mono;
        let do_glide = glide && (legato || p.glide_always.value());
        let group: usize = self.voices.iter().filter(|v| v.active && !v.released).count();
        if group == intervals.len() && legato {
            let mut k = 0;
            for v in self.voices.iter_mut().filter(|v| v.active && !v.released) {
                let iv = intervals[k];
                k += 1;
                v.key = note;
                v.interval = iv;
                v.target_pitch = (note as i32 + iv) as f32;
                if !do_glide {
                    v.pitch = v.target_pitch;
                }
                v.velocity = velocity;
                if retrigger {
                    v.amp.gate_on(false);
                    v.filt.gate_on(false);
                    v.pitch_env = 1.0;
                }
            }
        } else {
            let from = self.last_pitch;
            for v in self.voices.iter_mut() {
                if v.active {
                    v.amp.gate_off();
                    v.filt.gate_off();
                    v.released = true;
                }
            }
            for &iv in intervals {
                let pitch = (note as i32 + iv) as f32;
                let start = match from {
                    Some(lp) if do_glide => lp + iv as f32,
                    _ => pitch,
                };
                let idx = self.alloc_voice();
                self.start_voice(idx, note, iv, voice_id, channel, velocity, start, pitch, true);
            }
        }
        self.last_pitch = Some(note as f32);
    }

    pub fn note_off(&mut self, note: u8, voice_id: Option<i32>) {
        self.shared.set_note(note, false);
        let mode = self.params.voice_mode.value();
        if mode != VoiceMode::Poly {
            self.held.retain(|&n| n != note);
            let current = self.voices.iter().find(|v| v.active && !v.released).map(|v| v.key);
            if current != Some(note) {
                return;
            }
            if let Some(&prev) = self.held.last() {
                // Fall back to the previous held key, gliding there (classic mono-synth trill).
                let glide = self.params.glide.value() > 0.0;
                for v in self.voices.iter_mut().filter(|v| v.active && !v.released) {
                    v.key = prev;
                    v.target_pitch = (prev as i32 + v.interval) as f32;
                    if !glide {
                        v.pitch = v.target_pitch;
                    }
                }
                self.last_pitch = Some(prev as f32);
                return;
            }
        }
        for v in self.voices.iter_mut() {
            if v.active && !v.released && v.key == note && (voice_id.is_none() || v.voice_id == voice_id || mode != VoiceMode::Poly) {
                v.amp.gate_off();
                v.filt.gate_off();
                v.released = true;
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active {
                v.amp.gate_off();
                v.filt.gate_off();
                v.released = true;
            }
        }
        self.held.clear();
        self.shared.clear_notes();
    }

    fn alloc_voice(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        // Steal: prefer the oldest released voice, then the oldest overall.
        let pick = |released: bool| {
            self.voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.released == released)
                .min_by_key(|(_, v)| v.age)
                .map(|(i, _)| i)
        };
        pick(true).or_else(|| pick(false)).unwrap_or(0)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_voice(
        &mut self,
        idx: usize,
        key: u8,
        interval: i32,
        voice_id: Option<i32>,
        channel: u8,
        velocity: f32,
        start_pitch: f32,
        pitch: f32,
        from_zero: bool,
    ) {
        self.age_counter += 1;
        let pa = OscSnap::read(&self.params.osc_a);
        let pb = OscSnap::read(&self.params.osc_b);
        let was_active = self.voices[idx].active;
        let mut rng = self.rng;
        let v = &mut self.voices[idx];
        let keep_phase_a = !pa.retrig && was_active;
        let keep_phase_b = !pb.retrig && was_active;
        for u in 0..MAX_UNISON {
            if pa.retrig || !keep_phase_a {
                // Unison voices get spread phases so supersaws don't flam on every hit.
                let base = pa.phase + if u > 0 { rng.unit() * 0.5 + u as f32 * 0.137 } else { 0.0 };
                v.phase_a[u] = (base + rng.unit() * pa.phase_random).fract();
            }
            if pb.retrig || !keep_phase_b {
                let base = pb.phase + if u > 0 { rng.unit() * 0.5 + u as f32 * 0.211 } else { 0.0 };
                v.phase_b[u] = (base + rng.unit() * pb.phase_random).fract();
            }
        }
        self.rng = rng;
        v.phase_sub = if pa.retrig { pa.phase } else { v.phase_sub };
        v.active = true;
        v.released = false;
        v.key = key;
        v.interval = interval;
        v.voice_id = voice_id;
        v.channel = channel;
        v.velocity = velocity;
        v.pitch = start_pitch;
        v.target_pitch = pitch;
        v.age = self.age_counter;
        v.pitch_env = 1.0;
        v.fade = 1.0;
        v.stealing = false;
        if !was_active {
            v.svf = [Svf::default(); 2];
            v.ladder = [Ladder::default(); 2];
            v.cutoff_smooth = -1.0;
        }
        v.amp.gate_on(from_zero && !was_active);
        v.filt.gate_on(from_zero);
    }

    fn snapshot(&self) -> BlockSnap {
        let p = &self.params;
        let sr = self.sr;
        BlockSnap {
            osc: [OscSnap::read(&p.osc_a), OscSnap::read(&p.osc_b)],
            fm: p.fm.value(),
            ring: p.ring.value(),
            sub_on: p.sub_on.value(),
            sub_wave: p.sub_wave.value(),
            sub_oct: p.sub_octave.value() as f32 * 12.0,
            sub_level: p.sub_level.value(),
            noise_on: p.noise_on.value(),
            noise_level: p.noise_level.value(),
            noise_coef: onepole_coef(300.0 * 60f32.powf(p.noise_color.value()), sr).min(1.0),
            pitch_env_on: p.pitch_env_on.value(),
            pitch_env_amount: p.pitch_env_amount.value(),
            pitch_env_coef: smooth_coef(p.pitch_env_decay.value() / 4.0, sr),
            glide_coef: smooth_coef(p.glide.value() / 3.0, sr),
            bend_range: p.bend_range.value() as f32,
            vel_sens: p.vel_sens.value(),
            filter_on: p.filter_on.value(),
            filter_type: p.filter_type.value(),
            cutoff: p.cutoff.value(),
            res: p.resonance.value(),
            fdrive: p.filter_drive.value(),
            key_track: p.key_track.value(),
            fenv: p.filter_env_amount.value(),
            fvel: p.filter_vel.value(),
            accent: p.accent.value(),
            lfo: [LfoSnap::read(&p.lfo1), LfoSnap::read(&p.lfo2)],
            master: p.master.value(),
        }
    }

    /// Renders `out_l/out_r` (overwriting) for one event-free stretch. `aux` is the optional
    /// sidechain input (mono-summed by the caller).
    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32], aux: Option<&[f32]>) {
        let n = out_l.len();
        let sr = self.sr;
        let s = self.snapshot();
        let p = self.params.clone();

        // Envelope settings are block-rate.
        let ae = (p.amp_env.attack.value(), p.amp_env.decay.value(), p.amp_env.sustain.value(), p.amp_env.release.value());
        let fe = (p.filter_env.attack.value(), p.filter_env.decay.value(), p.filter_env.sustain.value(), p.filter_env.release.value());
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.amp.set(ae.0, ae.1, ae.2, ae.3, sr);
            v.filt.set(fe.0, fe.1, fe.2, fe.3, sr);
        }

        // Unison tables.
        let mut uni_ratio = [[1.0f32; MAX_UNISON]; 2];
        let mut uni_pan = [[0.0f32; MAX_UNISON]; 2];
        let mut uni_gain = [1.0f32; 2];
        for o in 0..2 {
            let os = &s.osc[o];
            let nu = os.unison;
            uni_gain[o] = 1.0 / (nu as f32).sqrt();
            for u in 0..nu {
                let x = if nu == 1 { 0.0 } else { u as f32 / (nu - 1) as f32 * 2.0 - 1.0 };
                uni_ratio[o][u] = 2f32.powf(x * os.detune / 1200.0);
                uni_pan[o][u] = (x * os.spread + os.pan).clamp(-1.0, 1.0);
            }
        }

        let gate_on = p.gate_on.value();
        let gate_beats = p.gate_div.value().beats();
        let gate_len = p.gate_length.value() as f64;
        let gate_depth = p.gate_depth.value();
        let gate_coef = smooth_coef(p.gate_smooth.value(), sr);
        let gate_steps = p.gate_steps.value().max(1) as i64;
        let swing = p.swing.value() as f64;
        let pseq_on = p.pitch_seq_on.value();
        let pseq_beats = p.pitch_seq_div.value().beats();
        let pseq_len = p.pitch_seq_len.value().max(1) as i64;
        let pseq_coef = smooth_coef(p.pitch_seq_glide.value() / 3.0, sr);
        let mut step_gate = [false; NUM_STEPS];
        let mut step_pitch = [0.0f32; NUM_STEPS];
        for i in 0..NUM_STEPS {
            step_gate[i] = p.steps[i].gate.value();
            step_pitch[i] = p.steps[i].pitch.value() as f32;
        }

        let sc_on = p.sc_on.value();
        let sc_mode = p.sc_mode.value();
        let sc_depth = p.sc_depth.value();
        let sc_beats = p.sc_div.value().beats();
        let sc_rel = p.sc_release.value().max(0.02);
        let sc_curve = p.sc_curve.value();
        let sc_hold = p.sc_hold.value() * 0.5;
        let sc_thr = util::db_to_gain(p.sc_threshold.value());
        let duck_coef = smooth_coef(0.7, sr);
        let ext_att = smooth_coef(1.0, sr);
        let ext_rel = smooth_coef(20.0 + 400.0 * sc_rel, sr);

        let drive_on = p.drive_on.value();
        let drive_type = p.drive_type.value();
        let drive_amt = p.drive_amount.value();
        let drive_tone = onepole_coef(600.0 * 33f32.powf(p.drive_tone.value()), sr).min(1.0);
        let drive_mix = p.drive_mix.value();
        let phaser_on = p.phaser_on.value();
        let phaser_beats = p.phaser_div.value().beats();
        let phaser_depth = p.phaser_depth.value();
        let phaser_fb = p.phaser_feedback.value();
        let phaser_stages = p.phaser_stages.value() as usize;
        let phaser_mix = p.phaser_mix.value();
        let delay_on = p.delay_on.value();
        let delay_target = ((p.delay_div.value().beats() * 60.0 / self.bpm) as f32 * sr)
            .min(MAX_DELAY_SECONDS * sr - 4.0);
        if self.delay_time <= 0.0 {
            self.delay_time = delay_target;
        }
        let delay_fb = p.delay_feedback.value() * 0.98;
        let delay_mix = p.delay_mix.value();
        let delay_pp = p.delay_pingpong.value();
        let delay_tone = onepole_coef(700.0 * 23f32.powf(p.delay_tone.value()), sr).min(1.0);
        let delay_hp = onepole_coef(90.0, sr);
        let reverb_on = p.reverb_on.value();
        let reverb_size = p.reverb_size.value();
        let reverb_damp = p.reverb_damp.value();
        let reverb_mix = p.reverb_mix.value();
        let reverb_hp = onepole_coef(p.reverb_lowcut.value(), sr);
        let width = p.width.value();

        let beat_inc = self.bpm / 60.0 / sr as f64;
        let host_start = self.host_beat;

        let mut amp_meter = 0.0f32;
        let mut filt_meter = 0.0f32;
        let mut pitch_meter = 0.0f32;
        let mut cutoff_meter = s.cutoff;
        let mut newest_age = 0u64;

        for i in 0..n {
            // ---- clock
            let beat = match host_start {
                Some(b) => b + i as f64 * beat_inc,
                None => self.free_beat,
            };
            self.free_beat += beat_inc;
            self.beat = beat;

            // ---- LFOs
            let mut mods = Mods::default();
            for l in 0..2 {
                let ls = &s.lfo[l];
                let phase = if ls.sync && !ls.retrig {
                    ((beat / ls.beats) as f32 + ls.phase).fract()
                } else {
                    let inc = if ls.sync {
                        (beat_inc / ls.beats) as f32
                    } else {
                        ls.hz / sr
                    };
                    self.lfo_phase[l] = (self.lfo_phase[l] + inc).fract();
                    (self.lfo_phase[l] + ls.phase).fract()
                };
                if phase < self.lfo_prev_phase[l] {
                    self.lfo_held[l] = self.rng.bipolar();
                }
                self.lfo_prev_phase[l] = phase;
                let v = lfo_value(ls.shape, phase, self.lfo_held[l]);
                self.lfo_val[l] = v;
                if ls.on {
                    let amt = if l == 0 { ls.amount + self.mod_wheel * ls.amount.signum().max(0.0) } else { ls.amount };
                    mods.add(ls.dest, v * amt);
                }
            }
            // Mod wheel: classic vibrato.
            self.vibrato_phase = (self.vibrato_phase + 5.5 / sr).fract();
            let vibrato = self.mod_wheel * 0.6 * (self.vibrato_phase * TAU).sin();

            // ---- step sequencers
            let gate_gain = if gate_on {
                let (step, frac) = swung_step(beat / gate_beats * 1.0, swing);
                let idx = step.rem_euclid(gate_steps) as usize;
                self.shared.gate_step.store(idx as i32, Ordering::Relaxed);
                let open = step_gate[idx] && frac < gate_len.max(0.02);
                let target = if open { 1.0 } else { 1.0 - gate_depth };
                self.gate_smooth += (target - self.gate_smooth) * gate_coef;
                self.gate_smooth
            } else {
                self.gate_smooth = 1.0;
                1.0
            };
            let pseq = if pseq_on {
                let (step, _) = swung_step(beat / pseq_beats, swing);
                let idx = step.rem_euclid(pseq_len) as usize;
                self.shared.pseq_step.store(idx as i32, Ordering::Relaxed);
                self.pseq_smooth += (step_pitch[idx] - self.pseq_smooth) * pseq_coef;
                self.pseq_smooth
            } else {
                self.pseq_smooth = 0.0;
                0.0
            };

            // ---- voices
            let mut l_sum = 0.0f32;
            let mut r_sum = 0.0f32;
            let bend = self.pitch_bend * s.bend_range;
            let global_pitch = bend + pseq + mods.pitch + vibrato;
            for v in self.voices.iter_mut() {
                if !v.active {
                    continue;
                }
                v.pitch += (v.target_pitch - v.pitch) * s.glide_coef;
                v.pitch_env -= v.pitch_env * s.pitch_env_coef;
                let penv = if s.pitch_env_on { v.pitch_env * s.pitch_env_amount } else { 0.0 };
                let note_pitch = v.pitch + global_pitch + penv;
                let amp = v.amp.next();
                let fenv = v.filt.next();

                let vel = 1.0 - s.vel_sens + s.vel_sens * v.velocity;
                let accented = v.velocity > 0.8 && s.accent > 0.0;
                let accent_boost = if accented { s.accent } else { 0.0 };

                let mut vl = 0.0f32;
                let mut vr = 0.0f32;
                let mut a_center = 0.0f32;
                for o in 0..2 {
                    let os = &s.osc[o];
                    if !os.on {
                        continue;
                    }
                    let extra = if o == 1 { mods.pitch_b } else { 0.0 };
                    let base_hz = 440.0 * 2f32.powf((note_pitch + os.pitch + extra - 69.0) / 12.0);
                    let pw = (os.pw + mods.pw).clamp(0.03, 0.97);
                    let shp = (os.shape + mods.shape).clamp(0.0, 1.0);
                    let fm = (s.fm + mods.fm).clamp(0.0, 1.0);
                    let wave_param = if os.wave == Wave::Fold { shp.max(pw - 0.5) } else { pw };
                    for u in 0..os.unison {
                        let dt = (base_hz * uni_ratio[o][u] / sr).min(0.49);
                        let phases = if o == 0 { &mut v.phase_a } else { &mut v.phase_b };
                        let mut ph = phases[u];
                        if o == 1 && fm > 0.0 {
                            ph = (ph + fm * 1.5 * a_center + 4.0).fract();
                        }
                        let mut x = wave_sample(os.wave, ph, dt, wave_param);
                        if o == 0 && u == 0 {
                            a_center = x;
                        }
                        if os.wave != Wave::Fold {
                            x = shape(x, shp);
                        }
                        if o == 1 && s.ring > 0.0 {
                            x *= 1.0 - s.ring + s.ring * a_center * 1.4;
                        }
                        phases[u] = (phases[u] + dt).fract();
                        let pan = uni_pan[o][u];
                        let g = os.level * uni_gain[o];
                        vl += x * g * (0.5 - pan * 0.5).sqrt() * std::f32::consts::SQRT_2;
                        vr += x * g * (0.5 + pan * 0.5).sqrt() * std::f32::consts::SQRT_2;
                    }
                }
                if s.sub_on {
                    let hz = 440.0 * 2f32.powf((note_pitch + s.sub_oct - 69.0) / 12.0);
                    let dt = (hz / sr).min(0.49);
                    let x = match s.sub_wave {
                        SubWave::Sine => (v.phase_sub * TAU).sin(),
                        SubWave::Triangle => wave_sample(Wave::Triangle, v.phase_sub, dt, 0.5),
                        SubWave::Square => wave_sample(Wave::Square, v.phase_sub, dt, 0.5),
                    };
                    v.phase_sub = (v.phase_sub + dt).fract();
                    vl += x * s.sub_level;
                    vr += x * s.sub_level;
                }
                if s.noise_on {
                    let w = self.rng.bipolar();
                    v.noise_lp += (w - v.noise_lp) * s.noise_coef;
                    vl += v.noise_lp * s.noise_level;
                    vr += v.noise_lp * s.noise_level;
                }

                // ---- filter
                if s.filter_on {
                    let oct = (s.fenv * (1.0 + accent_boost)) * fenv * 7.0
                        + s.key_track * (v.pitch - 60.0) / 12.0
                        + s.fvel * (v.velocity - 0.5) * 4.0
                        + mods.cutoff;
                    let target = (s.cutoff * 2f32.powf(oct)).clamp(20.0, sr * 0.45);
                    if v.cutoff_smooth < 0.0 {
                        v.cutoff_smooth = target;
                    }
                    v.cutoff_smooth += (target - v.cutoff_smooth) * 0.02;
                    let fc = v.cutoff_smooth;
                    let g = (PI * fc / sr).tan();
                    let res = (s.res + mods.res + accent_boost * 0.25).clamp(0.0, 1.0);
                    let drive = 1.0 + s.fdrive * 6.0;
                    let mut io = [vl, vr];
                    for ch in 0..2 {
                        let x = io[ch];
                        io[ch] = match s.filter_type {
                            FilterType::Lp24 => v.ladder[ch].process(x, g, res * 0.97, drive, false),
                            FilterType::Acid => v.ladder[ch].process(x, g, res, drive * 1.5, true),
                            t => {
                                let k = 2.0 - 1.96 * res;
                                let xin = if s.fdrive > 0.0 { fast_tanh(x * drive) } else { x };
                                let o = v.svf[ch].process(xin, g, k);
                                match t {
                                    FilterType::Lp12 => o.lp,
                                    FilterType::Hp12 => o.hp,
                                    FilterType::Bp12 => o.bp * (1.0 + res),
                                    _ => o.lp + o.hp,
                                }
                            }
                        };
                    }
                    vl = io[0];
                    vr = io[1];
                    if v.age >= newest_age {
                        cutoff_meter = fc;
                    }
                }

                let gain = amp * vel * (1.0 + accent_boost * 0.3) * v.fade;
                l_sum += vl * gain;
                r_sum += vr * gain;

                if v.age >= newest_age {
                    newest_age = v.age;
                    amp_meter = amp;
                    filt_meter = fenv;
                    pitch_meter = v.pitch_env;
                }
                if !v.amp.is_active() {
                    v.active = false;
                }
            }

            let vol = (1.0 + mods.volume).clamp(0.0, 2.0);
            let pan = mods.pan.clamp(-1.0, 1.0);
            let mut l = l_sum * 0.35 * vol * gate_gain * (1.0 - pan).min(1.0);
            let mut r = r_sum * 0.35 * vol * gate_gain * (1.0 + pan).min(1.0);

            // ---- drive
            if drive_on {
                let amt = (drive_amt + mods.drive).clamp(0.0, 1.0);
                let g = 1.0 + amt * 24.0;
                let mut o = [l, r];
                let crush_rate = 1.0 + amt * 30.0;
                self.crush_count += 1.0;
                let crush_tick = self.crush_count >= crush_rate;
                if crush_tick {
                    self.crush_count -= crush_rate;
                }
                for ch in 0..2 {
                    let x = o[ch];
                    let y = match drive_type {
                        DriveType::Soft => fast_tanh(x * g) / fast_tanh(g).max(0.3).min(1.0) * 0.7,
                        DriveType::Hard => (x * g).clamp(-0.8, 0.8),
                        DriveType::Fold => (x * g * 0.6).sin() * 0.8,
                        DriveType::Crush => {
                            if crush_tick {
                                let steps = 2f32.powf(12.0 - amt * 10.0);
                                self.crush_hold[ch] = (x * steps).round() / steps;
                            }
                            self.crush_hold[ch]
                        }
                        DriveType::Rectify => {
                            let y = fast_tanh(x * g * 0.5);
                            (y + amt * (y.abs() - y)) * 0.8
                        }
                        DriveType::Clip808 => {
                            // Asymmetric tube-ish clipper: fat, buzzy rage 808s.
                            let y = x * g + 0.2 * amt;
                            (fast_tanh(y) - fast_tanh(0.2 * amt)) * 0.8
                        }
                    };
                    let toned = self.drive_tone[ch].lp(y, drive_tone);
                    o[ch] = x + (toned - x) * drive_mix;
                }
                self.drive_meter = self.drive_meter * 0.999 + (o[0].abs() - l.abs()).abs() * 0.001 * g;
                l = o[0];
                r = o[1];
            } else {
                self.drive_meter *= 0.999;
            }

            // ---- phaser
            if phaser_on {
                let ph = ((beat / phaser_beats) as f32).fract();
                let lfo = [(ph * TAU).sin(), ((ph + 0.25) * TAU).sin()];
                let o = self.phaser.process([l, r], lfo, phaser_depth, phaser_fb, phaser_stages, phaser_mix, sr);
                l = o[0];
                r = o[1];
            }

            // ---- delay
            if delay_on || self.delay_meter > 1e-4 {
                self.delay_time += (delay_target - self.delay_time) * 0.0005;
                let dl = self.delay[0].read(self.delay_time);
                let dr = self.delay[1].read(self.delay_time);
                let input = if delay_on { [l, r] } else { [0.0, 0.0] };
                let fbl = self.delay_hp[0].hp(self.delay_lp[0].lp(dl, delay_tone), delay_hp);
                let fbr = self.delay_hp[1].hp(self.delay_lp[1].lp(dr, delay_tone), delay_hp);
                if delay_pp {
                    self.delay[0].write((input[0] + input[1]) * 0.5 + fbr * delay_fb);
                    self.delay[1].write(fbl * delay_fb);
                } else {
                    self.delay[0].write(input[0] + fbl * delay_fb);
                    self.delay[1].write(input[1] + fbr * delay_fb);
                }
                let wet = if delay_on { delay_mix } else { 0.0 };
                l += dl * wet;
                r += dr * wet;
                self.delay_meter = self.delay_meter * 0.9995 + (dl.abs() + dr.abs()) * 0.0005;
            }

            // ---- reverb
            if reverb_on {
                let il = self.reverb_hp[0].hp(l, reverb_hp);
                let ir = self.reverb_hp[1].hp(r, reverb_hp);
                let (wl, wr) = self.reverb.process(il, ir, reverb_size, reverb_damp);
                l = l * (1.0 - reverb_mix * 0.5) + wl * reverb_mix;
                r = r * (1.0 - reverb_mix * 0.5) + wr * reverb_mix;
                self.reverb_meter = self.reverb_meter * 0.9995 + (wl.abs() + wr.abs()) * 0.0005;
            } else {
                self.reverb_meter *= 0.9995;
            }

            // ---- width
            let mid = (l + r) * 0.5;
            let side = (l - r) * 0.5 * width;
            l = mid + side;
            r = mid - side;

            // ---- sidechain ducking
            let duck_target = if sc_on {
                let mut g = 1.0f32;
                if matches!(sc_mode, SidechainMode::Internal | SidechainMode::Both) {
                    let ph = (beat / sc_beats).rem_euclid(1.0) as f32;
                    let d = if ph < sc_hold {
                        1.0
                    } else {
                        let t = (ph - sc_hold) / sc_rel;
                        if t < 1.0 { (1.0 - t).powf(sc_curve) } else { 0.0 }
                    };
                    g = g.min(1.0 - sc_depth * d);
                }
                if matches!(sc_mode, SidechainMode::External | SidechainMode::Both) {
                    let x = aux.map(|a| a[i].abs()).unwrap_or(0.0);
                    let c = if x > self.ext_env { ext_att } else { ext_rel };
                    self.ext_env += (x - self.ext_env) * c;
                    let over = (self.ext_env / sc_thr).min(4.0);
                    let d = if over > 1.0 { ((over - 1.0) / 1.5).min(1.0) } else { 0.0 };
                    g = g.min(1.0 - sc_depth * d);
                }
                g
            } else {
                1.0
            };
            self.duck_smooth += (duck_target - self.duck_smooth) * duck_coef;
            l *= self.duck_smooth;
            r *= self.duck_smooth;

            l *= s.master;
            r *= s.master;
            // Safety: never let a runaway patch blow the speakers.
            l = l.clamp(-4.0, 4.0);
            r = r.clamp(-4.0, 4.0);
            if !l.is_finite() || !r.is_finite() {
                l = 0.0;
                r = 0.0;
                self.reset_filters();
            }
            out_l[i] = l;
            out_r[i] = r;

            self.peak[0] = (self.peak[0] * 0.9997).max(l.abs());
            self.peak[1] = (self.peak[1] * 0.9997).max(r.abs());
            self.scope_decim += 1;
            if self.scope_decim >= 2 {
                self.scope_decim = 0;
                let pos = self.shared.scope_pos.load(Ordering::Relaxed);
                self.shared.scope[pos].store((l + r) * 0.5, Ordering::Relaxed);
                self.shared.scope_pos.store((pos + 1) % SCOPE_LEN, Ordering::Relaxed);
            }
        }

        if let Some(b) = self.host_beat.as_mut() {
            *b += n as f64 * beat_inc;
        }

        // ---- publish to GUI
        let sh = &self.shared;
        sh.beat.store(self.beat as f32, Ordering::Relaxed);
        sh.gate_level.store(self.gate_smooth, Ordering::Relaxed);
        sh.duck.store(self.duck_smooth, Ordering::Relaxed);
        sh.ext_level.store(self.ext_env, Ordering::Relaxed);
        sh.voices.store(self.voices.iter().filter(|v| v.active).count() as u32, Ordering::Relaxed);
        sh.amp_env.store(amp_meter, Ordering::Relaxed);
        sh.filt_env.store(filt_meter, Ordering::Relaxed);
        sh.pitch_env.store(pitch_meter, Ordering::Relaxed);
        sh.cutoff_hz.store(cutoff_meter, Ordering::Relaxed);
        for l in 0..2 {
            sh.lfo[l].store(self.lfo_val[l], Ordering::Relaxed);
            sh.lfo_phase[l].store(self.lfo_prev_phase[l], Ordering::Relaxed);
        }
        sh.peak[0].store(self.peak[0], Ordering::Relaxed);
        sh.peak[1].store(self.peak[1], Ordering::Relaxed);
        sh.drive_level.store(self.drive_meter, Ordering::Relaxed);
        sh.delay_level.store(self.delay_meter, Ordering::Relaxed);
        sh.reverb_level.store(self.reverb_meter, Ordering::Relaxed);
    }

    fn reset_filters(&mut self) {
        for v in self.voices.iter_mut() {
            v.svf = [Svf::default(); 2];
            v.ladder = [Ladder::default(); 2];
        }
        self.phaser.clear();
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_patch_makes_finite_sound() {
        let params = Arc::new(StampedeParams::default());
        let shared = Arc::new(Shared::default());
        let mut e = Engine::new(params, shared.clone(), 48_000.0);
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        let mut peak = 0.0f32;
        e.set_transport(Some(128.0), true, Some(0.0));
        e.note_on(48, 0.9, None, 0);
        for _ in 0..(48_000 / 2 / 64) {
            e.render(&mut l, &mut r, None);
            for x in l.iter().chain(r.iter()) {
                assert!(x.is_finite());
                peak = peak.max(x.abs());
            }
        }
        assert!(peak > 0.01, "no output, peak {peak}");
        assert!(shared.note_held(48));
        e.note_off(48, None);
        assert!(!shared.note_held(48));
        // a wildcard key from a CLAP host must not index past the note bitmap
        shared.set_note(255, true);
        assert!(!shared.note_held(255));
    }
}
