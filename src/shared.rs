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
        }
    }
}

impl Shared {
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
