//! Texture engines: granular (grains read from a recording of the live signal) and spectral
//! freeze (STFT capture and resynthesis of a spectrum). Both preallocate everything.

use crate::dsp::*;
use crate::xparams::{FreezeParams, GrainDirection, GranularParams};
use std::f32::consts::{PI, TAU};

// ================================================================ granular

const MAX_GRAINS: usize = 48;
const BUF_SECONDS: f32 = 4.0;

#[derive(Clone, Copy)]
pub struct GrainSnap {
    pub on: bool,
    size: f32,
    density: f32,
    position: f32,
    pos_random: f32,
    pitch: f32,
    pitch_random: f32,
    direction: GrainDirection,
    spread: f32,
    freeze: bool,
    feedback: f32,
    texture: f32,
    mix: f32,
    sync: bool,
}

impl GrainSnap {
    pub fn read(p: &GranularParams) -> Self {
        Self {
            on: p.on.value(),
            size: p.size.value(),
            density: p.density.value(),
            position: p.position.value(),
            pos_random: p.pos_random.value(),
            pitch: p.pitch.value(),
            pitch_random: p.pitch_random.value(),
            direction: p.direction.value(),
            spread: p.spread.value(),
            freeze: p.freeze.value(),
            feedback: p.feedback.value(),
            texture: p.texture.value(),
            mix: p.mix.value(),
            sync: p.sync.value(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Grain {
    live: bool,
    pos: f32,
    inc: f32,
    age: f32,
    len: f32,
    gl: f32,
    gr: f32,
}

pub struct Granular {
    sr: f32,
    buf: [Vec<f32>; 2],
    write: usize,
    grains: [Grain; MAX_GRAINS],
    next: f32,
    last_grid: i64,
    rng: Rng,
    fb: [f32; 2],
    pub active: f32,
}

impl Granular {
    pub fn new(sr: f32) -> Self {
        let n = (sr * BUF_SECONDS) as usize;
        Self {
            sr,
            buf: [vec![0.0; n], vec![0.0; n]],
            write: 0,
            grains: [Grain::default(); MAX_GRAINS],
            next: 0.0,
            last_grid: i64::MIN,
            rng: Rng::new(0x6A41),
            fb: [0.0; 2],
            active: 0.0,
        }
    }

    pub fn clear(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        for g in self.grains.iter_mut() {
            g.live = false;
        }
    }

    #[inline]
    fn read(buf: &[f32], pos: f32) -> f32 {
        let n = buf.len();
        let p = pos.rem_euclid(n as f32);
        let i = p as usize;
        let f = p - i as f32;
        let a = buf[i % n];
        let b = buf[(i + 1) % n];
        a + (b - a) * f
    }

    fn spawn(&mut self, s: &GrainSnap, pos_mod: f32) {
        let Some(slot) = self.grains.iter().position(|g| !g.live) else { return };
        let sr = self.sr;
        let n = self.buf[0].len() as f32;
        let len = (s.size * 0.001 * sr * (1.0 + (self.rng.unit() - 0.5) * s.texture * 0.6)).max(32.0);
        let back = ((s.position + pos_mod * 3000.0).clamp(0.0, 3000.0) * 0.001 * sr)
            + self.rng.unit() * s.pos_random * 1.5 * sr
            + len;
        let pitch = s.pitch + self.rng.bipolar() * s.pitch_random;
        let mut inc = semis_to_ratio(pitch);
        let reverse = match s.direction {
            GrainDirection::Forward => false,
            GrainDirection::Reverse => true,
            GrainDirection::Random => self.rng.unit() < 0.5,
        };
        if reverse {
            inc = -inc;
        }
        // Forward grains faster than 1x must start far enough back not to overtake the write head.
        let back = back + if inc > 1.0 { len * (inc - 1.0) } else { 0.0 };
        let pan = self.rng.bipolar() * s.spread;
        let (gl, gr) = pan_gains(pan);
        self.grains[slot] = Grain {
            live: true,
            pos: (self.write as f32 - back.min(n - 2.0)).rem_euclid(n),
            inc,
            age: 0.0,
            len,
            gl,
            gr,
        };
    }

    /// `density_mod` is in octaves, `pos_mod` 0..1 of the position range.
    pub fn process(&mut self, s: &GrainSnap, x: [f32; 2], beat: f64, density_mod: f32, pos_mod: f32, mix_mod: f32) -> [f32; 2] {
        let sr = self.sr;
        if !s.freeze {
            let n = self.buf[0].len();
            for ch in 0..2 {
                self.buf[ch][self.write] = x[ch] + self.fb[ch] * s.feedback * 0.9;
            }
            self.write = (self.write + 1) % n;
        }
        let density = (s.density * 2f32.powf(density_mod * 3.0)).clamp(0.2, 400.0);
        if s.sync {
            // Tempo-locked: grains on a 1/16 x density/16 grid.
            let per_beat = (density / 4.0).round().max(1.0) as f64;
            let g = (beat * per_beat).floor() as i64;
            if g != self.last_grid {
                self.last_grid = g;
                self.spawn(s, pos_mod);
            }
        } else {
            self.next -= density / sr;
            if self.next <= 0.0 {
                self.next += 1.0 + (self.rng.unit() - 0.5) * s.texture;
                self.spawn(s, pos_mod);
            }
        }
        let mut wet = [0.0f32; 2];
        let mut live = 0;
        // Texture: 0 = smooth Hann grains, 1 = harder edged (Tukey) grains.
        let edge = 0.5 - 0.42 * s.texture;
        for g in self.grains.iter_mut() {
            if !g.live {
                continue;
            }
            live += 1;
            let t = g.age / g.len;
            let w = if t < edge {
                0.5 - 0.5 * (PI * t / edge).cos()
            } else if t > 1.0 - edge {
                0.5 - 0.5 * (PI * (1.0 - t) / edge).cos()
            } else {
                1.0
            };
            let l = Self::read(&self.buf[0], g.pos);
            let r = Self::read(&self.buf[1], g.pos);
            let m = (l + r) * 0.5;
            wet[0] += (m + (l - r) * 0.5) * w * g.gl;
            wet[1] += (m - (l - r) * 0.5) * w * g.gr;
            g.pos += g.inc;
            g.age += 1.0;
            if g.age >= g.len {
                g.live = false;
            }
        }
        let norm = 1.0 / (1.0 + (density * s.size * 0.001).max(1.0).sqrt() * 0.7);
        wet[0] *= norm;
        wet[1] *= norm;
        self.fb = [fast_tanh(wet[0]), fast_tanh(wet[1])];
        self.active = self.active * 0.999 + live as f32 / MAX_GRAINS as f32 * 0.001;
        let mix = (s.mix + mix_mod).clamp(0.0, 1.0);
        [x[0] + (wet[0] - x[0]) * mix, x[1] + (wet[1] - x[1]) * mix]
    }
}

// ================================================================ spectral freeze

pub const FFT_N: usize = 2048;
const HOP: usize = FFT_N / 4;
const BINS: usize = FFT_N / 2 + 1;
const HISTORY: usize = 24;

#[derive(Clone, Copy)]
pub struct FreezeSnap {
    pub on: bool,
    pub freeze: bool,
    position: f32,
    focus: f32,
    focus_width: f32,
    decay: f32,
    shift: f32,
    blur: f32,
    feedback: f32,
    texture: f32,
    mix: f32,
}

impl FreezeSnap {
    pub fn read(p: &FreezeParams) -> Self {
        Self {
            on: p.on.value(),
            freeze: p.freeze.value(),
            position: p.position.value(),
            focus: p.focus.value(),
            focus_width: p.focus_width.value(),
            decay: p.decay.value(),
            shift: p.shift.value(),
            blur: p.blur.value(),
            feedback: p.feedback.value(),
            texture: p.texture.value(),
            mix: p.mix.value(),
        }
    }
}

/// Short-time Fourier freeze. While Freeze is off, the effect still runs as a spectral smear /
/// shifter on the live sound; when Freeze switches on, the spectrum at "Position" (how far back
/// in the recent history) is captured and resynthesised with drifting phases forever (or fading
/// with Freeze Decay), optionally pitch-shifted, blurred, focused and fed with new input.
pub struct SpectralFreeze {
    sr: f32,
    fft: Fft,
    window: Vec<f32>,
    inbuf: [Vec<f32>; 2],
    outbuf: [Vec<f32>; 2],
    in_pos: usize,
    out_pos: usize,
    hop_count: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    history: [Vec<f32>; 2],
    hist_pos: usize,
    frozen: [Vec<f32>; 2],
    live_mag: [Vec<f32>; 2],
    phase: [Vec<f32>; 2],
    an_phase: [Vec<f32>; 2],
    work: Vec<f32>,
    was_frozen: bool,
    rng: Rng,
    pub level: f32,
}

impl SpectralFreeze {
    pub fn new(sr: f32) -> Self {
        let window = (0..FFT_N).map(|i| 0.5 - 0.5 * (TAU * i as f32 / FFT_N as f32).cos()).collect();
        let v = |n: usize| vec![0.0f32; n];
        Self {
            sr,
            fft: Fft::new(FFT_N),
            window,
            inbuf: [v(FFT_N), v(FFT_N)],
            outbuf: [v(FFT_N), v(FFT_N)],
            in_pos: 0,
            out_pos: 0,
            hop_count: 0,
            re: v(FFT_N),
            im: v(FFT_N),
            history: [v(BINS * HISTORY), v(BINS * HISTORY)],
            hist_pos: 0,
            frozen: [v(BINS), v(BINS)],
            live_mag: [v(BINS), v(BINS)],
            phase: [v(BINS), v(BINS)],
            an_phase: [v(BINS), v(BINS)],
            work: v(BINS),
            was_frozen: false,
            rng: Rng::new(0xF4EE),
            level: 0.0,
        }
    }

    pub fn clear(&mut self) {
        for c in 0..2 {
            self.inbuf[c].fill(0.0);
            self.outbuf[c].fill(0.0);
            self.history[c].fill(0.0);
            self.frozen[c].fill(0.0);
        }
    }

    fn hop(&mut self, s: &FreezeSnap, shift_mod: f32) {
        let sr = self.sr;
        // Window gain for Hann analysis + synthesis at 75% overlap is 1.5.
        let norm = 1.0 / (FFT_N as f32 * 1.5);
        let freeze_now = s.freeze;
        let ratio = semis_to_ratio(s.shift + shift_mod * 12.0);
        let decay = if s.decay <= 0.0 { 1.0 } else { 1.0 - s.decay * s.decay * 0.2 };
        let focus_bin = s.focus / sr * FFT_N as f32;
        let width_oct = 0.3 + s.focus_width * 8.0;
        // Live and unshifted: keep the analysed phases, so the sound passes through intact.
        let use_analysis = !freeze_now && (ratio - 1.0).abs() < 1e-3;
        for ch in 0..2 {
            // Analysis
            for i in 0..FFT_N {
                let idx = (self.in_pos + i) % FFT_N;
                self.re[i] = self.inbuf[ch][idx] * self.window[i];
                self.im[i] = 0.0;
            }
            self.fft.run(&mut self.re, &mut self.im, false);
            for k in 0..BINS {
                let m = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt();
                self.an_phase[ch][k] = self.im[k].atan2(self.re[k]);
                // Temporal blur smears the live spectrum.
                let prev = self.live_mag[ch][k];
                self.live_mag[ch][k] = prev + (m - prev) * (1.0 - s.blur * 0.92);
                self.history[ch][self.hist_pos * BINS + k] = m;
            }
            // Capture on the rising edge of Freeze.
            if freeze_now && !self.was_frozen {
                let back = (s.position * (HISTORY - 1) as f32) as usize;
                let h = (self.hist_pos + HISTORY - back) % HISTORY;
                for k in 0..BINS {
                    self.frozen[ch][k] = self.history[ch][h * BINS + k];
                }
            }
            if freeze_now {
                for k in 0..BINS {
                    self.frozen[ch][k] = self.frozen[ch][k] * decay + self.live_mag[ch][k] * s.feedback * 0.1;
                }
            }
            let src: &Vec<f32> = if freeze_now { &self.frozen[ch] } else { &self.live_mag[ch] };
            // Frequency blur + pitch shift (bin remap) + focus window, into `work`.
            self.work.fill(0.0);
            for k in 1..BINS {
                let m = if s.blur > 0.0 {
                    let a = src[k - 1];
                    let b = src[k];
                    let c = if k + 1 < BINS { src[k + 1] } else { b };
                    b + (a + c - 2.0 * b) * s.blur * 0.33
                } else {
                    src[k]
                };
                let t = (k as f32 * ratio) as usize;
                if t < BINS {
                    let oct = ((k as f32 + 0.5) / focus_bin.max(1.0)).log2();
                    let w = (-(oct * oct) / (2.0 * width_oct * width_oct)).exp();
                    self.work[t] += m * w;
                }
            }
            // Resynthesis with running phases (+ texture randomisation).
            for k in 0..BINS {
                let expected = TAU * k as f32 * HOP as f32 / FFT_N as f32;
                let jitter = self.rng.bipolar() * s.texture * PI;
                let base = if use_analysis { self.an_phase[ch][k] } else { self.phase[ch][k] + expected };
                let ph = (base + jitter).rem_euclid(TAU);
                self.phase[ch][k] = ph;
                let m = self.work[k];
                self.re[k] = m * ph.cos();
                self.im[k] = m * ph.sin();
                if k > 0 && k < FFT_N / 2 {
                    self.re[FFT_N - k] = self.re[k];
                    self.im[FFT_N - k] = -self.im[k];
                }
            }
            self.fft.run(&mut self.re, &mut self.im, true);
            for i in 0..FFT_N {
                let idx = (self.out_pos + i) % FFT_N;
                let v = if i < FFT_N - HOP { self.outbuf[ch][idx] } else { 0.0 };
                self.outbuf[ch][idx] = v + self.re[i] * self.window[i] * norm;
            }
        }
        self.hist_pos = (self.hist_pos + 1) % HISTORY;
        self.was_frozen = freeze_now;
    }

    pub fn process(&mut self, s: &FreezeSnap, x: [f32; 2], shift_mod: f32, mix_mod: f32) -> [f32; 2] {
        for ch in 0..2 {
            self.inbuf[ch][self.in_pos] = x[ch];
        }
        self.in_pos = (self.in_pos + 1) % FFT_N;
        let wet = [self.outbuf[0][self.out_pos], self.outbuf[1][self.out_pos]];
        self.outbuf[0][self.out_pos] = 0.0;
        self.outbuf[1][self.out_pos] = 0.0;
        self.out_pos = (self.out_pos + 1) % FFT_N;
        self.hop_count += 1;
        if self.hop_count >= HOP {
            self.hop_count = 0;
            // out_pos now points at the oldest slot: the new frame overlaps from here.
            self.hop(s, shift_mod);
        }
        let wet = [wet[0].clamp(-4.0, 4.0), wet[1].clamp(-4.0, 4.0)];
        self.level = self.level * 0.999 + (wet[0].abs() + wet[1].abs()) * 0.0005;
        let mix = (s.mix + mix_mod).clamp(0.0, 1.0);
        [x[0] + (wet[0] - x[0]) * mix, x[1] + (wet[1] - x[1]) * mix]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeze_sustains_after_input_stops() {
        let sr = 48_000.0;
        let mut s = FreezeSnap::read(&FreezeParams::default());
        s.mix = 1.0;
        s.blur = 0.0;
        s.texture = 0.0;
        s.focus_width = 1.0;
        let mut f = SpectralFreeze::new(sr);
        let mut tail = 0.0f32;
        for n in 0..96_000 {
            let input = if n < 24_000 { (TAU * 440.0 * n as f32 / sr).sin() * 0.5 } else { 0.0 };
            s.freeze = n >= 20_000;
            let y = f.process(&s, [input, input], 0.0, 0.0);
            assert!(y[0].is_finite());
            if n > 60_000 {
                tail = tail.max(y[0].abs());
            }
        }
        assert!(tail > 0.05, "frozen sound should keep going, got {tail}");
    }

    #[test]
    fn unfrozen_passes_sound_through() {
        let sr = 48_000.0;
        let mut s = FreezeSnap::read(&FreezeParams::default());
        s.mix = 1.0;
        s.blur = 0.0;
        s.texture = 0.0;
        s.focus_width = 1.0;
        let mut f = SpectralFreeze::new(sr);
        let mut e = 0.0f32;
        for n in 0..48_000 {
            let input = (TAU * 440.0 * n as f32 / sr).sin() * 0.5;
            let y = f.process(&s, [input, input], 0.0, 0.0);
            if n > 12_000 {
                e += y[0] * y[0];
            }
        }
        let rms = (e / 36_000.0).sqrt();
        assert!(rms > 0.15 && rms < 0.7, "rms {rms}");
    }

    #[test]
    fn granular_makes_sound_and_frozen_buffer_holds() {
        let sr = 48_000.0;
        let mut s = GrainSnap::read(&GranularParams::default());
        s.mix = 1.0;
        let mut g = Granular::new(sr);
        let mut late = 0.0f32;
        for n in 0..96_000 {
            let input = if n < 30_000 { (TAU * 220.0 * n as f32 / sr).sin() * 0.5 } else { 0.0 };
            s.freeze = n >= 29_000;
            let y = g.process(&s, [input, input], n as f64 / 24_000.0, 0.0, 0.0, 0.0);
            assert!(y[0].is_finite() && y[1].is_finite());
            if n > 60_000 {
                late = late.max(y[0].abs());
            }
        }
        assert!(late > 0.02, "frozen grains should keep sounding: {late}");
    }
}
