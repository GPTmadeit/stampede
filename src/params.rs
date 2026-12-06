use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::Arc;

pub const NUM_STEPS: usize = 16;

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum VoiceMode {
    Poly,
    Mono,
    Legato,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum TempoSource {
    #[name = "Host (FL Studio)"]
    Host,
    Manual,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum ChordType {
    Off,
    #[name = "Fifth"]
    Fifth,
    Octave,
    Minor,
    Major,
    #[name = "Minor 7"]
    Minor7,
    #[name = "Minor 9"]
    Minor9,
    #[name = "Major 7"]
    Major7,
    #[name = "Sus 2"]
    Sus2,
    #[name = "Sus 4"]
    Sus4,
    #[name = "Dub Minor"]
    DubMinor,
    #[name = "Fourths"]
    Fourths,
}

impl ChordType {
    /// Semitone offsets of the extra notes (the root, 0, is always played).
    pub fn intervals(self) -> &'static [i32] {
        match self {
            ChordType::Off => &[0],
            ChordType::Fifth => &[0, 7],
            ChordType::Octave => &[0, 12],
            ChordType::Minor => &[0, 3, 7],
            ChordType::Major => &[0, 4, 7],
            ChordType::Minor7 => &[0, 3, 7, 10],
            ChordType::Minor9 => &[0, 3, 7, 10, 14],
            ChordType::Major7 => &[0, 4, 7, 11],
            ChordType::Sus2 => &[0, 2, 7],
            ChordType::Sus4 => &[0, 5, 7],
            ChordType::DubMinor => &[0, 7, 10, 15],
            ChordType::Fourths => &[0, 5, 10],
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
    #[name = "Metal"]
    Metal,
    #[name = "Fold"]
    Fold,
    #[name = "Bell"]
    Bell,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum SubWave {
    Sine,
    Triangle,
    Square,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum FilterType {
    #[name = "LP 12"]
    Lp12,
    #[name = "LP 24"]
    Lp24,
    #[name = "Acid"]
    Acid,
    #[name = "HP 12"]
    Hp12,
    #[name = "BP 12"]
    Bp12,
    Notch,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum LfoShape {
    Sine,
    Triangle,
    #[name = "Saw Up"]
    SawUp,
    #[name = "Saw Down"]
    SawDown,
    Square,
    #[name = "S&H"]
    SampleHold,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum LfoDest {
    Cutoff,
    Pitch,
    #[name = "Osc B Pitch"]
    OscBPitch,
    #[name = "Pulse Width"]
    PulseWidth,
    Shape,
    #[name = "FM Amount"]
    Fm,
    Resonance,
    Volume,
    Pan,
    Drive,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Division {
    #[name = "1/32"]
    D32,
    #[name = "1/16T"]
    D16T,
    #[name = "1/16"]
    D16,
    #[name = "1/16D"]
    D16D,
    #[name = "1/8T"]
    D8T,
    #[name = "1/8"]
    D8,
    #[name = "1/8D"]
    D8D,
    #[name = "1/4T"]
    D4T,
    #[name = "1/4"]
    D4,
    #[name = "1/4D"]
    D4D,
    #[name = "1/2"]
    D2,
    #[name = "1 Bar"]
    Bar1,
    #[name = "2 Bars"]
    Bar2,
    #[name = "4 Bars"]
    Bar4,
}

impl Division {
    /// Length in quarter-note beats.
    pub fn beats(self) -> f64 {
        match self {
            Division::D32 => 0.125,
            Division::D16T => 1.0 / 6.0,
            Division::D16 => 0.25,
            Division::D16D => 0.375,
            Division::D8T => 1.0 / 3.0,
            Division::D8 => 0.5,
            Division::D8D => 0.75,
            Division::D4T => 2.0 / 3.0,
            Division::D4 => 1.0,
            Division::D4D => 1.5,
            Division::D2 => 2.0,
            Division::Bar1 => 4.0,
            Division::Bar2 => 8.0,
            Division::Bar4 => 16.0,
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum SidechainMode {
    #[name = "Synced (internal)"]
    Internal,
    #[name = "External input"]
    External,
    Both,
    #[name = "Internal kick"]
    Kick,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum DriveType {
    Soft,
    Hard,
    Fold,
    #[name = "Bitcrush"]
    Crush,
    Rectify,
    #[name = "808 Clip"]
    Clip808,
}

pub(crate) fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

pub(crate) fn bipolar(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: -1.0, max: 1.0 })
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

pub(crate) fn time_ms(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min,
            max,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_value_to_string(Arc::new(|v| {
        if v >= 1000.0 {
            format!("{:.2} s", v / 1000.0)
        } else {
            format!("{v:.1} ms")
        }
    }))
    .with_string_to_value(Arc::new(|s| {
        let s = s.trim().to_lowercase();
        if let Some(ms) = s.strip_suffix("ms") {
            ms.trim().parse().ok()
        } else if let Some(sec) = s.strip_suffix('s') {
            sec.trim().parse::<f32>().ok().map(|x| x * 1000.0)
        } else {
            s.parse().ok()
        }
    }))
}

pub(crate) fn level(name: &str, default: f32) -> FloatParam {
    percent(name, default)
}

#[derive(Params)]
pub struct OscParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "wave"]
    pub wave: EnumParam<Wave>,
    #[id = "oct"]
    pub octave: IntParam,
    #[id = "semi"]
    pub semi: IntParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "pw"]
    pub pw: FloatParam,
    #[id = "shape"]
    pub shape: FloatParam,
    #[id = "uni"]
    pub unison: IntParam,
    #[id = "detune"]
    pub detune: FloatParam,
    #[id = "spread"]
    pub spread: FloatParam,
    #[id = "phase"]
    pub phase: FloatParam,
    #[id = "phrand"]
    pub phase_random: FloatParam,
    #[id = "retrig"]
    pub retrig: BoolParam,
}

impl OscParams {
    fn new(name: &str, on: bool, wave: Wave, level_default: f32) -> Self {
        Self {
            on: BoolParam::new(format!("{name} On"), on),
            wave: EnumParam::new(format!("{name} Wave"), wave),
            octave: IntParam::new(format!("{name} Octave"), 0, IntRange::Linear { min: -3, max: 3 }),
            semi: IntParam::new(format!("{name} Semi"), 0, IntRange::Linear { min: -12, max: 12 })
                .with_unit(" st"),
            fine: FloatParam::new(
                format!("{name} Fine"),
                0.0,
                FloatRange::Linear { min: -100.0, max: 100.0 },
            )
            .with_unit(" ct")
            .with_step_size(0.1),
            level: level(&format!("{name} Level"), level_default),
            pan: bipolar(&format!("{name} Pan"), 0.0),
            pw: FloatParam::new(
                format!("{name} Pulse Width"),
                0.5,
                FloatRange::Linear { min: 0.05, max: 0.95 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0))
            .with_string_to_value(formatters::s2v_f32_percentage()),
            shape: percent(&format!("{name} Shape"), 0.0),
            unison: IntParam::new(format!("{name} Unison"), 1, IntRange::Linear { min: 1, max: 7 }),
            detune: FloatParam::new(
                format!("{name} Detune"),
                15.0,
                FloatRange::Skewed { min: 0.0, max: 100.0, factor: 0.6 },
            )
            .with_unit(" ct")
            .with_step_size(0.1),
            spread: percent(&format!("{name} Stereo Spread"), 0.6),
            phase: FloatParam::new(
                format!("{name} Start Phase"),
                0.0,
                FloatRange::Linear { min: 0.0, max: 360.0 },
            )
            .with_unit("°")
            .with_step_size(1.0),
            phase_random: percent(&format!("{name} Phase Random"), 0.0),
            retrig: BoolParam::new(format!("{name} Phase Retrigger"), true),
        }
    }
}

#[derive(Params)]
pub struct EnvParams {
    #[id = "a"]
    pub attack: FloatParam,
    #[id = "d"]
    pub decay: FloatParam,
    #[id = "s"]
    pub sustain: FloatParam,
    #[id = "r"]
    pub release: FloatParam,
}

impl EnvParams {
    fn new(name: &str, a: f32, d: f32, s: f32, r: f32) -> Self {
        Self {
            attack: time_ms(&format!("{name} Attack"), a, 0.0, 10_000.0),
            decay: time_ms(&format!("{name} Decay"), d, 1.0, 10_000.0),
            sustain: percent(&format!("{name} Sustain"), s),
            release: time_ms(&format!("{name} Release"), r, 1.0, 10_000.0),
        }
    }
}

#[derive(Params)]
pub struct LfoParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "shape"]
    pub shape: EnumParam<LfoShape>,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<Division>,
    #[id = "hz"]
    pub rate_hz: FloatParam,
    #[id = "dest"]
    pub dest: EnumParam<LfoDest>,
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "retrig"]
    pub retrig: BoolParam,
    #[id = "phase"]
    pub phase: FloatParam,
}

impl LfoParams {
    fn new(name: &str, dest: LfoDest, div: Division) -> Self {
        Self {
            on: BoolParam::new(format!("{name} On"), false),
            shape: EnumParam::new(format!("{name} Shape"), LfoShape::Sine),
            sync: BoolParam::new(format!("{name} Tempo Sync"), true),
            division: EnumParam::new(format!("{name} Division"), div),
            rate_hz: FloatParam::new(
                format!("{name} Rate"),
                2.0,
                FloatRange::Skewed { min: 0.02, max: 40.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            dest: EnumParam::new(format!("{name} Destination"), dest),
            amount: bipolar(&format!("{name} Amount"), 0.3),
            retrig: BoolParam::new(format!("{name} Retrigger"), false),
            phase: FloatParam::new(
                format!("{name} Phase"),
                0.0,
                FloatRange::Linear { min: 0.0, max: 360.0 },
            )
            .with_unit("°")
            .with_step_size(1.0),
        }
    }
}

#[derive(Params)]
pub struct StepParams {
    #[id = "gate"]
    pub gate: BoolParam,
    #[id = "pitch"]
    pub pitch: IntParam,
}

impl StepParams {
    fn new(i: usize) -> Self {
        Self {
            gate: BoolParam::new(format!("Gate Step {}", i + 1), i % 2 == 0),
            pitch: IntParam::new(
                format!("Pitch Step {}", i + 1),
                0,
                IntRange::Linear { min: -24, max: 24 },
            )
            .with_unit(" st"),
        }
    }
}

#[derive(Params)]
pub struct StampedeParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    /// Name of the preset last loaded from the browser, shown in the header.
    #[persist = "preset-name"]
    pub preset_name: parking_lot::RwLock<String>,
    /// Step data of the sequencers and motion recordings (see `patterns.rs`).
    #[persist = "patterns"]
    pub patterns: parking_lot::RwLock<crate::patterns::Patterns>,
    /// Editor-only extras: evolution undo copy, pattern memories, morph A/B.
    #[persist = "gui-store"]
    pub gui_store: parking_lot::RwLock<crate::patterns::GuiStore>,
    /// File path of each percussion lane's sample.
    #[persist = "perc-samples"]
    pub perc_samples: parking_lot::RwLock<crate::samples::SampleSlots>,

    // ---- global ----
    #[id = "master"]
    pub master: FloatParam,
    #[id = "vmode"]
    pub voice_mode: EnumParam<VoiceMode>,
    #[id = "glide"]
    pub glide: FloatParam,
    #[id = "glidealw"]
    pub glide_always: BoolParam,
    #[id = "bend"]
    pub bend_range: IntParam,
    #[id = "velsens"]
    pub vel_sens: FloatParam,
    #[id = "chord"]
    pub chord: EnumParam<ChordType>,
    #[id = "tsrc"]
    pub tempo_source: EnumParam<TempoSource>,
    #[id = "bpm"]
    pub manual_bpm: FloatParam,
    #[id = "swing"]
    pub swing: FloatParam,

    // ---- oscillators ----
    #[nested(id_prefix = "oa", group = "Osc A")]
    pub osc_a: OscParams,
    #[nested(id_prefix = "ob", group = "Osc B")]
    pub osc_b: OscParams,
    #[id = "fm"]
    pub fm: FloatParam,
    #[id = "ring"]
    pub ring: FloatParam,
    #[id = "subon"]
    pub sub_on: BoolParam,
    #[id = "subwave"]
    pub sub_wave: EnumParam<SubWave>,
    #[id = "suboct"]
    pub sub_octave: IntParam,
    #[id = "sublvl"]
    pub sub_level: FloatParam,
    #[id = "noiseon"]
    pub noise_on: BoolParam,
    #[id = "noiselvl"]
    pub noise_level: FloatParam,
    #[id = "noisecol"]
    pub noise_color: FloatParam,

    // ---- pitch ----
    #[id = "penvon"]
    pub pitch_env_on: BoolParam,
    #[id = "penvamt"]
    pub pitch_env_amount: FloatParam,
    #[id = "penvdec"]
    pub pitch_env_decay: FloatParam,
    #[id = "pseqon"]
    pub pitch_seq_on: BoolParam,
    #[id = "pseqdiv"]
    pub pitch_seq_div: EnumParam<Division>,
    #[id = "pseqlen"]
    pub pitch_seq_len: IntParam,
    #[id = "pseqgl"]
    pub pitch_seq_glide: FloatParam,

    // ---- filter ----
    #[id = "fon"]
    pub filter_on: BoolParam,
    #[id = "ftype"]
    pub filter_type: EnumParam<FilterType>,
    #[id = "cutoff"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "fdrive"]
    pub filter_drive: FloatParam,
    #[id = "fkey"]
    pub key_track: FloatParam,
    #[id = "fenv"]
    pub filter_env_amount: FloatParam,
    #[id = "fvel"]
    pub filter_vel: FloatParam,
    #[id = "accent"]
    pub accent: FloatParam,

    #[nested(id_prefix = "fe", group = "Filter Envelope")]
    pub filter_env: EnvParams,
    #[nested(id_prefix = "ae", group = "Amp Envelope")]
    pub amp_env: EnvParams,

    // ---- modulation ----
    #[nested(id_prefix = "l1", group = "LFO 1")]
    pub lfo1: LfoParams,
    #[nested(id_prefix = "l2", group = "LFO 2")]
    pub lfo2: LfoParams,

    // ---- gate ----
    #[id = "gon"]
    pub gate_on: BoolParam,
    #[id = "gdiv"]
    pub gate_div: EnumParam<Division>,
    #[id = "gdepth"]
    pub gate_depth: FloatParam,
    #[id = "glen"]
    pub gate_length: FloatParam,
    #[id = "gsmooth"]
    pub gate_smooth: FloatParam,
    #[id = "gsteps"]
    pub gate_steps: IntParam,

    #[nested(array, group = "Steps")]
    pub steps: [StepParams; NUM_STEPS],

    // ---- sidechain ----
    #[id = "scon"]
    pub sc_on: BoolParam,
    #[id = "scmode"]
    pub sc_mode: EnumParam<SidechainMode>,
    #[id = "scdepth"]
    pub sc_depth: FloatParam,
    #[id = "scdiv"]
    pub sc_div: EnumParam<Division>,
    #[id = "screl"]
    pub sc_release: FloatParam,
    #[id = "sccurve"]
    pub sc_curve: FloatParam,
    #[id = "schold"]
    pub sc_hold: FloatParam,
    #[id = "scthr"]
    pub sc_threshold: FloatParam,

    // ---- fx ----
    #[id = "drvon"]
    pub drive_on: BoolParam,
    #[id = "drvtype"]
    pub drive_type: EnumParam<DriveType>,
    #[id = "drvamt"]
    pub drive_amount: FloatParam,
    #[id = "drvtone"]
    pub drive_tone: FloatParam,
    #[id = "drvmix"]
    pub drive_mix: FloatParam,

    #[id = "phson"]
    pub phaser_on: BoolParam,
    #[id = "phsdiv"]
    pub phaser_div: EnumParam<Division>,
    #[id = "phsdepth"]
    pub phaser_depth: FloatParam,
    #[id = "phsfb"]
    pub phaser_feedback: FloatParam,
    #[id = "phsstages"]
    pub phaser_stages: IntParam,
    #[id = "phsmix"]
    pub phaser_mix: FloatParam,

    #[id = "dlyon"]
    pub delay_on: BoolParam,
    #[id = "dlydiv"]
    pub delay_div: EnumParam<Division>,
    #[id = "dlyfb"]
    pub delay_feedback: FloatParam,
    #[id = "dlymix"]
    pub delay_mix: FloatParam,
    #[id = "dlypp"]
    pub delay_pingpong: BoolParam,
    #[id = "dlytone"]
    pub delay_tone: FloatParam,

    #[id = "rvbon"]
    pub reverb_on: BoolParam,
    #[id = "rvbsize"]
    pub reverb_size: FloatParam,
    #[id = "rvbdamp"]
    pub reverb_damp: FloatParam,
    #[id = "rvbmix"]
    pub reverb_mix: FloatParam,
    #[id = "rvblow"]
    pub reverb_lowcut: FloatParam,
    #[id = "width"]
    pub width: FloatParam,

    // ---- expansion engines (kick, rumble, resonator, percussion, vocal, lanes, matrix, fx)
    #[nested]
    pub x: crate::xparams::XParams,
}

impl Default for StampedeParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(crate::editor::WIDTH, crate::editor::HEIGHT),
            preset_name: parking_lot::RwLock::new("Init".to_string()),
            patterns: parking_lot::RwLock::new(crate::patterns::Patterns::default()),
            gui_store: parking_lot::RwLock::new(crate::patterns::GuiStore::default()),
            perc_samples: parking_lot::RwLock::new(crate::samples::SampleSlots::default()),

            master: FloatParam::new(
                "Master",
                util::db_to_gain(-6.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-36.0),
                    max: util::db_to_gain(6.0),
                    factor: FloatRange::gain_skew_factor(-36.0, 6.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            voice_mode: EnumParam::new("Voice Mode", VoiceMode::Poly),
            glide: time_ms("Glide", 0.0, 0.0, 2000.0),
            glide_always: BoolParam::new("Glide Always", false),
            bend_range: IntParam::new("Bend Range", 2, IntRange::Linear { min: 0, max: 24 })
                .with_unit(" st"),
            vel_sens: percent("Velocity Sensitivity", 0.5),
            chord: EnumParam::new("Chord", ChordType::Off),
            tempo_source: EnumParam::new("Tempo Source", TempoSource::Host),
            manual_bpm: FloatParam::new(
                "Manual BPM",
                140.0,
                FloatRange::Linear { min: 40.0, max: 240.0 },
            )
            .with_step_size(0.1)
            .with_unit(" BPM"),
            swing: percent("Swing", 0.0),

            osc_a: OscParams::new("Osc A", true, Wave::Saw, 0.8),
            osc_b: OscParams::new("Osc B", false, Wave::Square, 0.6),
            fm: percent("FM A>B", 0.0),
            ring: percent("Ring Mod", 0.0),
            sub_on: BoolParam::new("Sub On", false),
            sub_wave: EnumParam::new("Sub Wave", SubWave::Sine),
            sub_octave: IntParam::new("Sub Octave", -1, IntRange::Linear { min: -2, max: 0 }),
            sub_level: level("Sub Level", 0.6),
            noise_on: BoolParam::new("Noise On", false),
            noise_level: level("Noise Level", 0.2),
            noise_color: percent("Noise Color", 0.7),

            pitch_env_on: BoolParam::new("Pitch Env On", false),
            pitch_env_amount: FloatParam::new(
                "Pitch Env Amount",
                12.0,
                FloatRange::Linear { min: -48.0, max: 48.0 },
            )
            .with_step_size(0.1)
            .with_unit(" st"),
            pitch_env_decay: time_ms("Pitch Env Decay", 60.0, 1.0, 4000.0),
            pitch_seq_on: BoolParam::new("Pitch Seq On", false),
            pitch_seq_div: EnumParam::new("Pitch Seq Division", Division::D16),
            pitch_seq_len: IntParam::new("Pitch Seq Length", 16, IntRange::Linear { min: 1, max: 16 }),
            pitch_seq_glide: time_ms("Pitch Seq Glide", 0.0, 0.0, 500.0),

            filter_on: BoolParam::new("Filter On", true),
            filter_type: EnumParam::new("Filter Type", FilterType::Lp24),
            cutoff: FloatParam::new(
                "Cutoff",
                8000.0,
                FloatRange::Skewed { min: 20.0, max: 20_000.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(0))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            resonance: percent("Resonance", 0.15),
            filter_drive: percent("Filter Drive", 0.0),
            key_track: percent("Key Tracking", 0.3),
            filter_env_amount: bipolar("Filter Env Amount", 0.0),
            filter_vel: percent("Velocity > Cutoff", 0.0),
            accent: percent("Accent", 0.0),

            filter_env: EnvParams::new("Filter Env", 1.0, 250.0, 0.0, 200.0),
            amp_env: EnvParams::new("Amp Env", 2.0, 300.0, 1.0, 150.0),

            lfo1: LfoParams::new("LFO 1", LfoDest::Cutoff, Division::Bar1),
            lfo2: LfoParams::new("LFO 2", LfoDest::Pitch, Division::D8),

            gate_on: BoolParam::new("Gate On", false),
            gate_div: EnumParam::new("Gate Division", Division::D16),
            gate_depth: percent("Gate Depth", 1.0),
            gate_length: percent("Gate Length", 0.6),
            gate_smooth: time_ms("Gate Smooth", 3.0, 0.5, 100.0),
            gate_steps: IntParam::new("Gate Length (steps)", 16, IntRange::Linear { min: 1, max: 16 }),
            steps: std::array::from_fn(StepParams::new),

            sc_on: BoolParam::new("Sidechain On", false),
            sc_mode: EnumParam::new("Sidechain Mode", SidechainMode::Internal),
            sc_depth: percent("Sidechain Depth", 0.8),
            sc_div: EnumParam::new("Sidechain Rate", Division::D4),
            sc_release: percent("Sidechain Release", 0.55),
            sc_curve: FloatParam::new("Sidechain Curve", 2.0, FloatRange::Linear { min: 0.3, max: 6.0 })
                .with_value_to_string(formatters::v2s_f32_rounded(2)),
            sc_hold: percent("Sidechain Hold", 0.0),
            sc_threshold: FloatParam::new(
                "Sidechain Threshold",
                -24.0,
                FloatRange::Linear { min: -60.0, max: 0.0 },
            )
            .with_unit(" dB")
            .with_step_size(0.1),

            drive_on: BoolParam::new("Drive On", false),
            drive_type: EnumParam::new("Drive Type", DriveType::Soft),
            drive_amount: percent("Drive Amount", 0.3),
            drive_tone: percent("Drive Tone", 0.7),
            drive_mix: percent("Drive Mix", 1.0),

            phaser_on: BoolParam::new("Phaser On", false),
            phaser_div: EnumParam::new("Phaser Rate", Division::Bar2),
            phaser_depth: percent("Phaser Depth", 0.7),
            phaser_feedback: percent("Phaser Feedback", 0.5),
            phaser_stages: IntParam::new("Phaser Stages", 6, IntRange::Linear { min: 2, max: 12 }),
            phaser_mix: percent("Phaser Mix", 0.5),

            delay_on: BoolParam::new("Delay On", false),
            delay_div: EnumParam::new("Delay Time", Division::D8D),
            delay_feedback: percent("Delay Feedback", 0.45),
            delay_mix: percent("Delay Mix", 0.25),
            delay_pingpong: BoolParam::new("Delay Ping-Pong", true),
            delay_tone: percent("Delay Tone", 0.5),

            reverb_on: BoolParam::new("Reverb On", false),
            reverb_size: percent("Reverb Size", 0.7),
            reverb_damp: percent("Reverb Damping", 0.5),
            reverb_mix: percent("Reverb Mix", 0.2),
            reverb_lowcut: FloatParam::new(
                "Reverb Low Cut",
                150.0,
                FloatRange::Skewed { min: 20.0, max: 2000.0, factor: FloatRange::skew_factor(-1.5) },
            )
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            width: FloatParam::new("Stereo Width", 1.0, FloatRange::Linear { min: 0.0, max: 2.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            x: crate::xparams::XParams::default(),
        }
    }
}
