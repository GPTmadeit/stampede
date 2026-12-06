//! Parameters of the expansion engines (kick, rumble, resonator, percussion, vocal, sequencer lanes,
//! modulation matrix and the new processors). Every new parameter defaults to "off" or neutral, so
//! presets made before these engines existed sound exactly as they did.

use crate::params::{bipolar, level, percent, time_ms, Division, SubWave};
use nih_plug::prelude::*;
use std::sync::Arc;

pub const PERC_LANES: usize = 6;
pub const MOD_LANES: usize = 4;
pub const MATRIX_SLOTS: usize = 8;
pub const VOX_LAYERS: usize = 2;
pub const MOTION_SLOTS: usize = 2;

// ---------------------------------------------------------------- helpers

fn hz(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(formatters::v2s_f32_hz_then_khz(1))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

fn semis(name: &str, default: f32, range: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: -range, max: range })
        .with_unit(" st")
        .with_step_size(0.01)
}

fn db(name: &str, default: f32, range: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: -range, max: range })
        .with_unit(" dB")
        .with_step_size(0.1)
}

fn degrees(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 360.0 })
        .with_unit("°")
        .with_step_size(1.0)
}

fn int(name: &str, default: i32, min: i32, max: i32) -> IntParam {
    IntParam::new(name, default, IntRange::Linear { min, max })
}

// ---------------------------------------------------------------- shared enums

/// Nonlinear character shared by the kick distortion, rumble drive and multiband drive.
#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ShapeType {
    Tape,
    Tube,
    Hard,
    Fold,
    Rectify,
    #[name = "Bitcrush"]
    Crush,
}

/// Which bus an insert processor sits on.
#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum InsertTarget {
    Synth,
    #[name = "Drums (kick/perc/reso)"]
    Drums,
    Vocal,
    #[name = "Whole mix"]
    Mix,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum KickCharacter {
    Clean,
    #[name = "Deep / Sub"]
    Deep,
    #[name = "Punchy / Short"]
    Punchy,
    #[name = "Hard / Aggressive"]
    Hard,
    #[name = "Distorted / Industrial"]
    Industrial,
    #[name = "Hollow / Resonant"]
    Hollow,
    #[name = "Metallic / Synthetic"]
    Metallic,
    #[name = "Organic / Percussive"]
    Organic,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum KickWave {
    Sine,
    Triangle,
    #[name = "Soft Square"]
    SoftSquare,
    #[name = "Soft Saw"]
    SoftSaw,
    Fold,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum KickTrigger {
    #[name = "MIDI notes"]
    Midi,
    #[name = "Internal (synced)"]
    Internal,
    #[name = "MIDI + Internal"]
    Both,
    #[name = "Perc lane 1"]
    Lane1,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum RumbleSource {
    #[name = "Kick (internal)"]
    Kick,
    #[name = "Sidechain input"]
    External,
    #[name = "Synth"]
    Synth,
    #[name = "Independent pulse"]
    Pulse,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ResoModel {
    Membrane,
    #[name = "Metal Plate"]
    Plate,
    #[name = "Metal Bar"]
    Bar,
    Tube,
    String,
    Drumhead,
    #[name = "Hollow Body"]
    Hollow,
    #[name = "Resonant Surface"]
    Surface,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ResoExciter {
    Impulse,
    #[name = "Noise burst"]
    Noise,
    #[name = "Synth (audio)"]
    Synth,
    #[name = "Perc (audio)"]
    Perc,
    #[name = "Sidechain (audio)"]
    External,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ResoTrigger {
    #[name = "MIDI notes"]
    Midi,
    #[name = "Perc hits"]
    Perc,
    #[name = "Kick hits"]
    Kick,
    #[name = "MIDI + Perc"]
    MidiPerc,
    All,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum SubSource {
    #[name = "Synth pitch"]
    Synth,
    Kick,
    #[name = "Fixed Hz"]
    Fixed,
    #[name = "Track input"]
    Track,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum SubDivision {
    #[name = "1/2 (-1 oct)"]
    Two,
    #[name = "1/3 (-1 oct -5th)"]
    Three,
    #[name = "1/4 (-2 oct)"]
    Four,
}

impl SubDivision {
    pub fn ratio(self) -> f32 {
        match self {
            SubDivision::Two => 0.5,
            SubDivision::Three => 1.0 / 3.0,
            SubDivision::Four => 0.25,
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum SubEnvMode {
    #[name = "Follow input"]
    Follow,
    #[name = "Trigger env"]
    Trigger,
    #[name = "Gate (held notes)"]
    Gate,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum PercInstrument {
    Conga,
    Bongo,
    Tom,
    #[name = "Hand Drum"]
    HandDrum,
    #[name = "Frame Drum"]
    FrameDrum,
    Taiko,
    Rim,
    Woodblock,
    Shaker,
    Clave,
    #[name = "Metal Perc"]
    Metal,
    #[name = "Organic Impact"]
    Impact,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum LaneMode {
    #[name = "Pattern"]
    Pattern,
    #[name = "Euclid"]
    Euclid,
    #[name = "Random"]
    Random,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum EvolveInterval {
    #[name = "1 bar"]
    B1,
    #[name = "2 bars"]
    B2,
    #[name = "4 bars"]
    B4,
    #[name = "8 bars"]
    B8,
    #[name = "16 bars"]
    B16,
}

impl EvolveInterval {
    pub fn beats(self) -> f64 {
        4.0 * match self {
            EvolveInterval::B1 => 1.0,
            EvolveInterval::B2 => 2.0,
            EvolveInterval::B4 => 4.0,
            EvolveInterval::B8 => 8.0,
            EvolveInterval::B16 => 16.0,
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum VoxSource {
    #[name = "Synthesized voice"]
    Synth,
    #[name = "External (sidechain in)"]
    External,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum VoxTrigger {
    #[name = "MIDI notes"]
    Midi,
    #[name = "Vocal sequencer"]
    Sequencer,
    #[name = "MIDI + Sequencer"]
    Both,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum RitualStyle {
    Off,
    #[name = "Deep Chant"]
    Chant,
    #[name = "Vocal Shout"]
    Shout,
    #[name = "Breath"]
    Breath,
    #[name = "Vowel Pulse"]
    Pulse,
    #[name = "Call & Response"]
    CallResponse,
    #[name = "Rhythmic Stab"]
    Stab,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum GrainDirection {
    Forward,
    Reverse,
    Random,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum MotionLength {
    #[name = "1 bar"]
    B1,
    #[name = "2 bars"]
    B2,
    #[name = "4 bars"]
    B4,
    #[name = "8 bars"]
    B8,
}

impl MotionLength {
    pub fn beats(self) -> f64 {
        match self {
            MotionLength::B1 => 4.0,
            MotionLength::B2 => 8.0,
            MotionLength::B4 => 16.0,
            MotionLength::B8 => 32.0,
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Quantize {
    Off,
    #[name = "1/32"]
    Q32,
    #[name = "1/16"]
    Q16,
    #[name = "1/8"]
    Q8,
    #[name = "1/4"]
    Q4,
}

impl Quantize {
    /// Grid in beats, or None.
    pub fn beats(self) -> Option<f64> {
        match self {
            Quantize::Off => None,
            Quantize::Q32 => Some(0.125),
            Quantize::Q16 => Some(0.25),
            Quantize::Q8 => Some(0.5),
            Quantize::Q4 => Some(1.0),
        }
    }
}

/// Modulation destinations shared by the matrix, the sequencer lanes, the accent engine and the
/// motion recorder. Append only: presets store the index.
#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ModDest {
    #[name = "—"]
    None,
    Volume,
    Cutoff,
    Resonance,
    Pitch,
    #[name = "Osc B Pitch"]
    OscBPitch,
    #[name = "Pulse Width"]
    PulseWidth,
    #[name = "Osc Shape"]
    Shape,
    #[name = "FM Amount"]
    Fm,
    #[name = "Ring Mod"]
    Ring,
    Drive,
    Pan,
    #[name = "Reverb Send"]
    ReverbSend,
    #[name = "Delay Send"]
    DelaySend,
    #[name = "Stereo Width"]
    Width,
    #[name = "Vox Formant"]
    VoxFormant,
    #[name = "Vox Vowel"]
    VoxVowel,
    #[name = "Vox Breath"]
    VoxBreath,
    #[name = "Vox Intensity"]
    VoxIntensity,
    #[name = "Vox Pitch"]
    VoxPitch,
    #[name = "Kick Pitch"]
    KickPitch,
    #[name = "Kick Decay"]
    KickDecay,
    #[name = "Kick Drive"]
    KickDrive,
    #[name = "Rumble Cutoff"]
    RumbleCutoff,
    #[name = "Rumble Feedback"]
    RumbleFeedback,
    #[name = "Rumble Level"]
    RumbleLevel,
    #[name = "Reso Freq"]
    ResoFreq,
    #[name = "Reso Decay"]
    ResoDecay,
    #[name = "Reso Bright"]
    ResoBright,
    #[name = "Perc Tune"]
    PercTune,
    #[name = "Perc Decay"]
    PercDecay,
    #[name = "Perc Level"]
    PercLevel,
    #[name = "Transient Amt"]
    TransientAmt,
    #[name = "Sub Level"]
    SubLevel,
    #[name = "Fold Amount"]
    FoldAmount,
    #[name = "Fold Bias"]
    FoldBias,
    #[name = "Metal Shift"]
    MetalShift,
    #[name = "Metal Mix"]
    MetalMix,
    #[name = "Grain Position"]
    GrainPosition,
    #[name = "Grain Density"]
    GrainDensity,
    #[name = "Grain Mix"]
    GrainMix,
    #[name = "Freeze Mix"]
    FreezeMix,
    #[name = "Freeze Shift"]
    FreezeShift,
    #[name = "MB Drive"]
    MbDrive,
    #[name = "Auto-Pan"]
    MotionPan,
    #[name = "Stereo Rotate"]
    MotionRotate,
}

pub const N_DEST: usize = 46;

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ModSource {
    Off,
    #[name = "LFO 1"]
    Lfo1,
    #[name = "LFO 2"]
    Lfo2,
    #[name = "Amp Env"]
    AmpEnv,
    #[name = "Filter Env"]
    FilterEnv,
    #[name = "Lane 1"]
    Lane1,
    #[name = "Lane 2"]
    Lane2,
    #[name = "Lane 3"]
    Lane3,
    #[name = "Lane 4"]
    Lane4,
    #[name = "Main Gate"]
    Gate,
    #[name = "Vocal Seq"]
    VoxSeq,
    Velocity,
    Accent,
    #[name = "Random (1/16)"]
    Random,
    #[name = "Evolution"]
    Evolution,
    #[name = "Env Follower (mix)"]
    Follower,
    #[name = "Sidechain Follower"]
    AuxFollower,
    #[name = "Mod Wheel"]
    ModWheel,
    #[name = "Kick Env"]
    KickEnv,
    #[name = "Perc Hits"]
    PercHits,
    #[name = "Motion 1"]
    Motion1,
    #[name = "Motion 2"]
    Motion2,
    #[name = "Note Pitch"]
    Note,
}

pub const N_SOURCE: usize = 23;

// ---------------------------------------------------------------- kick

#[derive(Params)]
pub struct KickParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "trig"]
    pub trigger: EnumParam<KickTrigger>,
    #[id = "div"]
    pub division: EnumParam<Division>,
    #[id = "keytrk"]
    pub key_track: BoolParam,
    #[id = "vel"]
    pub vel_sens: FloatParam,
    #[id = "fund"]
    pub fundamental: FloatParam,
    #[id = "pamt"]
    pub pitch_amount: FloatParam,
    #[id = "pdec"]
    pub pitch_decay: FloatParam,
    #[id = "pcurve"]
    pub pitch_curve: FloatParam,
    #[id = "wave"]
    pub wave: EnumParam<KickWave>,
    #[id = "phase"]
    pub phase: FloatParam,
    #[id = "att"]
    pub attack: FloatParam,
    #[id = "hold"]
    pub hold: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "tail"]
    pub tail: FloatParam,
    #[id = "sublvl"]
    pub sub_level: FloatParam,
    #[id = "subtune"]
    pub sub_tune: FloatParam,
    #[id = "subdec"]
    pub sub_decay: FloatParam,
    #[id = "subdrv"]
    pub sub_drive: FloatParam,
    #[id = "bodylvl"]
    pub body_level: FloatParam,
    #[id = "bodytune"]
    pub body_tune: FloatParam,
    #[id = "bodyres"]
    pub body_res: FloatParam,
    #[id = "bodydec"]
    pub body_decay: FloatParam,
    #[id = "bodydrv"]
    pub body_drive: FloatParam,
    #[id = "trlvl"]
    pub tr_level: FloatParam,
    #[id = "trfreq"]
    pub tr_freq: FloatParam,
    #[id = "trdec"]
    pub tr_decay: FloatParam,
    #[id = "trdrv"]
    pub tr_drive: FloatParam,
    #[id = "click"]
    pub click: FloatParam,
    #[id = "noiselvl"]
    pub noise_level: FloatParam,
    #[id = "noisetone"]
    pub noise_tone: FloatParam,
    #[id = "noisedec"]
    pub noise_decay: FloatParam,
    #[id = "dist"]
    pub distortion: FloatParam,
    #[id = "dtype"]
    pub dist_type: EnumParam<ShapeType>,
    #[id = "sat"]
    pub saturation: FloatParam,
    #[id = "char"]
    pub character: EnumParam<KickCharacter>,
    #[id = "charamt"]
    pub character_amount: FloatParam,
}

impl Default for KickParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Kick On", false),
            level: level("Kick Level", 0.8),
            trigger: EnumParam::new("Kick Trigger", KickTrigger::Midi),
            division: EnumParam::new("Kick Rate", Division::D4),
            key_track: BoolParam::new("Kick Key Track", false),
            vel_sens: percent("Kick Velocity", 0.5),
            fundamental: hz("Kick Fundamental", 48.0, 25.0, 150.0),
            pitch_amount: FloatParam::new("Kick Pitch Env Amount", 36.0, FloatRange::Linear { min: 0.0, max: 72.0 })
                .with_unit(" st")
                .with_step_size(0.1),
            pitch_decay: time_ms("Kick Pitch Env Decay", 40.0, 2.0, 500.0),
            pitch_curve: percent("Kick Pitch Env Curve", 0.5),
            wave: EnumParam::new("Kick Body Wave", KickWave::Sine),
            phase: degrees("Kick Start Phase", 0.0),
            attack: time_ms("Kick Attack", 0.3, 0.0, 30.0),
            hold: time_ms("Kick Hold", 25.0, 0.0, 300.0),
            decay: time_ms("Kick Decay", 380.0, 20.0, 3000.0),
            tail: percent("Kick Tail", 0.4),
            sub_level: level("Kick Sub Level", 0.85),
            sub_tune: semis("Kick Sub Tune", 0.0, 12.0),
            sub_decay: time_ms("Kick Sub Decay", 420.0, 20.0, 3000.0),
            sub_drive: percent("Kick Sub Drive", 0.0),
            body_level: level("Kick Body Level", 0.55),
            body_tune: semis("Kick Body Tune", 0.0, 24.0),
            body_res: percent("Kick Body Resonance", 0.2),
            body_decay: time_ms("Kick Body Decay", 200.0, 10.0, 2000.0),
            body_drive: percent("Kick Body Drive", 0.15),
            tr_level: level("Kick Transient Level", 0.45),
            tr_freq: hz("Kick Transient Freq", 2800.0, 300.0, 12000.0),
            tr_decay: time_ms("Kick Transient Decay", 6.0, 0.5, 80.0),
            tr_drive: percent("Kick Transient Drive", 0.0),
            click: percent("Kick Click Amount", 0.3),
            noise_level: level("Kick Noise Layer", 0.0),
            noise_tone: hz("Kick Noise Tone", 5000.0, 200.0, 16000.0),
            noise_decay: time_ms("Kick Noise Decay", 40.0, 2.0, 600.0),
            distortion: percent("Kick Distortion", 0.0),
            dist_type: EnumParam::new("Kick Distortion Type", ShapeType::Hard),
            saturation: percent("Kick Saturation", 0.15),
            character: EnumParam::new("Kick Character", KickCharacter::Clean),
            character_amount: percent("Kick Character Amount", 0.6),
        }
    }
}

// ---------------------------------------------------------------- rumble

#[derive(Params)]
pub struct RumbleParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "src"]
    pub source: EnumParam<RumbleSource>,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub pulse_div: EnumParam<Division>,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "drv"]
    pub drive: FloatParam,
    #[id = "dtype"]
    pub drive_type: EnumParam<ShapeType>,
    #[id = "lp"]
    pub lowpass: FloatParam,
    #[id = "hp"]
    pub highpass: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "comp"]
    pub compression: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
    #[id = "subf"]
    pub sub_freq: FloatParam,
    #[id = "emph"]
    pub emphasis: FloatParam,
    #[id = "tex"]
    pub texture: FloatParam,
    #[id = "noise"]
    pub noise: FloatParam,
    #[id = "pmod"]
    pub pitch_mod: FloatParam,
    #[id = "moddiv"]
    pub mod_div: EnumParam<Division>,
    #[id = "volmod"]
    pub vol_mod: FloatParam,
    #[id = "voldiv"]
    pub vol_div: EnumParam<Division>,
    #[id = "fmove"]
    pub filter_move: FloatParam,
    #[id = "fbmod"]
    pub feedback_mod: FloatParam,
    #[id = "pump"]
    pub pump: FloatParam,
    #[id = "pumprel"]
    pub pump_release: FloatParam,
    #[id = "mb"]
    pub multiband: BoolParam,
    #[id = "mbx"]
    pub mb_split: FloatParam,
}

impl Default for RumbleParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Rumble On", false),
            level: level("Rumble Level", 0.7),
            source: EnumParam::new("Rumble Source", RumbleSource::Kick),
            sync: BoolParam::new("Rumble Kick Sync", true),
            pulse_div: EnumParam::new("Rumble Pulse Rate", Division::D4),
            decay: percent("Rumble Decay", 0.75),
            feedback: percent("Rumble Feedback", 0.3),
            drive: percent("Rumble Distortion", 0.35),
            drive_type: EnumParam::new("Rumble Distortion Type", ShapeType::Tape),
            lowpass: hz("Rumble Low-Pass", 200.0, 40.0, 4000.0),
            highpass: hz("Rumble High-Pass", 30.0, 15.0, 300.0),
            resonance: percent("Rumble Filter Resonance", 0.2),
            compression: percent("Rumble Compression", 0.4),
            width: percent("Rumble Stereo Width", 0.25),
            sub_freq: hz("Rumble Sub Freq", 55.0, 30.0, 140.0),
            emphasis: percent("Rumble Low-End Emphasis", 0.4),
            texture: percent("Rumble Texture", 0.2),
            noise: percent("Rumble Noise", 0.0),
            pitch_mod: percent("Rumble Pitch Mod", 0.0),
            mod_div: EnumParam::new("Rumble Mod Rate", Division::Bar1),
            vol_mod: percent("Rumble Rhythmic Volume", 0.0),
            vol_div: EnumParam::new("Rumble Volume Rate", Division::D16),
            filter_move: bipolar("Rumble Filter Movement", 0.0),
            feedback_mod: percent("Rumble Feedback Mod", 0.0),
            pump: percent("Rumble Pump", 0.75),
            pump_release: percent("Rumble Pump Release", 0.5),
            multiband: BoolParam::new("Rumble Multiband", true),
            mb_split: hz("Rumble Band Split", 110.0, 50.0, 300.0),
        }
    }
}

// ---------------------------------------------------------------- resonator

#[derive(Params)]
pub struct ResoParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "model"]
    pub model: EnumParam<ResoModel>,
    #[id = "trig"]
    pub trigger: EnumParam<ResoTrigger>,
    #[id = "lane"]
    pub lane: IntParam,
    #[id = "exc"]
    pub exciter: EnumParam<ResoExciter>,
    #[id = "freq"]
    pub freq: FloatParam,
    #[id = "keytrk"]
    pub key_track: BoolParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "damp"]
    pub damping: FloatParam,
    #[id = "stiff"]
    pub stiffness: FloatParam,
    #[id = "mat"]
    pub material: FloatParam,
    #[id = "excamt"]
    pub exc_amount: FloatParam,
    #[id = "excnoise"]
    pub exc_noise: FloatParam,
    #[id = "bright"]
    pub brightness: FloatParam,
    #[id = "dens"]
    pub density: IntParam,
    #[id = "inharm"]
    pub inharmonicity: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
}

impl Default for ResoParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Resonator On", false),
            level: level("Resonator Level", 0.6),
            model: EnumParam::new("Resonator Model", ResoModel::Membrane),
            trigger: EnumParam::new("Resonator Trigger", ResoTrigger::Midi),
            lane: int("Resonator Perc Lane (0 = all)", 0, 0, PERC_LANES as i32),
            exciter: EnumParam::new("Resonator Exciter", ResoExciter::Impulse),
            freq: hz("Resonator Frequency", 180.0, 30.0, 5000.0),
            key_track: BoolParam::new("Resonator Key Track", true),
            decay: time_ms("Resonator Decay", 700.0, 10.0, 8000.0),
            damping: percent("Resonator Damping", 0.4),
            stiffness: percent("Resonator Stiffness", 0.1),
            material: percent("Resonator Material", 0.3),
            exc_amount: percent("Resonator Excitation", 0.8),
            exc_noise: percent("Resonator Excitation Noise", 0.25),
            brightness: percent("Resonator Brightness", 0.55),
            density: int("Resonator Density", 8, 1, 12),
            inharmonicity: percent("Resonator Inharmonicity", 0.1),
            pan: bipolar("Resonator Pan", 0.0),
            width: percent("Resonator Width", 0.4),
        }
    }
}

// ---------------------------------------------------------------- transient designer

#[derive(Params)]
pub struct TransientParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "target"]
    pub target: EnumParam<InsertTarget>,
    #[id = "att"]
    pub attack: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "body"]
    pub body: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "punch"]
    pub punch: FloatParam,
    #[id = "soft"]
    pub softness: FloatParam,
    #[id = "sat"]
    pub saturation: FloatParam,
    #[id = "focus"]
    pub focus: FloatParam,
    #[id = "xover"]
    pub crossover: FloatParam,
    #[id = "out"]
    pub output: FloatParam,
}

impl Default for TransientParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Transient On", false),
            target: EnumParam::new("Transient Target", InsertTarget::Drums),
            attack: bipolar("Transient Attack", 0.4),
            sustain: bipolar("Transient Sustain", 0.0),
            amount: percent("Transient Amount", 1.0),
            body: bipolar("Transient Body", 0.0),
            decay: time_ms("Transient Decay", 150.0, 10.0, 1500.0),
            punch: percent("Transient Punch", 0.2),
            softness: percent("Transient Softness", 0.3),
            saturation: percent("Transient Saturation", 0.0),
            focus: bipolar("Transient Freq Focus", 0.0),
            crossover: hz("Transient Crossover", 250.0, 60.0, 4000.0),
            output: db("Transient Output", 0.0, 12.0),
        }
    }
}

// ---------------------------------------------------------------- sub harmonic generator

#[derive(Params)]
pub struct SubHarmParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "src"]
    pub source: EnumParam<SubSource>,
    #[id = "div"]
    pub division: EnumParam<SubDivision>,
    #[id = "freq"]
    pub freq: FloatParam,
    #[id = "wave"]
    pub wave: EnumParam<SubWave>,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "harm"]
    pub harmonic: FloatParam,
    #[id = "sat"]
    pub saturation: FloatParam,
    #[id = "env"]
    pub env_mode: EnumParam<SubEnvMode>,
    #[id = "att"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "phase"]
    pub phase: FloatParam,
    #[id = "lock"]
    pub phase_lock: BoolParam,
    #[id = "lp"]
    pub lowpass: FloatParam,
}

impl Default for SubHarmParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Sub Harmonic On", false),
            source: EnumParam::new("Sub Harmonic Source", SubSource::Synth),
            division: EnumParam::new("Sub Harmonic Division", SubDivision::Two),
            freq: hz("Sub Harmonic Fixed Freq", 45.0, 20.0, 150.0),
            wave: EnumParam::new("Sub Harmonic Wave", SubWave::Sine),
            level: level("Sub Harmonic Mix", 0.5),
            harmonic: percent("Sub Harmonic Amount", 0.0),
            saturation: percent("Sub Harmonic Saturation", 0.1),
            env_mode: EnumParam::new("Sub Harmonic Envelope", SubEnvMode::Follow),
            attack: time_ms("Sub Harmonic Attack", 2.0, 0.0, 200.0),
            decay: time_ms("Sub Harmonic Decay", 300.0, 10.0, 3000.0),
            phase: degrees("Sub Harmonic Phase", 0.0),
            phase_lock: BoolParam::new("Sub Harmonic Phase Lock", true),
            lowpass: hz("Sub Harmonic Low-Pass", 110.0, 30.0, 300.0),
        }
    }
}

// ---------------------------------------------------------------- wavefolder

#[derive(Params)]
pub struct FoldParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "target"]
    pub target: EnumParam<InsertTarget>,
    #[id = "fold"]
    pub fold: FloatParam,
    #[id = "sym"]
    pub symmetry: FloatParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "bias"]
    pub bias: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "pre"]
    pub pre_filter: FloatParam,
    #[id = "post"]
    pub post_filter: FloatParam,
    #[id = "harm"]
    pub intensity: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "out"]
    pub output: FloatParam,
}

impl Default for FoldParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Wavefolder On", false),
            target: EnumParam::new("Wavefolder Target", InsertTarget::Synth),
            fold: percent("Fold Amount", 0.4),
            symmetry: bipolar("Fold Symmetry", 0.0),
            drive: percent("Fold Drive", 0.3),
            bias: bipolar("Fold Bias", 0.0),
            feedback: percent("Fold Feedback", 0.0),
            pre_filter: bipolar("Fold Pre-Filter", 0.0),
            post_filter: hz("Fold Post-Filter", 14000.0, 300.0, 20000.0),
            intensity: percent("Fold Harmonic Intensity", 0.3),
            mix: percent("Fold Mix", 1.0),
            output: db("Fold Output", 0.0, 12.0),
        }
    }
}

// ---------------------------------------------------------------- metallic frequency shifter

#[derive(Params)]
pub struct MetalParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "target"]
    pub target: EnumParam<InsertTarget>,
    #[id = "shift"]
    pub shift: FloatParam,
    #[id = "offset"]
    pub offset: FloatParam,
    #[id = "ring"]
    pub ring: FloatParam,
    #[id = "ringf"]
    pub ring_freq: FloatParam,
    #[id = "fm"]
    pub fm: FloatParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "tune"]
    pub tune: FloatParam,
    #[id = "inharm"]
    pub inharmonic: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "stereo"]
    pub stereo: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for MetalParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Metallic On", false),
            target: EnumParam::new("Metallic Target", InsertTarget::Drums),
            shift: FloatParam::new(
                "Metal Freq Shift",
                120.0,
                FloatRange::SymmetricalSkewed { min: -2000.0, max: 2000.0, factor: FloatRange::skew_factor(-2.0), center: 0.0 },
            )
            .with_unit(" Hz")
            .with_step_size(0.1),
            offset: FloatParam::new("Metal Freq Offset", 0.0, FloatRange::Linear { min: -200.0, max: 200.0 })
                .with_unit(" Hz")
                .with_step_size(0.1),
            ring: percent("Metal Ring Mod", 0.0),
            ring_freq: hz("Metal Ring Freq", 440.0, 20.0, 5000.0),
            fm: percent("Metal FM", 0.0),
            rate: hz("Metal Mod Rate", 180.0, 0.1, 3000.0),
            resonance: percent("Metal Resonance", 0.3),
            tune: hz("Metal Resonance Tune", 420.0, 60.0, 5000.0),
            inharmonic: percent("Metal Inharmonic", 0.6),
            feedback: percent("Metal Feedback", 0.2),
            stereo: percent("Metal Stereo Mod", 0.3),
            mix: percent("Metal Mix", 0.5),
        }
    }
}

// ---------------------------------------------------------------- percussion

#[derive(Params)]
pub struct PercLaneParams {
    #[id = "pon"]
    pub on: BoolParam,
    #[id = "pinst"]
    pub instrument: EnumParam<PercInstrument>,
    #[id = "ptune"]
    pub tune: FloatParam,
    #[id = "pdec"]
    pub decay: FloatParam,
    #[id = "ptone"]
    pub tone: FloatParam,
    #[id = "plvl"]
    pub level: FloatParam,
    #[id = "ppan"]
    pub pan: FloatParam,
    #[id = "plen"]
    pub length: IntParam,
    #[id = "pdiv"]
    pub division: EnumParam<Division>,
    #[id = "pmode"]
    pub mode: EnumParam<LaneMode>,
    #[id = "phits"]
    pub hits: IntParam,
    #[id = "prot"]
    pub rotation: IntParam,
    #[id = "phum"]
    pub humanize: FloatParam,
    /// Balance between the synthesized instrument and the lane's loaded sample.
    #[id = "psmix"]
    pub sample_mix: FloatParam,
    #[id = "psstart"]
    pub sample_start: FloatParam,
    #[id = "psrev"]
    pub sample_reverse: BoolParam,
}

impl PercLaneParams {
    fn new(i: usize) -> Self {
        let n = i + 1;
        let (inst, len, hits, pan) = match i {
            0 => (PercInstrument::Conga, 16, 5, -0.3),
            1 => (PercInstrument::Bongo, 12, 5, 0.35),
            2 => (PercInstrument::Tom, 16, 3, -0.1),
            3 => (PercInstrument::Shaker, 16, 12, 0.2),
            4 => (PercInstrument::Rim, 16, 4, 0.45),
            _ => (PercInstrument::Woodblock, 7, 3, -0.45),
        };
        Self {
            on: BoolParam::new(format!("Perc {n} On"), i < 4),
            instrument: EnumParam::new(format!("Perc {n} Instrument"), inst),
            tune: semis(&format!("Perc {n} Tune"), 0.0, 24.0),
            decay: percent(&format!("Perc {n} Decay"), 0.5),
            tone: percent(&format!("Perc {n} Tone"), 0.5),
            level: level(&format!("Perc {n} Level"), 0.7),
            pan: bipolar(&format!("Perc {n} Pan"), pan),
            length: int(&format!("Perc {n} Length"), len, 1, 32),
            division: EnumParam::new(format!("Perc {n} Rate"), Division::D16),
            mode: EnumParam::new(format!("Perc {n} Mode"), LaneMode::Pattern),
            hits: int(&format!("Perc {n} Euclid Hits"), hits, 0, 32),
            rotation: int(&format!("Perc {n} Rotation"), 0, 0, 31),
            humanize: percent(&format!("Perc {n} Humanize"), 0.0),
            sample_mix: percent(&format!("Perc {n} Sample Mix"), 1.0),
            sample_start: percent(&format!("Perc {n} Sample Start"), 0.0),
            sample_reverse: BoolParam::new(format!("Perc {n} Sample Reverse"), false),
        }
    }
}

#[derive(Params)]
pub struct PercParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "swing"]
    pub swing: FloatParam,
    #[id = "hum"]
    pub humanize: FloatParam,
    #[id = "var"]
    pub variation: FloatParam,
    #[id = "acc"]
    pub accent: FloatParam,
    #[id = "midi"]
    pub midi: BoolParam,
}

impl Default for PercParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Percussion On", false),
            level: level("Percussion Level", 0.75),
            swing: percent("Percussion Swing", 0.15),
            humanize: percent("Percussion Humanize", 0.15),
            variation: percent("Percussion Step Variation", 0.1),
            accent: percent("Percussion Accent", 0.5),
            midi: BoolParam::new("Percussion MIDI Play (notes 60-65)", false),
        }
    }
}

// ---------------------------------------------------------------- modulation lanes

#[derive(Params)]
pub struct LaneParams {
    #[id = "lon"]
    pub on: BoolParam,
    #[id = "ldest"]
    pub dest: EnumParam<ModDest>,
    #[id = "ldepth"]
    pub depth: FloatParam,
    #[id = "llen"]
    pub length: IntParam,
    #[id = "ldiv"]
    pub division: EnumParam<Division>,
    #[id = "lmode"]
    pub mode: EnumParam<LaneMode>,
    #[id = "lhits"]
    pub hits: IntParam,
    #[id = "lrot"]
    pub rotation: IntParam,
    #[id = "lsmooth"]
    pub smooth: FloatParam,
    #[id = "lhum"]
    pub humanize: FloatParam,
    #[id = "lrand"]
    pub random: FloatParam,
}

impl LaneParams {
    fn new(i: usize) -> Self {
        let n = i + 1;
        let (dest, len, div) = match i {
            0 => (ModDest::Cutoff, 16, Division::D16),
            1 => (ModDest::VoxFormant, 12, Division::D16),
            2 => (ModDest::Drive, 8, Division::D8),
            _ => (ModDest::ReverbSend, 5, Division::D8),
        };
        Self {
            on: BoolParam::new(format!("Lane {n} On"), false),
            dest: EnumParam::new(format!("Lane {n} Destination"), dest),
            depth: bipolar(&format!("Lane {n} Depth"), 0.5),
            length: int(&format!("Lane {n} Length"), len, 1, 32),
            division: EnumParam::new(format!("Lane {n} Rate"), div),
            mode: EnumParam::new(format!("Lane {n} Mode"), LaneMode::Pattern),
            hits: int(&format!("Lane {n} Euclid Hits"), 5, 0, 32),
            rotation: int(&format!("Lane {n} Rotation"), 0, 0, 31),
            smooth: time_ms(&format!("Lane {n} Smooth"), 4.0, 0.5, 200.0),
            humanize: percent(&format!("Lane {n} Humanize"), 0.0),
            random: percent(&format!("Lane {n} Random Intensity"), 0.5),
        }
    }
}

// ---------------------------------------------------------------- pattern evolution

#[derive(Params)]
pub struct EvolveParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "mut"]
    pub mutation: FloatParam,
    #[id = "stable"]
    pub stability: FloatParam,
    #[id = "every"]
    pub interval: EnumParam<EvolveInterval>,
    #[id = "seed"]
    pub seed: IntParam,
    #[id = "probvar"]
    pub prob_var: FloatParam,
    #[id = "stepvar"]
    pub step_var: FloatParam,
    #[id = "velvar"]
    pub vel_var: FloatParam,
    #[id = "ratvar"]
    pub ratchet_var: FloatParam,
    #[id = "tlanes"]
    pub lanes: BoolParam,
    #[id = "tperc"]
    pub perc: BoolParam,
    #[id = "tvox"]
    pub vox: BoolParam,
}

impl Default for EvolveParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Evolution On", false),
            amount: percent("Evolution Amount", 0.4),
            mutation: percent("Evolution Mutation", 0.3),
            stability: percent("Evolution Stability", 0.6),
            interval: EnumParam::new("Evolution Interval", EvolveInterval::B4),
            seed: int("Evolution Seed", 1, 1, 9999),
            prob_var: percent("Evolution Probability Var", 0.3),
            step_var: percent("Evolution Step On/Off", 0.4),
            vel_var: percent("Evolution Velocity Var", 0.4),
            ratchet_var: percent("Evolution Ratchet Var", 0.2),
            lanes: BoolParam::new("Evolve Mod Lanes", true),
            perc: BoolParam::new("Evolve Percussion", true),
            vox: BoolParam::new("Evolve Vocal Seq", true),
        }
    }
}

// ---------------------------------------------------------------- accent engine

#[derive(Params)]
pub struct AccentParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "vol"]
    pub volume: FloatParam,
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "drv"]
    pub drive: FloatParam,
    #[id = "pitch"]
    pub pitch: FloatParam,
    #[id = "trans"]
    pub transient: FloatParam,
    #[id = "fm"]
    pub fm: FloatParam,
    #[id = "voxint"]
    pub vox_intensity: FloatParam,
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "svel"]
    pub src_velocity: BoolParam,
    #[id = "slanes"]
    pub src_lanes: BoolParam,
    #[id = "sperc"]
    pub src_perc: BoolParam,
    #[id = "svox"]
    pub src_vox: BoolParam,
    #[id = "tsynth"]
    pub to_synth: BoolParam,
    #[id = "tkick"]
    pub to_kick: BoolParam,
    #[id = "tperc"]
    pub to_perc: BoolParam,
    #[id = "tvox"]
    pub to_vox: BoolParam,
}

impl Default for AccentParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Accent Engine On", false),
            decay: time_ms("Accent Decay", 120.0, 5.0, 1000.0),
            volume: percent("Accent > Volume", 0.3),
            cutoff: percent("Accent > Cutoff", 0.4),
            drive: percent("Accent > Distortion", 0.2),
            pitch: bipolar("Accent > Pitch", 0.0),
            transient: percent("Accent > Transient", 0.3),
            fm: percent("Accent > FM", 0.0),
            vox_intensity: percent("Accent > Vocal Intensity", 0.4),
            breath: percent("Accent > Breathiness", 0.0),
            resonance: percent("Accent > Resonance", 0.1),
            src_velocity: BoolParam::new("Accent from Velocity", true),
            src_lanes: BoolParam::new("Accent from Lanes", true),
            src_perc: BoolParam::new("Accent from Perc", true),
            src_vox: BoolParam::new("Accent from Vocal Seq", true),
            to_synth: BoolParam::new("Accent to Synth", true),
            to_kick: BoolParam::new("Accent to Kick", true),
            to_perc: BoolParam::new("Accent to Perc", true),
            to_vox: BoolParam::new("Accent to Vocal", true),
        }
    }
}

// ---------------------------------------------------------------- vocal

#[derive(Params)]
pub struct VoxLayerParams {
    #[id = "von"]
    pub on: BoolParam,
    #[id = "vpitch"]
    pub pitch: FloatParam,
    #[id = "vfmt"]
    pub formant: FloatParam,
    #[id = "vvowel"]
    pub vowel: FloatParam,
    #[id = "vchar"]
    pub character: FloatParam,
    #[id = "vbreath"]
    pub breath: FloatParam,
    #[id = "vint"]
    pub intensity: FloatParam,
    #[id = "vatt"]
    pub attack: FloatParam,
    #[id = "vrel"]
    pub release: FloatParam,
    #[id = "vpan"]
    pub pan: FloatParam,
    #[id = "vlvl"]
    pub level: FloatParam,
    #[id = "vchoir"]
    pub choir: IntParam,
    #[id = "vdet"]
    pub detune: FloatParam,
}

impl VoxLayerParams {
    fn new(i: usize) -> Self {
        let n = i + 1;
        Self {
            on: BoolParam::new(format!("Vox Layer {n} On"), i == 0),
            pitch: semis(&format!("Vox Layer {n} Pitch"), if i == 0 { 0.0 } else { -12.0 }, 24.0),
            formant: semis(&format!("Vox Layer {n} Formant"), 0.0, 12.0),
            vowel: FloatParam::new(format!("Vox Layer {n} Vowel Offset"), 0.0, FloatRange::Linear { min: -2.0, max: 2.0 })
                .with_step_size(0.01),
            character: percent(&format!("Vox Layer {n} Character"), if i == 0 { 0.3 } else { 0.1 }),
            breath: percent(&format!("Vox Layer {n} Breath"), 0.15),
            intensity: percent(&format!("Vox Layer {n} Intensity"), 0.6),
            attack: time_ms(&format!("Vox Layer {n} Attack"), 20.0, 0.5, 2000.0),
            release: time_ms(&format!("Vox Layer {n} Release"), 180.0, 5.0, 4000.0),
            pan: bipolar(&format!("Vox Layer {n} Pan"), if i == 0 { -0.15 } else { 0.15 }),
            level: level(&format!("Vox Layer {n} Level"), 0.8),
            choir: int(&format!("Vox Layer {n} Choir Voices"), 1, 1, 4),
            detune: FloatParam::new(format!("Vox Layer {n} Choir Detune"), 12.0, FloatRange::Linear { min: 0.0, max: 50.0 })
                .with_unit(" ct")
                .with_step_size(0.1),
        }
    }
}

#[derive(Params)]
pub struct VoxParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "src"]
    pub source: EnumParam<VoxSource>,
    #[id = "trig"]
    pub trigger: EnumParam<VoxTrigger>,
    #[id = "root"]
    pub root: IntParam,
    #[id = "vowel"]
    pub vowel: FloatParam,
    #[id = "char"]
    pub character: FloatParam,
    #[id = "tract"]
    pub tract: FloatParam,
    #[id = "fshift"]
    pub formant_shift: FloatParam,
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "nasal"]
    pub nasality: FloatParam,
    #[id = "rough"]
    pub roughness: FloatParam,
    #[id = "int"]
    pub intensity: FloatParam,
    #[id = "unv"]
    pub unvoiced: FloatParam,
    #[id = "reso"]
    pub resonance: FloatParam,
    #[id = "vibr"]
    pub vib_rate: FloatParam,
    #[id = "vibd"]
    pub vib_depth: FloatParam,
    #[id = "fmodr"]
    pub fmod_rate: FloatParam,
    #[id = "fmodd"]
    pub fmod_depth: FloatParam,
    #[id = "glide"]
    pub glide: FloatParam,
    #[id = "drv"]
    pub drive: FloatParam,
    #[id = "extpitch"]
    pub ext_pitch: FloatParam,
}

impl Default for VoxParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Vocal On", false),
            level: level("Vocal Level", 0.7),
            source: EnumParam::new("Vocal Source", VoxSource::Synth),
            trigger: EnumParam::new("Vocal Trigger", VoxTrigger::Midi),
            root: int("Vocal Seq Root Note", 48, 24, 84),
            vowel: FloatParam::new("Vowel Position", 0.0, FloatRange::Linear { min: 0.0, max: 4.0 })
                .with_step_size(0.01)
                .with_value_to_string(Arc::new(|v| {
                    const N: [&str; 5] = ["A", "E", "I", "O", "U"];
                    let i = (v.round() as usize).min(4);
                    if (v - v.round()).abs() < 0.05 {
                        N[i].to_string()
                    } else {
                        let a = (v.floor() as usize).min(4);
                        let b = (a + 1).min(4);
                        format!("{}>{} {:.0}%", N[a], N[b], (v - v.floor()) * 100.0)
                    }
                }))
                .with_string_to_value(Arc::new(|s| {
                    let s = s.trim().to_uppercase();
                    match s.as_str() {
                        "A" => Some(0.0),
                        "E" => Some(1.0),
                        "I" => Some(2.0),
                        "O" => Some(3.0),
                        "U" => Some(4.0),
                        _ => {
                            // "A>E 37%"
                            let (pair, pct) = s.split_once(' ')?;
                            let a = "AEIOU".find(pair.chars().next()?)? as f32;
                            let p: f32 = pct.trim_end_matches('%').parse().ok()?;
                            Some(a + p / 100.0)
                        }
                    }
                })),
            character: FloatParam::new("Vocal Character", 0.3, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_value_to_string(Arc::new(|v| {
                    let label = if v < 0.35 {
                        "masc"
                    } else if v > 0.65 {
                        "fem"
                    } else {
                        "andro"
                    };
                    format!("{:.0}% {label}", v * 100.0)
                }))
                .with_string_to_value(Arc::new(|s| {
                    s.split('%').next()?.trim().parse::<f32>().ok().map(|x| x / 100.0)
                })),
            tract: FloatParam::new("Vocal Tract Size", 1.0, FloatRange::Linear { min: 0.6, max: 1.5 })
                .with_unit("x")
                .with_step_size(0.01),
            formant_shift: semis("Vocal Formant Shift", 0.0, 12.0),
            breath: percent("Vocal Breathiness", 0.15),
            nasality: percent("Vocal Nasality", 0.0),
            roughness: percent("Vocal Roughness", 0.1),
            intensity: percent("Vocal Intensity", 0.6),
            unvoiced: percent("Vocal Unvoiced Noise", 0.0),
            resonance: percent("Vocal Resonance", 0.5),
            vib_rate: hz("Vocal Vibrato Rate", 5.2, 0.5, 12.0),
            vib_depth: percent("Vocal Vibrato Depth", 0.15),
            fmod_rate: hz("Vocal Formant Mod Rate", 0.4, 0.02, 12.0),
            fmod_depth: percent("Vocal Formant Mod Depth", 0.0),
            glide: time_ms("Vocal Glide", 40.0, 0.0, 1000.0),
            drive: percent("Vocal Distortion", 0.0),
            ext_pitch: semis("Vocal External Pitch Shift", 0.0, 12.0),
        }
    }
}

#[derive(Params)]
pub struct VoxSeqParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "len"]
    pub length: IntParam,
    #[id = "div"]
    pub division: EnumParam<Division>,
    #[id = "mode"]
    pub mode: EnumParam<LaneMode>,
    #[id = "hits"]
    pub hits: IntParam,
    #[id = "rot"]
    pub rotation: IntParam,
    #[id = "hum"]
    pub humanize: FloatParam,
}

impl Default for VoxSeqParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Vocal Seq On", false),
            length: int("Vocal Seq Length", 16, 1, 32),
            division: EnumParam::new("Vocal Seq Rate", Division::D16),
            mode: EnumParam::new("Vocal Seq Mode", LaneMode::Pattern),
            hits: int("Vocal Seq Euclid Hits", 5, 0, 32),
            rotation: int("Vocal Seq Rotation", 0, 0, 31),
            humanize: percent("Vocal Seq Humanize", 0.05),
        }
    }
}

// ---------------------------------------------------------------- ritual engine

#[derive(Params)]
pub struct RitualParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "style"]
    pub style: EnumParam<RitualStyle>,
    #[id = "int"]
    pub intensity: FloatParam,
    #[id = "cr"]
    pub call_response: BoolParam,
    #[id = "trig"]
    pub perc_trigger: IntParam,
    #[id = "prob"]
    pub perc_prob: FloatParam,
    #[id = "acc"]
    pub accent_cycle: IntParam,
    #[id = "org"]
    pub organic: FloatParam,
    #[id = "poly"]
    pub poly_mod: FloatParam,
}

impl Default for RitualParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Ritual On", false),
            style: EnumParam::new("Ritual Style", RitualStyle::Chant),
            intensity: percent("Ritual Intensity", 0.6),
            call_response: BoolParam::new("Ritual Call & Response", false),
            perc_trigger: int("Ritual Perc > Vocal Lane (0 = off)", 0, 0, PERC_LANES as i32),
            perc_prob: percent("Ritual Perc > Vocal Chance", 0.5),
            accent_cycle: int("Ritual Accent Cycle (0 = off)", 0, 0, 9),
            organic: percent("Ritual Organic Timing", 0.2),
            poly_mod: percent("Ritual Poly Modulation", 0.3),
        }
    }
}

// ---------------------------------------------------------------- modulation matrix

#[derive(Params)]
pub struct MatrixSlot {
    #[id = "msrc"]
    pub source: EnumParam<ModSource>,
    #[id = "mdest"]
    pub dest: EnumParam<ModDest>,
    #[id = "mamt"]
    pub amount: FloatParam,
}

impl MatrixSlot {
    fn new(i: usize) -> Self {
        let n = i + 1;
        Self {
            source: EnumParam::new(format!("Mod {n} Source"), ModSource::Off),
            dest: EnumParam::new(format!("Mod {n} Destination"), ModDest::None),
            amount: bipolar(&format!("Mod {n} Depth"), 0.5),
        }
    }
}

// ---------------------------------------------------------------- motion recorder

#[derive(Params)]
pub struct MotionRecParams {
    #[id = "mron"]
    pub play: BoolParam,
    #[id = "mrdest"]
    pub dest: EnumParam<ModDest>,
    #[id = "mrdepth"]
    pub depth: FloatParam,
    #[id = "mrlen"]
    pub length: EnumParam<MotionLength>,
    #[id = "mrq"]
    pub quantize: EnumParam<Quantize>,
}

impl MotionRecParams {
    fn new(i: usize) -> Self {
        let n = i + 1;
        Self {
            play: BoolParam::new(format!("Motion {n} Play"), false),
            dest: EnumParam::new(format!("Motion {n} Destination"), if i == 0 { ModDest::Cutoff } else { ModDest::VoxFormant }),
            depth: bipolar(&format!("Motion {n} Depth"), 1.0),
            length: EnumParam::new(format!("Motion {n} Length"), MotionLength::B2),
            quantize: EnumParam::new(format!("Motion {n} Quantize"), Quantize::Off),
        }
    }
}

// ---------------------------------------------------------------- granular / freeze / multiband / stereo

#[derive(Params)]
pub struct GranularParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "size"]
    pub size: FloatParam,
    #[id = "dens"]
    pub density: FloatParam,
    #[id = "pos"]
    pub position: FloatParam,
    #[id = "posrnd"]
    pub pos_random: FloatParam,
    #[id = "pitch"]
    pub pitch: FloatParam,
    #[id = "pitchrnd"]
    pub pitch_random: FloatParam,
    #[id = "dir"]
    pub direction: EnumParam<GrainDirection>,
    #[id = "spread"]
    pub spread: FloatParam,
    #[id = "freeze"]
    pub freeze: BoolParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "tex"]
    pub texture: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
}

impl Default for GranularParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Granular On", false),
            size: time_ms("Grain Size", 90.0, 5.0, 600.0),
            density: hz("Grain Density", 16.0, 0.5, 120.0),
            position: time_ms("Grain Position", 250.0, 0.0, 3000.0),
            pos_random: percent("Grain Position Random", 0.3),
            pitch: semis("Grain Pitch", 0.0, 24.0),
            pitch_random: FloatParam::new("Grain Pitch Random", 0.0, FloatRange::Linear { min: 0.0, max: 12.0 })
                .with_unit(" st")
                .with_step_size(0.01),
            direction: EnumParam::new("Grain Direction", GrainDirection::Forward),
            spread: percent("Grain Stereo Spread", 0.6),
            freeze: BoolParam::new("Grain Freeze", false),
            feedback: percent("Grain Feedback", 0.0),
            texture: percent("Grain Texture", 0.3),
            mix: percent("Grain Mix", 0.35),
            sync: BoolParam::new("Grain Tempo Sync", false),
        }
    }
}

#[derive(Params)]
pub struct FreezeParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "freeze"]
    pub freeze: BoolParam,
    #[id = "pos"]
    pub position: FloatParam,
    #[id = "focus"]
    pub focus: FloatParam,
    #[id = "fwidth"]
    pub focus_width: FloatParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "shift"]
    pub shift: FloatParam,
    #[id = "blur"]
    pub blur: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "tex"]
    pub texture: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for FreezeParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Spectral On", false),
            freeze: BoolParam::new("Spectral Freeze", false),
            position: percent("Spectral Position", 0.0),
            focus: hz("Spectral Focus", 1200.0, 40.0, 16000.0),
            focus_width: percent("Spectral Focus Width", 1.0),
            decay: percent("Spectral Freeze Decay", 0.0),
            shift: semis("Spectral Pitch Shift", 0.0, 24.0),
            blur: percent("Spectral Blur", 0.2),
            feedback: percent("Spectral Feedback", 0.0),
            texture: percent("Spectral Texture", 0.3),
            mix: percent("Spectral Mix", 0.5),
        }
    }
}

#[derive(Params)]
pub struct MbDriveParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "xlo"]
    pub x_low: FloatParam,
    #[id = "xhi"]
    pub x_high: FloatParam,
    #[id = "dlow"]
    pub drive_low: FloatParam,
    #[id = "dmid"]
    pub drive_mid: FloatParam,
    #[id = "dhigh"]
    pub drive_high: FloatParam,
    #[id = "llow"]
    pub level_low: FloatParam,
    #[id = "lmid"]
    pub level_mid: FloatParam,
    #[id = "lhigh"]
    pub level_high: FloatParam,
    #[id = "char"]
    pub character: EnumParam<ShapeType>,
    #[id = "sat"]
    pub saturation: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "out"]
    pub output: FloatParam,
}

impl Default for MbDriveParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Multiband Drive On", false),
            x_low: hz("MB Low/Mid Crossover", 150.0, 40.0, 800.0),
            x_high: hz("MB Mid/High Crossover", 2500.0, 800.0, 12000.0),
            drive_low: percent("MB Low Drive", 0.1),
            drive_mid: percent("MB Mid Drive", 0.4),
            drive_high: percent("MB High Drive", 0.25),
            level_low: db("MB Low Level", 0.0, 12.0),
            level_mid: db("MB Mid Level", 0.0, 12.0),
            level_high: db("MB High Level", 0.0, 12.0),
            character: EnumParam::new("MB Character", ShapeType::Tube),
            saturation: percent("MB Saturation", 0.3),
            mix: percent("MB Mix", 1.0),
            output: db("MB Output", 0.0, 12.0),
        }
    }
}

#[derive(Params)]
pub struct StereoMotionParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "pan"]
    pub autopan: FloatParam,
    #[id = "rot"]
    pub rotate: FloatParam,
    #[id = "wmod"]
    pub width_mod: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<Division>,
    #[id = "hz"]
    pub rate: FloatParam,
    #[id = "phase"]
    pub phase: FloatParam,
    #[id = "rand"]
    pub random: FloatParam,
    #[id = "mono"]
    pub bass_mono: FloatParam,
}

impl Default for StereoMotionParams {
    fn default() -> Self {
        Self {
            on: BoolParam::new("Stereo Motion On", false),
            autopan: percent("Auto-Pan Depth", 0.4),
            rotate: percent("Stereo Modulation", 0.2),
            width_mod: percent("Width Modulation", 0.0),
            sync: BoolParam::new("Motion Tempo Sync", true),
            division: EnumParam::new("Motion Rate", Division::Bar1),
            rate: hz("Motion Speed", 0.5, 0.02, 20.0),
            phase: degrees("Motion Phase Offset", 90.0),
            random: percent("Random Motion", 0.0),
            bass_mono: hz("Bass Mono Below", 120.0, 20.0, 500.0),
        }
    }
}

// ---------------------------------------------------------------- mixer

#[derive(Params)]
pub struct MixerParams {
    #[id = "synon"]
    pub synth_on: BoolParam,
    #[id = "synlvl"]
    pub synth_level: FloatParam,
    #[id = "synpan"]
    pub synth_pan: FloatParam,
    #[id = "drumlvl"]
    pub drums_level: FloatParam,
    #[id = "drumpan"]
    pub drums_pan: FloatParam,
    #[id = "voxlvl"]
    pub vox_level: FloatParam,
    #[id = "voxpan"]
    pub vox_pan: FloatParam,
    #[id = "rmbpan"]
    pub rumble_pan: FloatParam,
    #[id = "percfx"]
    pub perc_fx: FloatParam,
    #[id = "limit"]
    pub safety: BoolParam,
}

impl Default for MixerParams {
    fn default() -> Self {
        Self {
            synth_on: BoolParam::new("Synth Layer On", true),
            synth_level: level("Synth Layer Level", 1.0),
            synth_pan: bipolar("Synth Layer Pan", 0.0),
            drums_level: level("Drums Bus Level", 1.0),
            drums_pan: bipolar("Drums Bus Pan", 0.0),
            vox_level: level("Vocal Bus Level", 1.0),
            vox_pan: bipolar("Vocal Bus Pan", 0.0),
            rumble_pan: bipolar("Rumble Pan", 0.0),
            perc_fx: percent("Perc/Reso > FX Send", 0.35),
            safety: BoolParam::new("Output Safety Clip", true),
        }
    }
}

// ---------------------------------------------------------------- the whole expansion

#[derive(Params)]
pub struct XParams {
    #[nested(id_prefix = "k", group = "Kick Designer")]
    pub kick: KickParams,
    #[nested(id_prefix = "rb", group = "Rumble")]
    pub rumble: RumbleParams,
    #[nested(id_prefix = "rs", group = "Physical Resonator")]
    pub reso: ResoParams,
    #[nested(id_prefix = "tr", group = "Transient Designer")]
    pub transient: TransientParams,
    #[nested(id_prefix = "sh", group = "Sub Harmonic")]
    pub subharm: SubHarmParams,
    #[nested(id_prefix = "wf", group = "Wavefolder")]
    pub fold: FoldParams,
    #[nested(id_prefix = "mt", group = "Metallic")]
    pub metal: MetalParams,
    #[nested(id_prefix = "pc", group = "Percussion")]
    pub perc: PercParams,
    #[nested(array, group = "Perc Lane")]
    pub perc_lanes: [PercLaneParams; PERC_LANES],
    #[nested(array, group = "Mod Lane")]
    pub lanes: [LaneParams; MOD_LANES],
    #[nested(id_prefix = "ev", group = "Evolution")]
    pub evolve: EvolveParams,
    #[nested(id_prefix = "ac", group = "Accent")]
    pub accent: AccentParams,
    #[nested(id_prefix = "vx", group = "Vocal")]
    pub vox: VoxParams,
    #[nested(array, group = "Vocal Layer")]
    pub vox_layers: [VoxLayerParams; VOX_LAYERS],
    #[nested(id_prefix = "vs", group = "Vocal Sequencer")]
    pub vox_seq: VoxSeqParams,
    #[nested(id_prefix = "rt", group = "Ritual")]
    pub ritual: RitualParams,
    #[nested(array, group = "Mod Matrix")]
    pub matrix: [MatrixSlot; MATRIX_SLOTS],
    #[nested(array, group = "Motion Recorder")]
    pub motion: [MotionRecParams; MOTION_SLOTS],
    #[nested(id_prefix = "gr", group = "Granular")]
    pub granular: GranularParams,
    #[nested(id_prefix = "sf", group = "Spectral Freeze")]
    pub freeze: FreezeParams,
    #[nested(id_prefix = "mb", group = "Multiband Drive")]
    pub mbdrive: MbDriveParams,
    #[nested(id_prefix = "sm", group = "Stereo Motion")]
    pub stereo: StereoMotionParams,
    #[nested(id_prefix = "mx", group = "Mixer")]
    pub mixer: MixerParams,
    #[id = "morph"]
    pub morph: FloatParam,
}

impl Default for XParams {
    fn default() -> Self {
        Self {
            kick: KickParams::default(),
            rumble: RumbleParams::default(),
            reso: ResoParams::default(),
            transient: TransientParams::default(),
            subharm: SubHarmParams::default(),
            fold: FoldParams::default(),
            metal: MetalParams::default(),
            perc: PercParams::default(),
            perc_lanes: std::array::from_fn(PercLaneParams::new),
            lanes: std::array::from_fn(LaneParams::new),
            evolve: EvolveParams::default(),
            accent: AccentParams::default(),
            vox: VoxParams::default(),
            vox_layers: std::array::from_fn(VoxLayerParams::new),
            vox_seq: VoxSeqParams::default(),
            ritual: RitualParams::default(),
            matrix: std::array::from_fn(MatrixSlot::new),
            motion: std::array::from_fn(MotionRecParams::new),
            granular: GranularParams::default(),
            freeze: FreezeParams::default(),
            mbdrive: MbDriveParams::default(),
            stereo: StereoMotionParams::default(),
            mixer: MixerParams::default(),
            morph: percent("Preset Morph", 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_counts_match_constants() {
        assert_eq!(ModDest::variants().len(), N_DEST);
        assert_eq!(ModSource::variants().len(), N_SOURCE);
    }
}
