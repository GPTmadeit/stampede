use nih_plug::prelude::*;
use std::sync::Arc;

pub mod dsp;
pub mod editor;
pub mod engines;
pub mod modbus;
pub mod params;
pub mod patterns;
pub mod presets;
pub mod samples;
pub mod seq;
pub mod shared;
pub mod synth;
pub mod update;
pub mod xparams;

use params::StampedeParams;
use shared::Shared;
use synth::Engine;

/// Longest stretch rendered without checking for new events.
const MAX_BLOCK: usize = 64;

pub struct Stampede {
    params: Arc<StampedeParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    aux_mono: Vec<f32>,
}

impl Default for Stampede {
    fn default() -> Self {
        Self {
            params: Arc::new(StampedeParams::default()),
            shared: Arc::new(Shared::default()),
            engine: None,
            aux_mono: Vec::new(),
        }
    }
}

impl Plugin for Stampede {
    const NAME: &'static str = "Stampede";
    const VENDOR: &'static str = "GPTmadeit";
    const URL: &'static str = env!("CARGO_PKG_REPOSITORY");
    const EMAIL: &'static str = "jaccrafting@gmail.com";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: None,
            main_output_channels: NonZeroU32::new(2),
            aux_input_ports: &[new_nonzero_u32(2)],
            names: PortNames {
                layout: Some("Stereo + Sidechain"),
                main_input: None,
                main_output: Some("Output"),
                aux_inputs: &["Sidechain"],
                aux_outputs: &[],
            },
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: None,
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
    ];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.shared
            .sample_rate
            .store(config.sample_rate, std::sync::atomic::Ordering::Relaxed);
        // Decode the samples the (possibly just restored) state names. Unchanged lanes are kept.
        self.shared.samples.sync(&self.params.perc_samples.read());
        self.engine = Some(Engine::new(self.params.clone(), self.shared.clone(), config.sample_rate));
        self.aux_mono = vec![0.0; config.max_buffer_size as usize];
        update::cleanup_old_binaries();
        true
    }

    fn reset(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(engine) = self.engine.as_mut() else {
            return ProcessStatus::Normal;
        };
        let transport = context.transport();
        engine.set_transport(transport.tempo, transport.playing, transport.pos_beats());

        let num_samples = buffer.samples();
        let have_aux = match aux.inputs.first_mut() {
            Some(sc) if sc.samples() == num_samples && num_samples <= self.aux_mono.len() => {
                let chans = sc.as_slice_immutable();
                let nch = chans.len().max(1) as f32;
                for i in 0..num_samples {
                    self.aux_mono[i] = chans.iter().map(|c| c[i]).sum::<f32>() / nch;
                }
                true
            }
            _ => false,
        };

        let out = buffer.as_slice();
        let (left, rest) = out.split_at_mut(1);
        let left = &mut left[0][..];
        let right = &mut rest[0][..];

        let mut next_event = context.next_event();
        let mut pos = 0;
        while pos < num_samples {
            while let Some(event) = next_event {
                if event.timing() as usize > pos {
                    break;
                }
                match event {
                    // CLAP hosts may send key -1 (a wildcard), which arrives here as 255.
                    NoteEvent::NoteOn { note, velocity, voice_id, channel, .. } if note <= 127 => {
                        engine.note_on(note, velocity, voice_id, channel)
                    }
                    NoteEvent::NoteOff { note, voice_id, .. } | NoteEvent::Choke { note, voice_id, .. } => {
                        if note <= 127 {
                            engine.note_off(note, voice_id)
                        } else {
                            engine.all_notes_off()
                        }
                    }
                    NoteEvent::MidiPitchBend { value, .. } => engine.pitch_bend(value),
                    NoteEvent::MidiCC { cc, value, .. } => match cc {
                        1 => engine.mod_wheel(value),
                        120 | 123 => engine.all_notes_off(),
                        _ => {}
                    },
                    _ => {}
                }
                next_event = context.next_event();
            }
            let end = match next_event {
                Some(e) => (e.timing() as usize).clamp(pos + 1, num_samples),
                None => num_samples,
            }
            .min(pos + MAX_BLOCK);
            let aux_slice = if have_aux { Some(&self.aux_mono[pos..end]) } else { None };
            engine.render(&mut left[pos..end], &mut right[pos..end], aux_slice);
            pos = end;
        }

        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Stampede {
    const CLAP_ID: &'static str = "com.gptmadeit.stampede";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Groove, hardgroove, tribal techno and rage synth with gate, sidechain and pitch sequencing");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for Stampede {
    const VST3_CLASS_ID: [u8; 16] = *b"StampedeSynthGPT";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

nih_export_clap!(Stampede);
nih_export_vst3!(Stampede);
