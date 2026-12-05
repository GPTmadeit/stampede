//! The modulation bus: every modulator (LFOs, sequencer lanes, accent engine, matrix, motion
//! recordings) adds into one array indexed by destination, and each engine reads its slots.
//! Values are in "knob units" (-1..1 is a full sweep); each consumer applies its own scale.

use crate::params::LfoDest;
use crate::xparams::{ModDest, N_DEST, N_SOURCE};
use nih_plug::prelude::Enum;

#[derive(Clone, Copy)]
pub struct ModBus(pub [f32; N_DEST]);

impl Default for ModBus {
    fn default() -> Self {
        Self([0.0; N_DEST])
    }
}

impl ModBus {
    #[inline]
    pub fn add(&mut self, d: ModDest, v: f32) {
        if d != ModDest::None {
            self.0[d.to_index()] += v;
        }
    }
    #[inline]
    pub fn get(&self, d: ModDest) -> f32 {
        self.0[d.to_index()]
    }
}

/// The original LFO destinations map onto the bus with their original scaling.
pub fn lfo_dest(d: LfoDest) -> ModDest {
    match d {
        LfoDest::Cutoff => ModDest::Cutoff,
        LfoDest::Pitch => ModDest::Pitch,
        LfoDest::OscBPitch => ModDest::OscBPitch,
        LfoDest::PulseWidth => ModDest::PulseWidth,
        LfoDest::Shape => ModDest::Shape,
        LfoDest::Fm => ModDest::Fm,
        LfoDest::Resonance => ModDest::Resonance,
        LfoDest::Volume => ModDest::Volume,
        LfoDest::Pan => ModDest::Pan,
        LfoDest::Drive => ModDest::Drive,
    }
}

/// Current value of every modulation source, refreshed each sample by the engine.
#[derive(Clone, Copy)]
pub struct Sources(pub [f32; N_SOURCE]);

impl Default for Sources {
    fn default() -> Self {
        Self([0.0; N_SOURCE])
    }
}
