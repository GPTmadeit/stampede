//! Step data for the sequencers (modulation lanes, percussion lanes, vocal sequencer) and the
//! motion recordings. This is stored as persistent plugin state rather than as host parameters:
//! 11 lanes x 32 steps x 9 settings would be thousands of automation targets. Lane-level settings
//! (length, rate, mode, euclid, depth...) are normal automatable parameters.
//!
//! Everything random here is a pure function of (seed, lane, step, cycle/generation), so an
//! evolving pattern plays back identically every time the song passes the same bar.

use crate::dsp::hash_unit;
use crate::xparams::{LaneMode, MOD_LANES, MOTION_SLOTS, PERC_LANES};
use serde::{Deserialize, Serialize};

pub const MAX_STEPS: usize = 32;
/// Generations of history replayed when evolving. The pull back toward the original pattern
/// makes older history irrelevant, and it bounds the work done at each step.
const EVOLVE_WINDOW: u32 = 24;
pub const MOTION_POINTS: usize = 256;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Step {
    pub on: bool,
    /// Velocity for trigger lanes, modulation value for mod lanes (0..1).
    pub level: f32,
    /// Chance the step plays (0..1).
    pub prob: f32,
    /// Gate length as a fraction of the step.
    pub len: f32,
    /// Hits inside the step (1..4).
    pub ratchet: u8,
    pub accent: bool,
    /// Timing offset in steps (-0.5..0.5); negative = early.
    pub micro: f32,
    /// Glide into this step's value (mod lanes) / legato (vocal).
    pub slide: bool,
    /// Locked steps are left alone by Random mode and by evolution.
    pub lock: bool,
}

impl Default for Step {
    fn default() -> Self {
        Self { on: false, level: 0.8, prob: 1.0, len: 0.5, ratchet: 1, accent: false, micro: 0.0, slide: false, lock: false }
    }
}

impl Step {
    fn hit(level: f32) -> Self {
        Self { on: true, level, ..Default::default() }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct VoxStep {
    /// Vowel position 0..4 (A E I O U).
    pub vowel: f32,
    /// Semitones from the root.
    pub pitch: i8,
    /// Formant shift -1..1 (= +-12 st).
    pub formant: f32,
    pub breath: f32,
    pub rough: f32,
}

impl Default for VoxStep {
    fn default() -> Self {
        Self { vowel: 0.0, pitch: 0, formant: 0.0, breath: 0.15, rough: 0.1 }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Lane {
    pub steps: [Step; MAX_STEPS],
}

impl Default for Lane {
    fn default() -> Self {
        Self { steps: [Step::default(); MAX_STEPS] }
    }
}

impl Lane {
    /// `x` = hit, `X` = accented hit, `r` = ratchet x2, `3` = ratchet x3, anything else = rest.
    pub fn from_str(pattern: &str, level: f32) -> Self {
        let mut l = Self::default();
        for (i, c) in pattern.chars().take(MAX_STEPS).enumerate() {
            let s = &mut l.steps[i];
            match c {
                'x' => *s = Step::hit(level),
                'X' => *s = Step { accent: true, ..Step::hit(1.0) },
                'r' => *s = Step { ratchet: 2, ..Step::hit(level) },
                '3' => *s = Step { ratchet: 3, ..Step::hit(level * 0.9) },
                'o' => *s = Step { prob: 0.5, ..Step::hit(level * 0.8) },
                _ => {}
            }
        }
        l
    }

    /// Mod lane from values 0..9 (`-` = off).
    pub fn from_levels(pattern: &str) -> Self {
        let mut l = Self::default();
        for (i, c) in pattern.chars().take(MAX_STEPS).enumerate() {
            if let Some(d) = c.to_digit(10) {
                l.steps[i] = Step { len: 1.0, ..Step::hit(d as f32 / 9.0) };
            }
        }
        l
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Motion {
    /// 256 points over the loop, stored as 8x32 so serde can handle the arrays.
    pub curve: [[f32; 32]; 8],
    pub recorded: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self { curve: [[0.0; 32]; 8], recorded: false }
    }
}

impl Motion {
    #[inline]
    pub fn get(&self, i: usize) -> f32 {
        let i = i % MOTION_POINTS;
        self.curve[i / 32][i % 32]
    }
    #[inline]
    pub fn set(&mut self, i: usize, v: f32) {
        let i = i % MOTION_POINTS;
        self.curve[i / 32][i % 32] = v;
    }
    /// Linear interpolation at loop phase 0..1.
    pub fn at(&self, phase: f32) -> f32 {
        let x = phase.rem_euclid(1.0) * MOTION_POINTS as f32;
        let i = x.floor() as usize;
        let f = x - i as f32;
        let a = self.get(i);
        let b = self.get(i + 1);
        a + (b - a) * f
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Patterns {
    pub lanes: [Lane; MOD_LANES],
    pub perc: [Lane; PERC_LANES],
    pub vox: Lane,
    pub vox_ext: [VoxStep; MAX_STEPS],
    pub motion: [Motion; MOTION_SLOTS],
}

impl Default for Patterns {
    fn default() -> Self {
        let lanes = [
            Lane::from_levels("9-5-73-9-2-6-8-4-"),
            Lane::from_levels("0369036903690369"),
            Lane::from_levels("9-3-6-1-"),
            Lane::from_levels("7-3-9"),
        ];
        let perc = [
            Lane::from_str("X..x..x...x.x..x", 0.8),  // conga
            Lane::from_str("..x.xx..x.r.", 0.7),      // bongo, 12 steps (3 against 4)
            Lane::from_str("x.......x..x....", 0.9),  // tom
            Lane::from_str("xxXxxxXxxxXxxxXx", 0.5),  // shaker
            Lane::from_str("....X.......X...", 0.8),  // rim
            Lane::from_str("x..x.x.", 0.7),           // woodblock, 7 steps
        ];
        let mut vox_ext = [VoxStep::default(); MAX_STEPS];
        let vowels = [0.0, 3.0, 4.0, 0.0, 1.0, 3.0, 0.0, 4.0];
        let pitches = [0, 0, -5, 0, 3, 0, 7, -2];
        for (i, v) in vox_ext.iter_mut().enumerate() {
            v.vowel = vowels[i % 8];
            v.pitch = pitches[i % 8];
        }
        Self {
            lanes,
            perc,
            vox: Lane::from_str("X..x..x...X.x...", 0.8),
            vox_ext,
            motion: [Motion::default(); MOTION_SLOTS],
        }
    }
}

/// Which lane a step belongs to, for hashing and for the evolution "targets" switches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LaneId {
    Mod(usize),
    Perc(usize),
    Vox,
}

impl LaneId {
    pub fn key(self) -> u32 {
        match self {
            LaneId::Mod(i) => 100 + i as u32,
            LaneId::Perc(i) => 200 + i as u32,
            LaneId::Vox => 300,
        }
    }
}

/// Euclidean rhythm: `hits` spread as evenly as possible over `len` steps, rotated right.
pub fn euclid(hits: usize, len: usize, rotation: usize, i: usize) -> bool {
    if len == 0 || hits == 0 {
        return false;
    }
    let hits = hits.min(len);
    let j = (i + len - rotation % len) % len;
    (j * hits) % len < hits
}

/// Settings of the evolution system, read once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EvolveSnap {
    pub on: bool,
    pub amount: f32,
    pub mutation: f32,
    pub stability: f32,
    pub seed: u32,
    pub prob_var: f32,
    pub step_var: f32,
    pub vel_var: f32,
    pub ratchet_var: f32,
}

impl EvolveSnap {
    pub const OFF: EvolveSnap = EvolveSnap {
        on: false,
        amount: 0.0,
        mutation: 0.0,
        stability: 1.0,
        seed: 1,
        prob_var: 0.0,
        step_var: 0.0,
        vel_var: 0.0,
        ratchet_var: 0.0,
    };

    pub fn read(p: &crate::xparams::EvolveParams) -> Self {
        Self {
            on: p.on.value(),
            amount: p.amount.value(),
            mutation: p.mutation.value(),
            stability: p.stability.value(),
            seed: p.seed.value() as u32,
            prob_var: p.prob_var.value(),
            step_var: p.step_var.value(),
            vel_var: p.vel_var.value(),
            ratchet_var: p.ratchet_var.value(),
        }
    }
}

/// One step after evolution: replays the last `EVOLVE_WINDOW` generations of small, seeded
/// mutations starting from the original step, each generation also pulling back toward it.
pub fn evolve_step(orig: &Step, ev: &EvolveSnap, lane: LaneId, idx: usize, generation: u32) -> Step {
    if !ev.on || generation == 0 || orig.lock || ev.amount <= 0.0 {
        return *orig;
    }
    let mut s = *orig;
    let start = generation.saturating_sub(EVOLVE_WINDOW) + 1;
    let strength = ev.amount * (0.25 + 0.75 * ev.mutation);
    let lk = lane.key();
    let i = idx as u32;
    for g in start..=generation {
        let r = |k: u32| hash_unit(ev.seed, lk, i * 16 + k, g);
        // Mutations.
        if r(0) < strength * ev.step_var * 0.3 {
            s.on = !s.on;
            if s.on && s.level < 0.2 {
                s.level = 0.5 + 0.4 * r(9);
            }
        }
        if r(1) < strength * ev.step_var * 0.08 {
            s.accent = !s.accent;
        }
        s.level = (s.level + (r(2) - 0.5) * strength * ev.vel_var * 0.6).clamp(0.05, 1.0);
        s.prob = (s.prob + (r(3) - 0.5) * strength * ev.prob_var * 0.6).clamp(0.1, 1.0);
        if r(4) < strength * ev.ratchet_var * 0.2 {
            s.ratchet = if s.ratchet > 1 { 1 } else { 2 + (r(5) * 1.99) as u8 };
        }
        // Stability: snap back to the original, or drift back gradually.
        if r(6) < ev.stability * 0.35 {
            s = *orig;
        } else {
            let k = ev.stability * 0.2;
            s.level += (orig.level - s.level) * k;
            s.prob += (orig.prob - s.prob) * k;
        }
    }
    s
}

/// Random mode: each pass through the pattern re-rolls the unlocked steps around the drawn ones.
pub fn randomize_step(orig: &Step, intensity: f32, seed: u32, lane: LaneId, idx: usize, cycle: u32) -> Step {
    if orig.lock || intensity <= 0.0 {
        return *orig;
    }
    let r = |k: u32| hash_unit(seed ^ 0x5151, lane.key(), idx as u32 * 8 + k, cycle);
    let mut s = *orig;
    if r(0) < intensity {
        s.on = r(1) < 0.25 + 0.5 * (if orig.on { 1.0 } else { 0.3 });
        s.level = (orig.level * (1.0 - intensity) + r(2) * intensity).clamp(0.05, 1.0);
        if r(3) < intensity * 0.15 {
            s.ratchet = 2;
        }
    }
    s
}

/// Everything about a lane's settings that changes the effective step, read once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneShape {
    pub len: usize,
    pub mode: LaneMode,
    pub hits: usize,
    pub rotation: usize,
    pub random: f32,
}

/// The step that actually plays at absolute step `k` (pattern index = k mod len).
pub fn effective_step(lane: &Lane, shape: &LaneShape, ev: &EvolveSnap, id: LaneId, k: i64) -> (usize, Step) {
    let len = shape.len.clamp(1, MAX_STEPS);
    let idx = k.rem_euclid(len as i64) as usize;
    let cycle = k.div_euclid(len as i64).max(0) as u32;
    let mut s = lane.steps[idx];
    match shape.mode {
        LaneMode::Pattern => {}
        LaneMode::Euclid => {
            let on = euclid(shape.hits, len, shape.rotation, idx);
            if on && !s.on {
                // Euclid-generated hits use the step's level if it has one, else a sensible default.
                s = Step { on: true, level: s.level.max(0.6), ..s };
            }
            s.on = on;
        }
        LaneMode::Random => {
            s = randomize_step(&s, shape.random, ev.seed, id, idx, cycle);
        }
    }
    (idx, s)
}

/// Same as `effective_step` plus evolution at `generation`.
pub fn evolved_step(lane: &Lane, shape: &LaneShape, ev: &EvolveSnap, id: LaneId, k: i64, generation: u32) -> (usize, Step) {
    let (idx, s) = effective_step(lane, shape, ev, id, k);
    (idx, evolve_step(&s, ev, id, idx, generation))
}

/// Whether a step with probability `prob` plays on absolute step `k`.
#[inline]
pub fn passes(prob: f32, seed: u32, id: LaneId, k: i64) -> bool {
    prob >= 0.999 || hash_unit(seed ^ 0xA11CE, id.key(), k as u32, (k >> 32) as u32) < prob
}

/// GUI-only persistent extras: the undo copy for evolution "keep", pattern memory slots and the
/// preset-morph A/B snapshots.
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct GuiStore {
    pub backup: Option<Box<Patterns>>,
    pub slots: Vec<Option<Box<Patterns>>>,
    pub morph_a: Option<Snapshot>,
    pub morph_b: Option<Snapshot>,
}

/// Every parameter (normalized) plus the step data: one complete sound.
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Snapshot {
    pub name: String,
    pub values: Vec<(String, f32)>,
    pub patterns: Option<Box<Patterns>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euclid_spreads_hits() {
        let p: Vec<bool> = (0..8).map(|i| euclid(3, 8, 0, i)).collect();
        assert_eq!(p.iter().filter(|x| **x).count(), 3);
        assert!(p[0]);
        let p16: Vec<bool> = (0..16).map(|i| euclid(4, 16, 0, i)).collect();
        assert_eq!(p16, (0..16).map(|i| i % 4 == 0).collect::<Vec<_>>());
        // rotation moves the first hit
        assert!(euclid(4, 16, 1, 1));
        assert!(!euclid(4, 16, 1, 0));
    }

    #[test]
    fn evolution_is_reproducible_and_restorable() {
        let lane = Patterns::default().perc[0];
        let shape = LaneShape { len: 16, mode: LaneMode::Pattern, hits: 4, rotation: 0, random: 0.0 };
        let ev = EvolveSnap { on: true, amount: 0.8, mutation: 0.8, stability: 0.3, seed: 7, prob_var: 0.5, step_var: 0.8, vel_var: 0.5, ratchet_var: 0.5 };
        let a: Vec<Step> = (0..16).map(|k| evolved_step(&lane, &shape, &ev, LaneId::Perc(0), k, 9).1).collect();
        let b: Vec<Step> = (0..16).map(|k| evolved_step(&lane, &shape, &ev, LaneId::Perc(0), k, 9).1).collect();
        assert_eq!(a, b, "same seed + generation must give the same pattern");
        let orig: Vec<Step> = lane.steps[..16].to_vec();
        assert_ne!(a, orig, "strong evolution should change something");
        let g0: Vec<Step> = (0..16).map(|k| evolved_step(&lane, &shape, &ev, LaneId::Perc(0), k, 0).1).collect();
        assert_eq!(g0, orig, "generation 0 is the original");
        let off = EvolveSnap { on: false, ..ev };
        let x: Vec<Step> = (0..16).map(|k| evolved_step(&lane, &shape, &off, LaneId::Perc(0), k, 9).1).collect();
        assert_eq!(x, orig);
    }

    #[test]
    fn stability_limits_drift() {
        let lane = Patterns::default().perc[0];
        let shape = LaneShape { len: 16, mode: LaneMode::Pattern, hits: 4, rotation: 0, random: 0.0 };
        let base = EvolveSnap { on: true, amount: 1.0, mutation: 1.0, stability: 0.0, seed: 3, prob_var: 0.5, step_var: 1.0, vel_var: 0.0, ratchet_var: 0.0 };
        let diff = |ev: &EvolveSnap| {
            (0..16)
                .filter(|&k| evolved_step(&lane, &shape, ev, LaneId::Perc(0), k, 40).1.on != lane.steps[k as usize].on)
                .count()
        };
        let wild = diff(&base);
        let calm = diff(&EvolveSnap { stability: 1.0, ..base });
        assert!(calm < wild, "stable {calm} vs unstable {wild}");
    }

    #[test]
    fn locked_steps_never_change() {
        let mut lane = Patterns::default().perc[0];
        for s in lane.steps.iter_mut() {
            s.lock = true;
        }
        let shape = LaneShape { len: 16, mode: LaneMode::Random, hits: 4, rotation: 0, random: 1.0 };
        let ev = EvolveSnap { on: true, amount: 1.0, mutation: 1.0, stability: 0.0, seed: 3, prob_var: 1.0, step_var: 1.0, vel_var: 1.0, ratchet_var: 1.0 };
        for k in 0..64 {
            let (i, s) = evolved_step(&lane, &shape, &ev, LaneId::Perc(0), k, 12);
            assert_eq!(s, lane.steps[i]);
        }
    }

    #[test]
    fn patterns_serde_roundtrip() {
        let p = Patterns::default();
        let s = serde_json::to_string(&p).unwrap();
        let q: Patterns = serde_json::from_str(&s).unwrap();
        assert_eq!(p, q);
        // Missing fields fall back to defaults (older states).
        let partial: Patterns = serde_json::from_str("{}").unwrap();
        assert_eq!(partial, Patterns::default());
    }
}
