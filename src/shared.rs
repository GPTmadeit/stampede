//! Lock-free state the audio thread publishes for the editor's animations.

use nih_plug::prelude::AtomicF32;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};

pub const SCOPE_LEN: usize = 2048;

pub struct Shared {
    pub bpm: AtomicF32,
    pub bpm_from_host: AtomicBool,
    pub playing: AtomicBool,
    pub beat: AtomicF32,
    pub gate_step: AtomicI32,
    pub gate_level: AtomicF32,
    pub pseq_step: AtomicI32,
    pub duck: AtomicF32,
    pub ext_level: AtomicF32,
    pub voices: AtomicU32,
    pub amp_env: AtomicF32,
    pub filt_env: AtomicF32,
    pub pitch_env: AtomicF32,
    pub lfo: [AtomicF32; 2],
    pub lfo_phase: [AtomicF32; 2],
    pub cutoff_hz: AtomicF32,
    pub peak: [AtomicF32; 2],
    pub drive_level: AtomicF32,
    pub delay_level: AtomicF32,
    pub reverb_level: AtomicF32,
    pub notes: [AtomicU32; 4],
    pub note_on_count: AtomicU32,
    pub sample_rate: AtomicF32,
    pub scope: Box<[AtomicF32]>,
    pub scope_pos: AtomicUsize,

    // ---- expansion engines
    pub kick_env: AtomicF32,
    pub kick_hits: AtomicU32,
    pub kick_freq: AtomicF32,
    pub rumble_level: AtomicF32,
    pub reso_level: AtomicF32,
    pub perc_step: [AtomicI32; 6],
    pub perc_flash: [AtomicF32; 6],
    pub lane_step: [AtomicI32; 4],
    pub lane_value: [AtomicF32; 4],
    pub vox_step: AtomicI32,
    pub vox_level: AtomicF32,
    pub vox_vowel: AtomicF32,
    pub accent: AtomicF32,
    pub generation: AtomicU32,
    pub motion_phase: [AtomicF32; 2],
    pub grain_level: AtomicF32,
    pub freeze_level: AtomicF32,
    pub transient_gain: AtomicF32,
    pub fold_level: AtomicF32,
    pub metal_level: AtomicF32,
    pub sub_level: AtomicF32,
    pub mb_level: [AtomicF32; 3],
    pub motion_pan: AtomicF32,
    pub seq_running: AtomicBool,
    /// Live value of each mod-matrix slot (source x depth) for the editor.
    pub matrix_value: [AtomicF32; 8],
    /// Bumped by the editor whenever it edits the step data, so the audio thread re-reads it.
    pub pattern_rev: AtomicU32,
    /// Decoded percussion samples (see `samples.rs`).
    pub samples: std::sync::Arc<crate::samples::SampleBank>,
    /// Sample playhead per perc lane (0..1, negative when not playing) for the editor.
    pub perc_sample_pos: [AtomicF32; 6],
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            bpm: AtomicF32::new(140.0),
            bpm_from_host: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            beat: AtomicF32::new(0.0),
            gate_step: AtomicI32::new(0),
            gate_level: AtomicF32::new(1.0),
            pseq_step: AtomicI32::new(0),
            duck: AtomicF32::new(1.0),
            ext_level: AtomicF32::new(0.0),
            voices: AtomicU32::new(0),
            amp_env: AtomicF32::new(0.0),
            filt_env: AtomicF32::new(0.0),
            pitch_env: AtomicF32::new(0.0),
            lfo: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            lfo_phase: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            cutoff_hz: AtomicF32::new(1000.0),
            peak: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            drive_level: AtomicF32::new(0.0),
            delay_level: AtomicF32::new(0.0),
            reverb_level: AtomicF32::new(0.0),
            notes: Default::default(),
            note_on_count: AtomicU32::new(0),
            sample_rate: AtomicF32::new(48_000.0),
            scope: (0..SCOPE_LEN).map(|_| AtomicF32::new(0.0)).collect(),
            scope_pos: AtomicUsize::new(0),
            kick_env: AtomicF32::new(0.0),
            kick_hits: AtomicU32::new(0),
            kick_freq: AtomicF32::new(50.0),
            rumble_level: AtomicF32::new(0.0),
            reso_level: AtomicF32::new(0.0),
            perc_step: Default::default(),
            perc_flash: Default::default(),
            lane_step: Default::default(),
            lane_value: Default::default(),
            vox_step: AtomicI32::new(0),
            vox_level: AtomicF32::new(0.0),
            vox_vowel: AtomicF32::new(0.0),
            accent: AtomicF32::new(0.0),
            generation: AtomicU32::new(0),
            motion_phase: Default::default(),
            grain_level: AtomicF32::new(0.0),
            freeze_level: AtomicF32::new(0.0),
            transient_gain: AtomicF32::new(0.0),
            fold_level: AtomicF32::new(0.0),
            metal_level: AtomicF32::new(0.0),
            sub_level: AtomicF32::new(0.0),
            mb_level: Default::default(),
            motion_pan: AtomicF32::new(0.0),
            seq_running: AtomicBool::new(false),
            matrix_value: Default::default(),
            pattern_rev: AtomicU32::new(0),
            samples: Default::default(),
            perc_sample_pos: std::array::from_fn(|_| AtomicF32::new(-1.0)),
        }
    }
}

impl Shared {
    /// Tells the audio thread the step data changed.
    pub fn patterns_changed(&self) {
        self.pattern_rev.fetch_add(1, Ordering::Release);
    }
    pub fn set_note(&self, note: u8, on: bool) {
        if note > 127 {
            return;
        }
        let word = &self.notes[(note / 32) as usize];
        let bit = 1u32 << (note % 32);
        if on {
            word.fetch_or(bit, Ordering::Relaxed);
        } else {
            word.fetch_and(!bit, Ordering::Relaxed);
        }
    }
    pub fn note_held(&self, note: u8) -> bool {
        note <= 127
            && self.notes[(note / 32) as usize].load(Ordering::Relaxed) & (1 << (note % 32)) != 0
    }
    pub fn clear_notes(&self) {
        for w in &self.notes {
            w.store(0, Ordering::Relaxed);
        }
    }
    /// Copies the most recent `out.len()` scope samples, oldest first.
    pub fn read_scope(&self, out: &mut [f32]) {
        let end = self.scope_pos.load(Ordering::Relaxed);
        let n = out.len().min(SCOPE_LEN);
        for (i, o) in out.iter_mut().take(n).enumerate() {
            let idx = (end + SCOPE_LEN - n + i) % SCOPE_LEN;
            *o = self.scope[idx].load(Ordering::Relaxed);
        }
    }
}
