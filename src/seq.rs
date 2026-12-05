//! Sequencer runtime: trigger lanes (percussion, vocal) that fire hits with probability,
//! ratchets, microtiming, swing and humanisation, and continuous modulation lanes.

use crate::dsp::{hash_unit, swung_step};
use crate::patterns::*;

/// A hit to play now.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub vel: f32,
    pub accent: bool,
    /// Absolute step number.
    pub k: i64,
    /// Index into the pattern.
    pub idx: usize,
    pub step: Step,
    /// 0 for the main hit, 1.. for ratchet repeats.
    pub sub: u8,
}

/// Per-lane playback settings read once per block.
#[derive(Clone, Copy)]
pub struct TrigSettings {
    pub shape: LaneShape,
    pub swing: f64,
    pub humanize: f32,
    /// Extra per-pass velocity variation and ghost notes on empty steps (0..1).
    pub variation: f32,
    pub seed: u32,
    pub generation: u32,
}

#[derive(Clone, Copy)]
struct Scheduled {
    k: i64,
    at: f64,
    idx: usize,
    step: Step,
    ghost: bool,
}

pub struct TrigLane {
    id: LaneId,
    next_k: i64,
    last_pos: f64,
    sched: Option<Scheduled>,
    pending: [(f64, Hit); 4],
    n_pending: usize,
    /// Index of the step that last played (for the GUI).
    pub cur_idx: usize,
}

impl TrigLane {
    pub fn new(id: LaneId) -> Self {
        Self { id, next_k: 0, last_pos: f64::NEG_INFINITY, sched: None, pending: [(0.0, dummy_hit()); 4], n_pending: 0, cur_idx: 0 }
    }

    pub fn reset(&mut self) {
        self.last_pos = f64::NEG_INFINITY;
        self.sched = None;
        self.n_pending = 0;
    }

    /// Advances the lane to `pos` (in steps of this lane) and calls `fire` for every hit due.
    pub fn advance(&mut self, pos: f64, lane: &Lane, set: &TrigSettings, ev: &EvolveSnap, mut fire: impl FnMut(Hit)) {
        if pos < self.last_pos - 1e-6 || pos - self.last_pos > 4.0 {
            // Jumped (loop, seek, transport start): resume from the next step boundary.
            self.next_k = (pos - 0.02).ceil() as i64;
            self.sched = None;
            self.n_pending = 0;
        }
        self.last_pos = pos;

        // Ratchet repeats.
        let mut i = 0;
        while i < self.n_pending {
            if self.pending[i].0 <= pos {
                fire(self.pending[i].1);
                self.pending[i] = self.pending[self.n_pending - 1];
                self.n_pending -= 1;
            } else {
                i += 1;
            }
        }

        for _ in 0..8 {
            if self.sched.is_none() {
                let k = self.next_k;
                let (idx, step) = evolved_step(lane, &set.shape, ev, self.id, k, set.generation);
                let h = |c: u32| hash_unit(set.seed ^ 0x7177, self.id.key(), k as u32, c);
                let sw = if k.rem_euclid(2) == 1 { set.swing.clamp(0.0, 0.75) * 0.5 } else { 0.0 };
                let human = (h(1) as f64 - 0.5) * set.humanize as f64 * 0.3;
                let ghost = !step.on && set.variation > 0.0 && h(2) < set.variation * 0.12;
                self.sched = Some(Scheduled { k, at: k as f64 + sw + step.micro as f64 + human, idx, step, ghost });
            }
            let s = self.sched.unwrap();
            if s.at > pos {
                break;
            }
            self.cur_idx = s.idx;
            let h = |c: u32| hash_unit(set.seed ^ 0x7177, self.id.key(), s.k as u32, c);
            let plays = (s.step.on && passes(s.step.prob, set.seed, self.id, s.k)) || s.ghost;
            if plays {
                let mut vel = if s.ghost { 0.3 } else { s.step.level };
                vel *= 1.0 + (h(3) - 0.5) * (set.humanize * 0.3 + set.variation * 0.5);
                let vel = vel.clamp(0.05, 1.0);
                let hit = Hit { vel, accent: s.step.accent && !s.ghost, k: s.k, idx: s.idx, step: s.step, sub: 0 };
                fire(hit);
                let r = s.step.ratchet.clamp(1, 4);
                for j in 1..r {
                    if self.n_pending < self.pending.len() {
                        let at = s.at + j as f64 / r as f64;
                        self.pending[self.n_pending] = (at, Hit { vel: vel * (1.0 - 0.12 * j as f32), sub: j, ..hit });
                        self.n_pending += 1;
                    }
                }
            }
            self.next_k += 1;
            self.sched = None;
        }
    }
}

fn dummy_hit() -> Hit {
    Hit { vel: 0.0, accent: false, k: 0, idx: 0, step: Step::default(), sub: 0 }
}

/// A continuous modulation lane: steps become a (smoothed) control signal 0..1.
pub struct ModLane {
    id: LaneId,
    cur_k: i64,
    step: Step,
    idx: usize,
    play: bool,
    pub value: f32,
    pub cur_idx: usize,
}

impl ModLane {
    pub fn new(id: LaneId) -> Self {
        Self { id, cur_k: i64::MIN, step: Step::default(), idx: 0, play: false, value: 0.0, cur_idx: 0 }
    }

    /// Returns (value 0..1, accent fired on this sample).
    #[allow(clippy::too_many_arguments)]
    pub fn tick(&mut self, pos: f64, lane: &Lane, set: &TrigSettings, ev: &EvolveSnap, smooth: f32, slide_coef: f32) -> (f32, bool) {
        let (k, frac) = swung_step(pos, set.swing);
        let mut accent = false;
        if k != self.cur_k {
            self.cur_k = k;
            let (idx, step) = evolved_step(lane, &set.shape, ev, self.id, k, set.generation);
            self.idx = idx;
            self.cur_idx = idx;
            self.step = step;
            self.play = step.on && passes(step.prob, set.seed, self.id, k);
            accent = self.play && step.accent;
        }
        let s = &self.step;
        let target = if self.play {
            let r = s.ratchet.clamp(1, 4) as f64;
            let local = (frac * r).fract();
            let start = (s.micro.max(0.0) as f64).min(0.9);
            let open = local >= start && local < start + (s.len as f64).max(0.05);
            if open {
                (s.level + if s.accent { 0.25 } else { 0.0 }).min(1.0)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let c = if s.slide { slide_coef } else { smooth };
        self.value += (target - self.value) * c;
        (self.value, accent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xparams::LaneMode;

    fn settings(len: usize) -> TrigSettings {
        TrigSettings {
            shape: LaneShape { len, mode: LaneMode::Pattern, hits: 4, rotation: 0, random: 0.0 },
            swing: 0.0,
            humanize: 0.0,
            variation: 0.0,
            seed: 1,
            generation: 0,
        }
    }

    #[test]
    fn fires_each_hit_once_in_order() {
        let lane = Lane::from_str("x...x...x...x...", 0.8);
        let set = settings(16);
        let mut t = TrigLane::new(LaneId::Perc(0));
        let mut hits = Vec::new();
        let mut pos = 0.0;
        while pos < 32.0 {
            t.advance(pos, &lane, &set, &EvolveSnap::OFF, |h| hits.push((h.k, pos)));
            pos += 0.01;
        }
        let ks: Vec<i64> = hits.iter().map(|h| h.0).collect();
        assert_eq!(ks, vec![0, 4, 8, 12, 16, 20, 24, 28]);
        for (k, at) in hits {
            assert!((at - k as f64).abs() < 0.011, "hit {k} late at {at}");
        }
    }

    #[test]
    fn ratchets_and_microtiming() {
        let mut lane = Lane::from_str("x.......", 0.8);
        lane.steps[0].ratchet = 3;
        lane.steps[4] = Step { on: true, micro: -0.25, ..Default::default() };
        let set = settings(8);
        let mut t = TrigLane::new(LaneId::Perc(1));
        let mut hits = Vec::new();
        let mut pos = 0.0;
        while pos < 8.0 {
            t.advance(pos, &lane, &set, &EvolveSnap::OFF, |h| hits.push((h.k, h.sub, pos)));
            pos += 0.005;
        }
        assert_eq!(hits.iter().filter(|h| h.0 == 0).count(), 3, "{hits:?}");
        let early = hits.iter().find(|h| h.0 == 4).unwrap();
        assert!((early.2 - 3.75).abs() < 0.01, "early hit at {}", early.2);
    }

    #[test]
    fn probability_is_reproducible() {
        let mut lane = Lane::from_str("xxxxxxxxxxxxxxxx", 0.8);
        for s in lane.steps.iter_mut() {
            s.prob = 0.5;
        }
        let set = settings(16);
        let run = || {
            let mut t = TrigLane::new(LaneId::Perc(2));
            let mut ks = Vec::new();
            let mut pos = 0.0;
            while pos < 64.0 {
                t.advance(pos, &lane, &set, &EvolveSnap::OFF, |h| ks.push(h.k));
                pos += 0.05;
            }
            ks
        };
        let a = run();
        assert_eq!(a, run());
        assert!(a.len() > 16 && a.len() < 48, "{} of 64 played", a.len());
    }

    #[test]
    fn mod_lane_follows_levels() {
        let lane = Lane::from_levels("9-0-");
        let set = settings(4);
        let mut m = ModLane::new(LaneId::Mod(0));
        let mut v_on = 0.0;
        let mut v_off: f32 = 1.0;
        let mut pos = 0.0;
        while pos < 4.0 {
            let (v, _) = m.tick(pos, &lane, &set, &EvolveSnap::OFF, 0.2, 0.01);
            if pos > 0.5 && pos < 0.9 {
                v_on = v;
            }
            if pos > 1.5 && pos < 1.9 {
                v_off = v_off.min(v);
            }
            pos += 0.001;
        }
        assert!(v_on > 0.95, "{v_on}");
        assert!(v_off < 0.05, "{v_off}");
    }
}
