# Stampede

A synth and sound-design instrument (VST3 + CLAP) for FL Studio, built for groove, hardgroove,
tribal, hypnotic and industrial techno, with the sounds new-school US rap uses too (rage supersaws,
distorted leads, gliding 808s).

Next to the synth it has its own kick designer, rumble engine, tribal percussion with a
polyrhythmic sequencer, physical resonators, a formant vocal engine for chants and vowel pulses,
four modulation lanes with pattern evolution, a modulation matrix, and texture effects (granular,
spectral freeze, wavefolder, metallic frequency shifter, multiband drive).

Everything rhythmic locks to FL Studio's project tempo: the trance gate, the pitch sequencer, the
sidechain pump, the LFOs, the phaser and the delay. You can switch to a manual BPM at any time.

![Sound page](docs/sound.png)

![Groove page](docs/groove.png)

![Kick page](docs/kick.png)

![Percussion page](docs/perc.png)

![Vocal page](docs/vox.png)

![Sequencer lanes](docs/seq.png)

## What's inside

**Sound**
- Two oscillators: sine, triangle, saw, square (pulse width), metal, fold and bell waves, each with a
  shape control, up to 7 unison voices with detune and stereo spread, start phase, phase randomise
  and phase retrigger.
- FM (A into B), ring mod, a sub oscillator and coloured noise.
- Filter: LP 12, LP 24, Acid (303-style), HP 12, BP 12 and notch, with drive, key tracking,
  envelope amount, velocity and accent.
- Separate filter and amp envelopes, a pitch envelope for kicks, toms and zaps.
- Poly, mono and legato voice modes, glide, chord memory (fifths, minor 7, minor 9, dub minor,
  fourths and more).

**Groove**
- 16-step trance gate with depth, length, smoothing and swing.
- 16-step pitch sequencer (±24 semitones per step) with glide: hold one key and a pattern plays.
- Sidechain pump: synced to the beat, from an external kick, or both.
- Two LFOs with tempo-synced divisions (including dotted and triplet), ten destinations.

**FX**: drive (soft, hard, fold, bitcrush, rectify, 808 clip), phaser, ping-pong delay, reverb,
stereo width.

**Kick** (KICK page)
- Kick designer with four layers that share one pitch sweep and start phase: sub, body (5 waves,
  resonance), transient blip and noise/click, each with level, tuning, decay and drive.
- Pitch envelope amount / decay / curve, attack-hold-decay with tail, saturation and 6
  distortion types (2x oversampled), start phase, key tracking.
- Character models: deep, punchy, hard, industrial, hollow, metallic, organic, with an amount.
- Triggers from MIDI, an internal tempo-locked four-on-the-floor, or percussion lane 1.
- Rumble engine: kick (or sidechain input, synth, or its own pulse) into distortion, a long
  reverb with feedback, low/high-pass with resonance, low-end emphasis, texture, noise,
  compression, width, a pump on every kick, and synced pitch / filter / feedback / volume movement.
  A low/high split keeps the sub mono and clean.
- Sub harmonic generator: an octave (or fifth, or two octaves) under the synth, the kick, a fixed
  note or a tracked input, phase-locked to the hits.

**Percussion** (PERC page)
- Six lanes of synthesized percussion: conga, bongo, tom, hand drum, frame drum, taiko, rim,
  woodblock, shaker, clave, metal and organic impact, with tune, decay, tone, level and pan.
- Each lane has its own length (1-32) and rate, so lanes run in polyrhythm. Per step: velocity,
  accent, chance, ratchets (1-4) and microtiming. Pattern, Euclid (hits + rotation) and Random
  modes, swing, humanize, and variation with ghost notes.
- Your own samples on any lane (WAV, AIFF, FLAC, MP3, Ogg; mono or stereo, up to 30 s): replace
  the synthesized instrument or layer the two with the Mix knob. The lane's tune, decay and tone
  repitch, shorten and filter the sample; start point and reverse per lane.
- Physical resonator: membrane, metal plate, metal bar, tube, string, drumhead, hollow body and
  resonant surface models (up to 12 modes) with damping, stiffness, material, inharmonicity and
  brightness, excited by MIDI, percussion hits, the kick, or another sound.

**Vocal** (VOX page)
- Formant synthesis: a glottal pulse with breath, roughness and nasality through five formants
  from measured vowel data. A continuous character control goes from masculine through
  androgynous to feminine. Vowel morphing A-E-I-O-U on an XY pad, tract size, formant shift,
  vibrato and formant modulation. It makes vowels and chants, not words.
- Two layers, each with pitch, formants, vowel, character, breath, intensity, envelope, pan
  and up to four choir voices.
- Vocal sequencer with vowel, pitch, formant, breath and roughness per step.
- Ritual engine: deep chant, shout, breath, vowel pulse, call & response and stab styles,
  percussion hits that fire vocal events, accent cycles, organic timing and 3-against-4 modulation.
- External mode imposes the vowels on the sidechain input.

**Sequencer lanes and modulation** (SEQ and MOD pages)
- Four modulation lanes, each assignable to 45 destinations (filter, pitch, shape, FM, drive,
  sends, width, formants, vowel, breath, kick, rumble, resonator, fold, grains...), each with its
  own length, rate, depth, Euclid / Random modes and per-step value, chance, gate, ratchet and slide.
- Pattern evolution every 1-16 bars with amount, mutation, stability and seed. It is seeded, so
  the song plays back the same every time. Keep an evolved version or restore the original.
- Accent engine: accents from velocity, lanes, percussion or the vocal sequencer push volume,
  cutoff, drive, pitch, transients, FM, vocal intensity, breath and resonance together.
- Modulation matrix: 8 slots, 22 sources (LFOs, envelopes, lanes, accent, random, evolution,
  envelope followers, kick, percussion hits, motion recordings...) with bipolar depth.
- Motion recorder: perform a movement on a pad while the song plays; it loops in time (1-8 bars,
  optional quantize) and drives any destination.
- Preset morph between two captured sounds (A/B), sound variation with module selection, locks,
  undo and eight compare slots, and four pattern memories.

**Shape and space** (SHAPE and SPACE pages)
- Transient designer that reacts to the signal (attack, sustain, punch, body, softness,
  saturation, frequency focus).
- Industrial wavefolder (2x oversampled) with symmetry, bias, feedback, pre/post filter.
- Metallic frequency shifter: Hilbert frequency shift, ring mod, FM and inharmonic comb resonance.
- Multiband drive (3 bands, Linkwitz-Riley crossovers, 2x oversampled) that leaves the sub alone.
- Granular texture (grain size, density, position, pitch and their randomness, direction,
  freeze, feedback, tempo sync) and spectral freeze (capture, decay, pitch shift, blur, focus).
- Stereo motion: auto-pan, stereo rotation, width wobble and random drift, with the lows kept mono.
- A mixer for the synth, drums and vocal buses, and an output safety clip.

The transient designer, wavefolder and metallic shifter can sit on the synth, the drums, the vocal
or the whole mix. Every module can be switched off, and switched-off modules use no CPU.

**Interface**: every module has an on/off switch and a lit tile in the bottom rack that animates
with what the module is doing right now. The gate and sequencer steps light up as they play,
envelopes show their live level, the filter curve follows the modulated cutoff, the sidechain
display shows the pump in time, and a keyboard shows the notes you're holding.

## Presets

| Category | Presets |
| --- | --- |
| Groove | Rolling Groove Bass, Hypno Stab, Dub Chord Groove, Groove Pluck Loop, Bouncy Organ, Sub Reinforced Bass |
| Hardgroove | Hardgroove Stab, Rumble Engine, Acid Groove 303, Distorted Loop Lead, Metal Ping, Peak Time Saw |
| Tribal | Tribal Tom, Bongo Slap, Log Drum, Ritual Pluck, Tribal Perc Loop |
| Kick & Rumble | Deep Hypno Kick, Punchy Groove Kick, Industrial Kick, Hollow Tribal Kick, Rumble Kick 4x4, Hypnotic Rumble |
| Percussion | Tribal Kit Groove, Ritual Drums, Metal Workshop, Euclid Polyrhythm, Moving Hands |
| Vocal / Ritual | Ritual Chant, Vowel Pulse Groove, Call & Response, Drum-Triggered Stabs, Breath Spirits |
| Textures | Granular Haze, Frozen Metal, Folded Industrial Lead, Evolving Hypno Lanes |
| Rage / New School | Rage Supersaw, Dark Distorted Lead, 808 Glide, Bell Lead, Hyper Pluck, Dark Pad |
| Utility | Init, Pumping Trance Gate |

Click the preset name at the top to open the browser. Save your own sounds there; they go in the
**User** category (right-click a user preset to delete it). User presets are JSON files in
`%APPDATA%\Stampede\Presets` on Windows, `~/Library/Application Support/Stampede/Presets` on macOS
and `~/.config/Stampede/Presets` on Linux. Your project in FL Studio always remembers the exact
sound, whether or not it came from a preset.

## Install

Download the zip for your system from the [latest release](https://github.com/GPTmadeit/stampede/releases/latest).

**Windows**: unzip, then copy `Stampede.vst3` to `C:\Program Files\Common Files\VST3` and
`Stampede.clap` to `C:\Program Files\Common Files\CLAP`. In FL Studio open
*Options > Manage plugins*, press *Find installed plugins*, and Stampede shows up under
Generators.

**macOS**: copy `Stampede.vst3` to `~/Library/Audio/Plug-Ins/VST3` and `Stampede.clap` to
`~/Library/Audio/Plug-Ins/CLAP`. The build isn't notarised, so run
`xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/Stampede.vst3` (and the same for the
CLAP) once before scanning.

**Linux**: copy them to `~/.vst3` and `~/.clap`.

## Using it

- **Knobs**: drag up and down, hold Shift for fine moves, scroll to nudge, double-click to reset.
  Every control can be automated in FL Studio.
- **Tempo**: the tempo box in the header shows the BPM in use. *SYNC FL* follows the project; click
  it to switch to *MANUAL* and type or drag your own BPM.
- **Gate**: click steps to toggle them, right-click to fill or clear the whole row.
- **Pitch sequencer**: drag bars up and down, double-click to reset a step.
- **Steps** (percussion, lanes, vocal sequencer): click a step to switch it, right-click for an
  accent, Ctrl/Alt-click to lock it (Random mode and evolution leave locked steps alone). Pick a
  property tab under the grid (velocity, chance, ratchet, timing, gate, vowel...) and draw across
  the bars. The sequencers and the internal kick run while FL Studio plays, or while you hold a key.
- **Samples on a lane**: drag a file from FL Studio's browser (or Explorer / Finder) onto a lane
  row, or onto the SAMPLE panel for the selected lane. Drag several files, or a whole folder, and
  they fill that lane and the ones below it. Or select the lane (click its dot), press *Load...*
  in the SAMPLE panel and pick a file. *<* and *>* step through the other files in that folder, *Play* or a click on the
  waveform plays the lane once, dragging on the waveform moves the start point. Mix at 100% plays
  only the sample, 50% layers it with the instrument, 0% switches it off. A square dot marks
  lanes that play a sample. The project and your saved presets store the file's location, not the
  audio, so if you move or rename the file the lane goes back to its instrument and the panel
  shows "file not found": load it again from its new place.
- **Percussion from the keyboard**: switch on *MIDI 60-65* and notes 60-65 (C5-F5 in FL Studio)
  play lanes 1-6.
- **Sidechain from a real kick**: set the sidechain mode to *External input* (or *Both*), then in
  FL Studio route the kick's mixer track to Stampede's mixer track as a sidechain and select it as
  the plugin's sidechain input in the wrapper's processing settings. *Synced (internal)* needs no
  routing at all. *Internal kick* ducks on every hit of Stampede's own kick (the kick itself
  stays dry).

## Updates

Stampede checks GitHub for a new release when it opens (you can turn this off under the gear icon).
When there is one, an *Update* button appears in the header. It downloads the release, verifies its
checksum, replaces the installed plugin files, and the new version loads the next time FL Studio
starts. If the plugin folder needs admin rights (Program Files), close FL Studio and copy the new
files in by hand instead.

## Building

```sh
cargo xtask bundle stampede --release      # target/bundled/Stampede.{vst3,clap}
cargo test
cargo run -p render --release -- target/bundled/Stampede.clap   # Linux: render every preset, check tempo lock
cargo run --release --features standalone -- --backend dummy   # UI without a DAW
```

## Credits

Built with [nih-plug](https://github.com/robbert-vdh/nih-plug) and [egui](https://github.com/emilk/egui).
`vendor/egui-baseview` is [egui-baseview](https://github.com/BillyDM/egui-baseview) (MIT) with file
drag and drop added.
Licensed under the GPL-3.0-or-later (required by the VST3 bindings).
