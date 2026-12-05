//! Factory presets. Each preset starts from the default patch and overrides parameters by their
//! stable IDs, so adding parameters later never breaks old presets.

use crate::params::*;
use crate::patterns::{Lane, Patterns};
use crate::xparams::*;
use nih_plug::prelude::Enum;

pub struct Preset {
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub values: Vec<(String, f32)>,
    /// Step data for the sequencers; `None` = the default patterns.
    pub patterns: Option<Patterns>,
}

pub const CATEGORIES: &[&str] = &[
    "Groove",
    "Hardgroove",
    "Tribal",
    "Kick & Rumble",
    "Percussion",
    "Vocal / Ritual",
    "Textures",
    "Rage / New School",
    "Utility",
    "User",
];

struct B {
    v: Vec<(String, f32)>,
    pats: Option<Patterns>,
}

impl B {
    fn new() -> Self {
        Self { v: Vec::new(), pats: None }
    }
    /// Edits the step data (starting from the defaults).
    fn pat(mut self, f: impl FnOnce(&mut Patterns)) -> Self {
        let mut p = self.pats.unwrap_or_default();
        f(&mut p);
        self.pats = Some(p);
        self
    }
    fn synth_off(self) -> Self {
        self.on("mx_synon", false)
    }
    fn kick(self, ch: KickCharacter, amt: f32, trig: KickTrigger) -> Self {
        self.on("k_on", true).e("k_char", ch).f("k_charamt", amt).e("k_trig", trig)
    }
    fn perc_lane(self, n: usize, inst: PercInstrument, len: i32, tune: f32, level: f32) -> Self {
        self.on(&format!("pon_{n}"), true)
            .e(&format!("pinst_{n}"), inst)
            .f(&format!("plen_{n}"), len as f32)
            .f(&format!("ptune_{n}"), tune)
            .f(&format!("plvl_{n}"), level)
    }
    fn lane(self, n: usize, dest: ModDest, depth: f32, len: i32, div: Division) -> Self {
        self.on(&format!("lon_{n}"), true)
            .e(&format!("ldest_{n}"), dest)
            .f(&format!("ldepth_{n}"), depth)
            .f(&format!("llen_{n}"), len as f32)
            .e(&format!("ldiv_{n}"), div)
    }
    fn matrix(self, n: usize, src: ModSource, dest: ModDest, amt: f32) -> Self {
        self.e(&format!("msrc_{n}"), src).e(&format!("mdest_{n}"), dest).f(&format!("mamt_{n}"), amt)
    }
    fn f(mut self, id: &str, x: f32) -> Self {
        self.v.push((id.to_string(), x));
        self
    }
    fn on(self, id: &str, on: bool) -> Self {
        self.f(id, if on { 1.0 } else { 0.0 })
    }
    fn e<E: Enum>(self, id: &str, x: E) -> Self {
        let i = x.to_index() as f32;
        self.f(id, i)
    }
    fn amp(self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.f("ae_a", a).f("ae_d", d).f("ae_s", s).f("ae_r", r)
    }
    fn fenv(self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.f("fe_a", a).f("fe_d", d).f("fe_s", s).f("fe_r", r)
    }
    fn osc(self, p: &str, wave: Wave, level: f32) -> Self {
        self.on(&format!("{p}_on"), true).e(&format!("{p}_wave"), wave).f(&format!("{p}_level"), level)
    }
    fn uni(self, p: &str, voices: i32, detune: f32, spread: f32) -> Self {
        self.f(&format!("{p}_uni"), voices as f32)
            .f(&format!("{p}_detune"), detune)
            .f(&format!("{p}_spread"), spread)
    }
    fn filter(self, t: FilterType, cutoff: f32, res: f32, env: f32) -> Self {
        self.on("fon", true).e("ftype", t).f("cutoff", cutoff).f("res", res).f("fenv", env)
    }
    /// `x` = open step, anything else = closed. Also sets the pattern length.
    fn gate(mut self, div: Division, pattern: &str, length: f32) -> Self {
        let steps: Vec<bool> = pattern.chars().map(|c| c == 'x').collect();
        self = self.on("gon", true).e("gdiv", div).f("glen", length).f("gsteps", steps.len() as f32);
        for (i, on) in steps.iter().enumerate() {
            self = self.on(&format!("gate_{}", i + 1), *on);
        }
        self
    }
    fn pseq(mut self, div: Division, notes: &[i32]) -> Self {
        self = self.on("pseqon", true).e("pseqdiv", div).f("pseqlen", notes.len() as f32);
        for (i, n) in notes.iter().enumerate() {
            self = self.f(&format!("pitch_{}", i + 1), *n as f32);
        }
        self
    }
    fn sc(self, depth: f32, release: f32, curve: f32) -> Self {
        self.on("scon", true).f("scdepth", depth).f("screl", release).f("sccurve", curve)
    }
    fn delay(self, div: Division, fb: f32, mix: f32, tone: f32) -> Self {
        self.on("dlyon", true).e("dlydiv", div).f("dlyfb", fb).f("dlymix", mix).f("dlytone", tone)
    }
    fn reverb(self, size: f32, damp: f32, mix: f32) -> Self {
        self.on("rvbon", true).f("rvbsize", size).f("rvbdamp", damp).f("rvbmix", mix)
    }
    fn drive(self, t: DriveType, amt: f32, tone: f32) -> Self {
        self.on("drvon", true).e("drvtype", t).f("drvamt", amt).f("drvtone", tone)
    }
    fn lfo(self, n: u8, dest: LfoDest, shape: LfoShape, div: Division, amt: f32) -> Self {
        let p = format!("l{n}");
        self.on(&format!("{p}_on"), true)
            .e(&format!("{p}_dest"), dest)
            .e(&format!("{p}_shape"), shape)
            .on(&format!("{p}_sync"), true)
            .e(&format!("{p}_div"), div)
            .f(&format!("{p}_amt"), amt)
    }
    fn mono(self, mode: VoiceMode, glide_ms: f32) -> Self {
        self.e("vmode", mode).f("glide", glide_ms)
    }
    fn done(self, name: &'static str, category: &'static str, description: &'static str) -> Preset {
        Preset { name, category, description, values: self.v, patterns: self.pats }
    }
}

pub fn factory() -> Vec<Preset> {
    use Division::*;
    use DriveType as D;
    use FilterType as F;
    let mut v = vec![B::new().done("Init", "Utility", "Plain saw through an open low-pass. Start from scratch.")];

    // ------------------------------------------------------------ Groove
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.7)
            .on("subon", true).f("sublvl", 0.8)
            .filter(F::Lp24, 380.0, 0.35, 0.45)
            .fenv(0.5, 140.0, 0.0, 80.0)
            .amp(1.0, 180.0, 0.3, 70.0)
            .mono(VoiceMode::Mono, 0.0)
            .drive(D::Soft, 0.2, 0.6)
            .sc(0.6, 0.45, 2.0)
            .done("Rolling Groove Bass", "Groove", "Offbeat rolling bass, ducked to the kick. Play short 1/16 notes."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.7).uni("oa", 3, 12.0, 0.6)
            .osc("ob", Wave::Square, 0.35).f("ob_oct", 1.0)
            .e("chord", ChordType::Minor7)
            .filter(F::Lp12, 900.0, 0.3, 0.6)
            .fenv(0.5, 160.0, 0.0, 120.0)
            .amp(1.0, 260.0, 0.0, 180.0)
            .delay(D8D, 0.5, 0.3, 0.35)
            .reverb(0.5, 0.5, 0.18)
            .done("Hypno Stab", "Groove", "Short minor-7 stab with dotted-eighth echoes: one note = a whole chord."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.6).uni("oa", 2, 8.0, 0.5)
            .osc("ob", Wave::Saw, 0.5).f("ob_fine", 12.0)
            .e("chord", ChordType::DubMinor)
            .filter(F::Lp24, 600.0, 0.2, 0.5)
            .fenv(2.0, 300.0, 0.1, 200.0)
            .amp(2.0, 400.0, 0.0, 250.0)
            .lfo(1, LfoDest::Cutoff, LfoShape::Sine, Bar2, 0.3)
            .delay(D4D, 0.62, 0.35, 0.25)
            .reverb(0.85, 0.6, 0.25)
            .sc(0.5, 0.5, 2.0)
            .done("Dub Chord Groove", "Groove", "Dark dub chord into a long filtered delay, breathing every two bars."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Square, 0.8).f("oa_pw", 0.35)
            .filter(F::Lp24, 800.0, 0.45, 0.55)
            .fenv(0.5, 90.0, 0.0, 60.0)
            .amp(1.0, 130.0, 0.0, 60.0)
            .pseq(D16, &[0, 0, 12, 0, 7, 0, 0, 10, 0, 0, 12, 0, 3, 0, 7, 0])
            .gate(D16, "xx.xx.xxx.xx.x.x", 0.55)
            .delay(D16D, 0.35, 0.2, 0.4)
            .done("Groove Pluck Loop", "Groove", "Hold one key: the pitch sequencer and gate play a hypnotic loop in time."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Sine, 0.7)
            .osc("ob", Wave::Square, 0.35).f("ob_oct", 1.0).f("ob_pw", 0.3)
            .filter(F::Lp12, 2500.0, 0.1, 0.2)
            .amp(1.0, 150.0, 0.2, 80.0)
            .gate(D16, "x.xx.x.xx.x.x.xx", 0.5)
            .f("swing", 0.25)
            .done("Bouncy Organ", "Groove", "Swung, gated organ stab with lots of bounce."),
    );

    // ------------------------------------------------------------ Hardgroove
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.8).uni("oa", 5, 18.0, 0.7)
            .e("chord", ChordType::Minor)
            .filter(F::Lp24, 1400.0, 0.25, 0.5)
            .fenv(0.5, 110.0, 0.0, 90.0)
            .amp(0.5, 160.0, 0.0, 90.0)
            .drive(D::Hard, 0.35, 0.6)
            .reverb(0.45, 0.5, 0.15)
            .done("Hardgroove Stab", "Hardgroove", "Punchy distorted minor stab for 140+ BPM loops."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Sine, 0.8)
            .on("subon", true).f("sublvl", 0.5)
            .on("noiseon", true).f("noiselvl", 0.15).f("noisecol", 0.2)
            .filter(F::Lp24, 180.0, 0.3, 0.0)
            .amp(5.0, 300.0, 1.0, 400.0)
            .drive(D::Soft, 0.5, 0.4)
            .reverb(0.92, 0.7, 0.55).f("rvblow", 40.0)
            .sc(0.95, 0.7, 1.5).f("schold", 0.05)
            .done("Rumble Engine", "Hardgroove", "Hold a low note (C1/D1) for a pumping kick rumble locked to the beat."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.8)
            .filter(F::Acid, 450.0, 0.82, 0.7)
            .fenv(0.5, 180.0, 0.0, 80.0)
            .f("accent", 0.7)
            .amp(1.0, 200.0, 0.7, 40.0)
            .mono(VoiceMode::Legato, 60.0)
            .drive(D::Soft, 0.3, 0.7)
            .delay(D8D, 0.35, 0.2, 0.5)
            .done("Acid Groove 303", "Hardgroove", "Squelchy acid line: overlap notes to slide, high velocity = accent."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Square, 0.6)
            .osc("ob", Wave::Saw, 0.5).f("ob_oct", 1.0).uni("ob", 3, 10.0, 0.6)
            .filter(F::Lp24, 2200.0, 0.4, 0.2)
            .amp(1.0, 300.0, 0.6, 100.0)
            .drive(D::Fold, 0.45, 0.6)
            .on("phson", true).e("phsdiv", Bar2)
            .gate(D16, "xx.xx.x.xx.xx.x.", 0.6)
            .sc(0.5, 0.45, 2.0)
            .done("Distorted Loop Lead", "Hardgroove", "Folded, phased lead chopped into a 16-step groove."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Metal, 0.7)
            .osc("ob", Wave::Metal, 0.4).f("ob_semi", 5.0)
            .filter(F::Hp12, 300.0, 0.2, 0.0)
            .amp(0.0, 90.0, 0.0, 90.0)
            .on("penvon", true).f("penvamt", 12.0).f("penvdec", 20.0)
            .delay(D16D, 0.4, 0.3, 0.6)
            .reverb(0.4, 0.4, 0.2)
            .done("Metal Ping", "Hardgroove", "Short inharmonic metal hit, great for top-loop percussion."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.8).uni("oa", 7, 30.0, 0.9)
            .filter(F::Lp24, 3000.0, 0.2, 0.2)
            .amp(2.0, 400.0, 0.8, 200.0)
            .lfo(1, LfoDest::Cutoff, LfoShape::Triangle, Bar4, 0.35)
            .gate(D16, "x.x.x.x.x.x.x.x.", 0.7)
            .sc(0.7, 0.5, 2.0)
            .reverb(0.6, 0.5, 0.2)
            .done("Peak Time Saw", "Hardgroove", "Wide gated supersaw that pumps with the groove."),
    );

    // ------------------------------------------------------------ Tribal
    v.push(
        B::new()
            .osc("oa", Wave::Sine, 0.9)
            .on("noiseon", true).f("noiselvl", 0.05)
            .filter(F::Lp12, 4000.0, 0.0, 0.0)
            .amp(0.0, 260.0, 0.0, 200.0)
            .on("penvon", true).f("penvamt", 24.0).f("penvdec", 70.0)
            .drive(D::Soft, 0.15, 0.7)
            .reverb(0.4, 0.5, 0.15)
            .done("Tribal Tom", "Tribal", "Pitched tom. Play C2-C3 for a full tom set."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Triangle, 0.8)
            .on("noiseon", true).f("noiselvl", 0.25).f("noisecol", 0.8)
            .filter(F::Lp12, 2600.0, 0.2, 0.3)
            .fenv(0.0, 40.0, 0.0, 40.0)
            .amp(0.0, 110.0, 0.0, 80.0)
            .on("penvon", true).f("penvamt", 14.0).f("penvdec", 25.0)
            .reverb(0.3, 0.5, 0.1)
            .done("Bongo Slap", "Tribal", "Tight bongo / conga slap with a noisy skin."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Sine, 0.8)
            .osc("ob", Wave::Fold, 0.35).f("ob_oct", 1.0).f("ob_shape", 0.4)
            .filter(F::Lp12, 2000.0, 0.1, 0.3)
            .fenv(0.0, 60.0, 0.0, 60.0)
            .amp(0.0, 350.0, 0.0, 250.0)
            .on("penvon", true).f("penvamt", 7.0).f("penvdec", 30.0)
            .done("Log Drum", "Tribal", "Woody, hollow log drum."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Triangle, 0.7)
            .osc("ob", Wave::Metal, 0.3).f("ob_oct", 1.0)
            .filter(F::Lp24, 3000.0, 0.2, 0.3)
            .fenv(0.0, 80.0, 0.0, 80.0)
            .amp(0.0, 200.0, 0.0, 150.0)
            .on("penvon", true).f("penvamt", 5.0).f("penvdec", 12.0)
            .pseq(D16, &[0, 7, 0, 0, 12, 0, 5, 0, 0, 7, 0, 3, 0, 0, 10, 0])
            .delay(D8T, 0.5, 0.3, 0.45)
            .reverb(0.55, 0.5, 0.25)
            .done("Ritual Pluck", "Tribal", "Hold a note: a tribal melodic pattern plays itself."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Sine, 0.9)
            .on("noiseon", true).f("noiselvl", 0.08)
            .filter(F::Lp12, 3500.0, 0.0, 0.0)
            .amp(0.0, 400.0, 1.0, 120.0)
            .on("penvon", true).f("penvamt", 20.0).f("penvdec", 45.0)
            .gate(D16, "x..x..x...x.x..x", 0.35)
            .f("gsmooth", 1.0)
            .pseq(D16, &[0, 0, 0, 5, 0, 0, 7, 0, 0, 0, 12, 0, 5, 0, 0, 3])
            .f("swing", 0.3)
            .reverb(0.35, 0.5, 0.15)
            .done("Tribal Perc Loop", "Tribal", "Hold one key for a swung tribal tom rhythm in time with FL."),
    );

    // ------------------------------------------------------------ Rage / new school
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.7).uni("oa", 7, 35.0, 1.0)
            .osc("ob", Wave::Saw, 0.45).f("ob_oct", 1.0).uni("ob", 5, 25.0, 1.0)
            .filter(F::Lp12, 6000.0, 0.1, 0.0)
            .amp(2.0, 500.0, 0.85, 250.0)
            .drive(D::Soft, 0.25, 0.75)
            .reverb(0.7, 0.4, 0.3)
            .delay(D8, 0.3, 0.15, 0.6)
            .f("width", 1.3)
            .done("Rage Supersaw", "Rage / New School", "Huge, bright detuned saw stack for rage leads and chords."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Square, 0.7).uni("oa", 3, 12.0, 0.8)
            .osc("ob", Wave::Saw, 0.4).f("ob_oct", -1.0)
            .filter(F::Lp24, 2500.0, 0.3, 0.2)
            .amp(2.0, 300.0, 0.8, 200.0)
            .mono(VoiceMode::Legato, 40.0)
            .drive(D::Hard, 0.55, 0.55)
            .reverb(0.6, 0.5, 0.3)
            .done("Dark Distorted Lead", "Rage / New School", "Gritty, clipped square lead with legato glide."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Sine, 1.0)
            .on("fon", false)
            .amp(0.0, 2500.0, 0.0, 300.0)
            .on("penvon", true).f("penvamt", 12.0).f("penvdec", 30.0)
            .mono(VoiceMode::Legato, 90.0)
            .drive(D::Clip808, 0.45, 0.6).f("drvmix", 0.8)
            .done("808 Glide", "Rage / New School", "Distorted 808. Overlap notes to slide between them."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Bell, 0.7)
            .osc("ob", Wave::Sine, 0.3).f("ob_oct", 1.0)
            .filter(F::Lp12, 9000.0, 0.0, 0.0)
            .amp(0.0, 900.0, 0.3, 500.0)
            .lfo(2, LfoDest::Pitch, LfoShape::Sine, D16, 0.015)
            .delay(D8D, 0.35, 0.25, 0.55)
            .reverb(0.75, 0.4, 0.3)
            .done("Bell Lead", "Rage / New School", "Glassy FM bell for spacey new-school melodies."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.75).uni("oa", 5, 20.0, 0.9)
            .filter(F::Lp24, 5000.0, 0.15, 0.5)
            .fenv(0.0, 180.0, 0.0, 150.0)
            .amp(0.0, 300.0, 0.1, 200.0)
            .delay(D16, 0.35, 0.25, 0.6).on("dlypp", true)
            .reverb(0.6, 0.4, 0.25)
            .f("width", 1.4)
            .done("Hyper Pluck", "Rage / New School", "Wide bright pluck with ping-pong sixteenths."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.6).uni("oa", 5, 20.0, 0.8)
            .osc("ob", Wave::Triangle, 0.5).f("ob_oct", -1.0)
            .e("chord", ChordType::Minor)
            .filter(F::Lp24, 1200.0, 0.2, 0.1)
            .amp(600.0, 800.0, 1.0, 1500.0)
            .lfo(1, LfoDest::Cutoff, LfoShape::Sine, Bar4, 0.3)
            .reverb(0.95, 0.5, 0.45)
            .done("Dark Pad", "Rage / New School", "Slow, wide minor pad for dark atmospheres."),
    );


    // ------------------------------------------------------------ Kick & Rumble
    v.push(
        B::new()
            .synth_off()
            .kick(KickCharacter::Deep, 0.7, KickTrigger::Midi)
            .f("k_fund", 46.0).f("k_dec", 520.0).f("k_tail", 0.6).f("k_click", 0.2)
            .done("Deep Hypno Kick", "Kick & Rumble", "Long, round sub kick. Any key plays it at the set pitch; turn on Key Track to tune it from the keyboard."),
    );
    v.push(
        B::new()
            .synth_off()
            .kick(KickCharacter::Punchy, 0.8, KickTrigger::Midi)
            .f("k_fund", 52.0).f("k_trlvl", 0.6).f("k_click", 0.45).f("k_dec", 260.0).f("k_lvl", 0.65)
            .on("tr_on", true).f("tr_att", 0.5).f("tr_sus", -0.2)
            .done("Punchy Groove Kick", "Kick & Rumble", "Short, tight kick with the transient designer pushing the attack."),
    );
    v.push(
        B::new()
            .synth_off()
            .kick(KickCharacter::Industrial, 0.8, KickTrigger::Midi)
            .f("k_dist", 0.45).e("k_dtype", ShapeType::Fold).f("k_noiselvl", 0.25).f("k_dec", 340.0).f("k_lvl", 0.6)
            .on("mb_on", true).f("mb_dmid", 0.55).f("mb_dhigh", 0.4).f("mb_out", -5.0)
            .done("Industrial Kick", "Kick & Rumble", "Folded, noisy kick for industrial and hard techno."),
    );
    v.push(
        B::new()
            .synth_off()
            .kick(KickCharacter::Hollow, 0.7, KickTrigger::Midi)
            .f("k_bodyres", 0.5).f("k_bodytune", 7.0).f("k_dec", 300.0)
            .done("Hollow Tribal Kick", "Kick & Rumble", "Resonant, hollow kick that sits between a kick and a tom."),
    );
    v.push(
        B::new()
            .synth_off()
            .kick(KickCharacter::Deep, 0.5, KickTrigger::Internal)
            .f("k_fund", 50.0).f("k_dec", 300.0)
            .on("rb_on", true).f("rb_decay", 0.8).f("rb_drv", 0.45).f("rb_lp", 220.0).f("rb_pump", 0.85)
            .f("rb_fb", 0.35).f("rb_emph", 0.5)
            .done("Rumble Kick 4x4", "Kick & Rumble", "Four-on-the-floor kick with a pumping reverb rumble, locked to FL's tempo. Press play (or hold a key)."),
    );
    v.push(
        B::new()
            .synth_off()
            .kick(KickCharacter::Clean, 0.5, KickTrigger::Internal)
            .f("k_fund", 47.0)
            .on("rb_on", true).f("rb_decay", 0.88).f("rb_drv", 0.7).e("rb_dtype", ShapeType::Tube)
            .f("rb_lp", 300.0).f("rb_res", 0.35).f("rb_fmove", 0.4).e("rb_moddiv", Division::Bar2)
            .f("rb_volmod", 0.35).e("rb_voldiv", Division::D16).f("rb_tex", 0.4).f("rb_width", 0.5)
            .on("sh_on", true).e("sh_src", SubSource::Kick).f("sh_lvl", 0.35).e("sh_env", SubEnvMode::Trigger)
            .matrix(1, ModSource::KickEnv, ModDest::RumbleCutoff, 0.3)
            .done("Hypnotic Rumble", "Kick & Rumble", "Dirty, moving rumble with a 1/16 tremolo and sub reinforcement following the kick."),
    );

    // ------------------------------------------------------------ Percussion
    v.push(
        B::new()
            .synth_off()
            .on("pc_on", true)
            .kick(KickCharacter::Punchy, 0.4, KickTrigger::Internal)
            .f("k_lvl", 0.7)
            .f("pc_swing", 0.2).f("pc_hum", 0.2)
            .reverb(0.45, 0.5, 0.18)
            .done("Tribal Kit Groove", "Percussion", "Congas, bongos, toms, shaker and rim over a kick: a full tribal groove. Press play or hold a key."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("pc_on", true)
            .perc_lane(1, PercInstrument::Taiko, 16, 0.0, 0.9)
            .perc_lane(2, PercInstrument::FrameDrum, 12, 0.0, 0.7)
            .perc_lane(3, PercInstrument::HandDrum, 16, 2.0, 0.7)
            .perc_lane(4, PercInstrument::Shaker, 16, 0.0, 0.4)
            .on("pon_5", false)
            .on("rs_on", true).e("rs_model", ResoModel::Membrane).e("rs_trig", ResoTrigger::Perc).f("rs_lane", 1.0)
            .on("rs_keytrk", false).f("rs_freq", 95.0).f("rs_decay", 1400.0).f("rs_lvl", 0.45)
            .f("mx_percfx", 0.5)
            .reverb(0.75, 0.5, 0.3)
            .pat(|p| {
                p.perc[0] = Lane::from_str("X.......x..x....", 0.9);
                p.perc[1] = Lane::from_str("..x..x.x..x.", 0.7);
                p.perc[2] = Lane::from_str("x.xX..x.x.xx.X.x", 0.7);
                p.perc[3] = Lane::from_str("x.Xxx.Xxx.Xxx.Xx", 0.5);
            })
            .done("Ritual Drums", "Percussion", "Taiko, frame drum and hand drums; the taiko excites a ringing membrane."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("pc_on", true)
            .perc_lane(1, PercInstrument::Metal, 16, 0.0, 0.6)
            .perc_lane(2, PercInstrument::Rim, 12, 0.0, 0.7)
            .perc_lane(3, PercInstrument::Clave, 7, 0.0, 0.6)
            .perc_lane(4, PercInstrument::Impact, 16, 0.0, 0.8)
            .on("mt_on", true).f("mt_shift", 85.0).f("mt_res", 0.55).f("mt_mix", 0.45)
            .on("rs_on", true).e("rs_model", ResoModel::Plate).e("rs_trig", ResoTrigger::Perc).f("rs_lane", 4.0)
            .on("rs_keytrk", false).f("rs_freq", 320.0).f("rs_lvl", 0.35)
            .delay(D16D, 0.35, 0.2, 0.6)
            .pat(|p| {
                p.perc[0] = Lane::from_str("..x...x...x.x.x.", 0.6);
                p.perc[1] = Lane::from_str("x..x..r..x..", 0.7);
                p.perc[2] = Lane::from_str("x.x.x..", 0.7);
                p.perc[3] = Lane::from_str("X.......X.....x.", 0.9);
            })
            .done("Metal Workshop", "Percussion", "Machine percussion: frequency-shifted metal, rims and impacts ringing a steel plate."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("pc_on", true)
            .perc_lane(1, PercInstrument::Conga, 16, 0.0, 0.75).e("pmode_1", LaneMode::Euclid).f("phits_1", 7.0)
            .perc_lane(2, PercInstrument::Bongo, 12, 0.0, 0.65).e("pmode_2", LaneMode::Euclid).f("phits_2", 5.0)
            .perc_lane(3, PercInstrument::Woodblock, 7, 0.0, 0.55).e("pmode_3", LaneMode::Euclid).f("phits_3", 3.0)
            .perc_lane(4, PercInstrument::Tom, 5, -3.0, 0.7).e("pmode_4", LaneMode::Euclid).f("phits_4", 2.0)
            .on("pon_5", false)
            .kick(KickCharacter::Deep, 0.4, KickTrigger::Internal).f("k_lvl", 0.6)
            .on("ev_on", true).f("ev_amt", 0.5).e("ev_every", EvolveInterval::B2)
            .reverb(0.5, 0.5, 0.15)
            .done("Euclid Polyrhythm", "Percussion", "Euclidean 7/16, 5/12, 3/7 and 2/5 rhythms against a kick; slowly evolves every 2 bars."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("pc_on", true)
            .on("sm_on", true).f("sm_pan", 0.6).f("sm_rot", 0.4).e("sm_div", Division::Bar2)
            .f("pc_hum", 0.3).f("pc_var", 0.35)
            .matrix(1, ModSource::PercHits, ModDest::ReverbSend, 0.25)
            .reverb(0.6, 0.5, 0.2)
            .done("Moving Hands", "Percussion", "The default kit, humanised, with ghost notes and slow stereo motion."),
    );

    // ------------------------------------------------------------ Vocal / Ritual
    v.push(
        B::new()
            .synth_off()
            .on("vx_on", true).f("vx_vowel", 3.0).f("vx_char", 0.15)
            .on("von_2", true).f("vpitch_2", -12.0).f("vchoir_2", 3.0).f("vchoir_1", 2.0)
            .on("rt_on", true).e("rt_style", RitualStyle::Chant).f("rt_int", 0.7)
            .f("vatt_1", 250.0).f("vrel_1", 900.0).f("vatt_2", 300.0).f("vrel_2", 1100.0)
            .reverb(0.9, 0.5, 0.4)
            .done("Ritual Chant", "Vocal / Ritual", "Deep, layered chant on 'O' drifting through the vowels. Hold low notes (C2-C3)."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("vx_on", true).e("vx_trig", VoxTrigger::Sequencer).on("vs_on", true)
            .f("vatt_1", 3.0).f("vrel_1", 60.0).f("vx_int", 0.8)
            .lane(2, ModDest::VoxFormant, 0.4, 12, D16)
            .delay(D8D, 0.35, 0.2, 0.5)
            .reverb(0.5, 0.5, 0.2)
            .done("Vowel Pulse Groove", "Vocal / Ritual", "The vocal sequencer chants vowels on the groove while a lane moves the formants. Press play."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("vx_on", true).e("vx_trig", VoxTrigger::Sequencer).on("vs_on", true)
            .on("von_2", true).f("vpitch_2", 5.0).f("vchar_2", 0.8)
            .on("rt_on", true).e("rt_style", RitualStyle::Shout).on("rt_cr", true).f("rt_int", 0.6)
            .f("vatt_1", 2.0).f("vrel_1", 90.0).f("vatt_2", 2.0).f("vrel_2", 90.0)
            .on("pc_on", true)
            .reverb(0.6, 0.5, 0.25)
            .pat(|p| {
                p.vox = Lane::from_str("X.....x.X.....x.", 0.9);
            })
            .done("Call & Response", "Vocal / Ritual", "Two voices shout and answer each other over the tribal kit."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("vx_on", true)
            .on("rt_on", true).e("rt_style", RitualStyle::Stab).f("rt_trig", 3.0).f("rt_prob", 0.8).f("rt_int", 0.8)
            .f("vx_drv", 0.3).f("vx_vowel", 0.0)
            .on("pc_on", true)
            .delay(D8, 0.3, 0.2, 0.5)
            .done("Drum-Triggered Stabs", "Vocal / Ritual", "Every tom hit fires a short vocal stab (percussion-triggered vocal events)."),
    );
    v.push(
        B::new()
            .synth_off()
            .on("vx_on", true).f("vx_breath", 0.5).f("vx_unv", 0.3)
            .on("rt_on", true).e("rt_style", RitualStyle::Breath).f("rt_int", 0.7).f("rt_poly", 0.5)
            .f("vatt_1", 400.0).f("vrel_1", 1500.0)
            .on("gr_on", true).f("gr_mix", 0.5).f("gr_size", 180.0).f("gr_spread", 0.9)
            .reverb(0.85, 0.6, 0.35)
            .done("Breath Spirits", "Vocal / Ritual", "Airy breath textures smeared by the granular engine. Hold chords."),
    );

    // ------------------------------------------------------------ Textures
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.6).uni("oa", 5, 20.0, 0.8)
            .e("chord", ChordType::Minor9)
            .filter(F::Lp24, 1600.0, 0.2, 0.0)
            .amp(300.0, 800.0, 1.0, 1200.0)
            .on("gr_on", true).f("gr_mix", 0.6).f("gr_size", 140.0).f("gr_dens", 30.0).f("gr_posrnd", 0.6)
            .f("gr_pitchrnd", 0.15).f("gr_fb", 0.3)
            .reverb(0.85, 0.5, 0.35)
            .done("Granular Haze", "Textures", "Pad dissolved into a cloud of grains. Hold chords and let it smear."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Metal, 1.0)
            .osc("ob", Wave::Bell, 0.6).f("ob_semi", 7.0)
            .filter(F::Hp12, 250.0, 0.2, 0.0)
            .amp(0.0, 600.0, 0.0, 600.0)
            .on("sf_on", true).f("sf_mix", 0.6).f("sf_blur", 0.4).f("sf_tex", 0.4)
            .on("mt_on", true).e("mt_target", InsertTarget::Synth).f("mt_shift", -60.0).f("mt_mix", 0.4)
            .reverb(0.8, 0.4, 0.3)
            .done("Frozen Metal", "Textures", "Metal hits into the spectral freeze. Hit a note, then switch FREEZE on to hold its spectrum."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.7)
            .osc("ob", Wave::Square, 0.4).f("ob_oct", -1.0)
            .filter(F::Lp24, 1800.0, 0.35, 0.3)
            .amp(1.0, 300.0, 0.7, 120.0)
            .mono(VoiceMode::Legato, 30.0)
            .on("wf_on", true).f("wf_fold", 0.55).f("wf_harm", 0.5).f("wf_fb", 0.2).f("wf_out", -5.0)
            .on("mb_on", true).f("mb_dlow", 0.1).f("mb_dmid", 0.5).f("mb_out", -4.0)
            .lane(1, ModDest::FoldAmount, 0.5, 16, D16)
            .done("Folded Industrial Lead", "Textures", "Wavefolded lead whose fold depth is sequenced by lane 1, through multiband drive."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.7)
            .filter(F::Acid, 500.0, 0.6, 0.4)
            .fenv(0.5, 150.0, 0.0, 80.0)
            .amp(1.0, 200.0, 0.6, 60.0)
            .mono(VoiceMode::Mono, 0.0)
            .lane(1, ModDest::Cutoff, 0.6, 16, D16)
            .lane(3, ModDest::Drive, 0.4, 7, D16)
            .lane(4, ModDest::DelaySend, 0.5, 5, D8)
            .drive(D::Soft, 0.25, 0.6)
            .delay(D8D, 0.4, 0.0, 0.5)
            .on("ev_on", true).f("ev_amt", 0.55).e("ev_every", EvolveInterval::B4)
            .on("ac_on", true)
            .pat(|p| {
                p.lanes[0] = Lane::from_levels("9-4-7-2-8-3-9-5-");
                p.lanes[0].steps[0].accent = true;
                p.lanes[0].steps[8].accent = true;
                p.lanes[0].steps[6].ratchet = 2;
            })
            .done("Evolving Hypno Lanes", "Textures", "Hold one note: three lanes of 16, 7 and 5 steps move cutoff, drive and echo, evolving every 4 bars."),
    );
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.7)
            .on("subon", false)
            .filter(F::Lp24, 380.0, 0.35, 0.45)
            .fenv(0.5, 140.0, 0.0, 80.0)
            .amp(1.0, 180.0, 0.3, 70.0)
            .mono(VoiceMode::Mono, 0.0)
            .on("sh_on", true).e("sh_src", SubSource::Synth).f("sh_lvl", 0.6).e("sh_env", SubEnvMode::Gate)
            .sc(0.6, 0.45, 2.0).e("scmode", SidechainMode::Internal)
            .done("Sub Reinforced Bass", "Groove", "Rolling bass with the sub harmonic generator an octave below, phase-locked to each note."),
    );

    // ------------------------------------------------------------ Utility
    v.push(
        B::new()
            .osc("oa", Wave::Saw, 0.8).uni("oa", 5, 20.0, 0.8)
            .filter(F::Lp24, 4000.0, 0.2, 0.0)
            .amp(1.0, 300.0, 1.0, 150.0)
            .gate(D16, "xxxxxxxxxxxxxxxx", 0.5)
            .sc(0.6, 0.5, 2.0)
            .done("Pumping Trance Gate", "Utility", "16th trance gate plus synced pump: hold chords."),
    );
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use nih_plug::prelude::Params;

    #[test]
    fn every_preset_id_exists() {
        let params = StampedeParams::default();
        let ids: Vec<String> = params.param_map().into_iter().map(|(id, _, _)| id).collect();
        for p in factory() {
            for (id, _) in &p.values {
                assert!(ids.contains(id), "preset '{}' uses unknown id '{}'", p.name, id);
            }
        }
    }

    #[test]
    fn param_text_roundtrips() {
        let params = StampedeParams::default();
        for (id, ptr, _) in params.param_map() {
            for n in [0.0f32, 0.37, 1.0] {
                unsafe {
                    let text = ptr.normalized_value_to_string(n, true);
                    let back = ptr.string_to_normalized_value(&text);
                    let again = back.map(|b| ptr.normalized_value_to_string(b, true));
                    assert_eq!(again.as_deref(), Some(text.as_str()), "param '{id}' at {n}: '{text}' -> {back:?}");
                }
            }
        }
    }
}
