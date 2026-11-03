# Stampede

A synth plugin (VST3 + CLAP) for FL Studio, built for groove, hardgroove and tribal techno, with the
sounds new-school US rap uses too (rage supersaws, distorted leads, gliding 808s).

Everything rhythmic locks to FL Studio's project tempo: the trance gate, the pitch sequencer, the
sidechain pump, the LFOs, the phaser and the delay. You can switch to a manual BPM at any time.

![Sound page](docs/sound.png)

![Groove page](docs/groove.png)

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

**Interface**: every module has an on/off switch and a lit tile in the bottom rack that animates
with what the module is doing right now. The gate and sequencer steps light up as they play,
envelopes show their live level, the filter curve follows the modulated cutoff, the sidechain
display shows the pump in time, and a keyboard shows the notes you're holding.

## Presets

| Category | Presets |
| --- | --- |
| Groove | Rolling Groove Bass, Hypno Stab, Dub Chord Groove, Groove Pluck Loop, Bouncy Organ |
| Hardgroove | Hardgroove Stab, Rumble Engine, Acid Groove 303, Distorted Loop Lead, Metal Ping, Peak Time Saw |
| Tribal | Tribal Tom, Bongo Slap, Log Drum, Ritual Pluck, Tribal Perc Loop |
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
- **Sidechain from a real kick**: set the sidechain mode to *External input* (or *Both*), then in
  FL Studio route the kick's mixer track to Stampede's mixer track as a sidechain and select it as
  the plugin's sidechain input in the wrapper's processing settings. *Synced (internal)* needs no
  routing at all.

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
Licensed under the GPL-3.0-or-later (required by the VST3 bindings).
