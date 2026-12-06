//! Minimal offline CLAP host used for testing the real plugin binary.
//!
//! `cargo run -p render --release -- <path/to/Stampede.clap> [out_dir]`
//!
//! Loads every factory preset through the plugin's state extension (the same path a DAW uses when
//! reopening a project), plays a short MIDI phrase with a running transport, writes a WAV per
//! preset and checks that the output is sane. It also verifies that tempo-synced modulation
//! follows the host BPM, and the manual BPM when the tempo source is set to manual.

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::clap_process;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use serde_json::Value;
use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use stampede::patterns::{Lane, Patterns};

const SR: f64 = 48_000.0;
const BLOCK: usize = 256;

unsafe extern "C" fn host_get_extension(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}
unsafe extern "C" fn host_noop(_: *const clap_host) {}

struct Events {
    list: Vec<clap_event_note>,
}

unsafe extern "C" fn ev_size(l: *const clap_input_events) -> u32 {
    (*((*l).ctx as *const Events)).list.len() as u32
}
unsafe extern "C" fn ev_get(l: *const clap_input_events, i: u32) -> *const clap_event_header {
    let ev = &*((*l).ctx as *const Events);
    &ev.list[i as usize].header
}
unsafe extern "C" fn out_push(_: *const clap_output_events, _: *const clap_event_header) -> bool {
    true
}

unsafe extern "C" fn ostream_write(s: *const clap_ostream, buf: *const c_void, size: u64) -> i64 {
    let v = &mut *((*s).ctx as *mut Vec<u8>);
    v.extend_from_slice(std::slice::from_raw_parts(buf as *const u8, size as usize));
    size as i64
}

struct ReadCursor {
    data: Vec<u8>,
    pos: usize,
}

unsafe extern "C" fn istream_read(s: *const clap_istream, buf: *mut c_void, size: u64) -> i64 {
    let c = &mut *((*s).ctx as *mut ReadCursor);
    let n = (c.data.len() - c.pos).min(size as usize);
    std::ptr::copy_nonoverlapping(c.data.as_ptr().add(c.pos), buf as *mut u8, n);
    c.pos += n;
    n as i64
}

struct Plugin {
    _lib: libloading::Library,
    _host: Box<clap_host>,
    plugin: *const clap_plugin,
    state: *const clap_plugin_state,
}

impl Plugin {
    unsafe fn load(path: &Path) -> Self {
        // On Linux a .clap is a plain shared object.
        let lib = libloading::Library::new(path).expect("load plugin");
        let entry: libloading::Symbol<*const clap_plugin_entry> = lib.get(b"clap_entry\0").expect("clap_entry");
        let entry = &**entry;
        let cpath = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        assert!((entry.init.unwrap())(cpath.as_ptr()));
        let factory = (entry.get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
        assert!(!factory.is_null());
        assert_eq!((*factory).get_plugin_count.unwrap()(factory), 1);
        let desc = (*factory).get_plugin_descriptor.unwrap()(factory, 0);
        let host = Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"stampede-render".as_ptr(),
            vendor: c"test".as_ptr(),
            url: c"".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(host_get_extension),
            request_restart: Some(host_noop),
            request_process: Some(host_noop),
            request_callback: Some(host_noop),
        });
        let plugin = (*factory).create_plugin.unwrap()(factory, &*host, (*desc).id);
        assert!(!plugin.is_null());
        assert!((*plugin).init.unwrap()(plugin));
        let state = (*plugin).get_extension.unwrap()(plugin, CLAP_EXT_STATE.as_ptr()) as *const clap_plugin_state;
        assert!(!state.is_null());
        assert!((*plugin).activate.unwrap()(plugin, SR, 1, BLOCK as u32));
        Plugin { _lib: lib, _host: host, plugin, state }
    }

    unsafe fn save(&self) -> Value {
        let mut buf: Vec<u8> = Vec::new();
        let os = clap_ostream { ctx: &mut buf as *mut _ as *mut c_void, write: Some(ostream_write) };
        assert!((*self.state).save.unwrap()(self.plugin, &os));
        // nih-plug writes a little-endian u64 length, then the JSON
        let len = u64::from_le_bytes(buf[..8].try_into().unwrap()) as usize;
        serde_json::from_slice(&buf[8..8 + len]).expect("state is json")
    }

    unsafe fn load_state(&self, v: &Value) {
        let json = serde_json::to_vec(v).unwrap();
        let mut data = (json.len() as u64).to_le_bytes().to_vec();
        data.extend_from_slice(&json);
        let mut cur = ReadCursor { data, pos: 0 };
        let is = clap_istream { ctx: &mut cur as *mut _ as *mut c_void, read: Some(istream_read) };
        assert!((*self.state).load.unwrap()(self.plugin, &is), "state load failed");
    }

    /// Renders `beats` beats at `bpm` with the transport running, playing `notes`
    /// (key, start beat, length beats, velocity).
    unsafe fn render(&self, bpm: f64, beats: f64, notes: &[(i16, f64, f64, f64)]) -> (Vec<f32>, Vec<f32>) {
        let p = self.plugin;
        (*p).reset.unwrap()(p);
        assert!((*p).start_processing.unwrap()(p));
        let total = (beats * 60.0 / bpm * SR) as usize;
        let mut out_l = vec![0.0f32; total];
        let mut out_r = vec![0.0f32; total];
        let mut bl = vec![0.0f32; BLOCK];
        let mut br = vec![0.0f32; BLOCK];
        let spb = 60.0 / bpm * SR; // samples per beat
        let mut pos = 0usize;
        while pos < total {
            let n = BLOCK.min(total - pos);
            let mut ev = Events { list: Vec::new() };
            let mut add = |at: f64, key: i16, vel: f64, on: bool| {
                let s = (at * spb).round() as usize;
                if s >= pos && s < pos + n {
                    ev.list.push(clap_event_note {
                        header: clap_event_header {
                            size: std::mem::size_of::<clap_event_note>() as u32,
                            time: (s - pos) as u32,
                            space_id: CLAP_CORE_EVENT_SPACE_ID,
                            type_: if on { CLAP_EVENT_NOTE_ON } else { CLAP_EVENT_NOTE_OFF },
                            flags: 0,
                        },
                        note_id: -1,
                        port_index: 0,
                        channel: 0,
                        key,
                        velocity: vel,
                    });
                }
            };
            for &(k, start, len, vel) in notes {
                add(start + len, k, 0.0, false);
                add(start, k, vel, true);
            }
            ev.list.sort_by_key(|e| e.header.time);
            let in_ev = clap_input_events { ctx: &mut ev as *mut _ as *mut c_void, size: Some(ev_size), get: Some(ev_get) };
            let out_ev = clap_output_events { ctx: std::ptr::null_mut(), try_push: Some(out_push) };
            let beat_pos = pos as f64 / spb;
            let transport = clap_event_transport {
                header: clap_event_header {
                    size: std::mem::size_of::<clap_event_transport>() as u32,
                    time: 0,
                    space_id: CLAP_CORE_EVENT_SPACE_ID,
                    type_: CLAP_EVENT_TRANSPORT,
                    flags: 0,
                },
                flags: CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING | CLAP_TRANSPORT_HAS_TIME_SIGNATURE,
                song_pos_beats: (beat_pos * CLAP_BEATTIME_FACTOR as f64) as i64,
                song_pos_seconds: 0,
                tempo: bpm,
                tempo_inc: 0.0,
                loop_start_beats: 0,
                loop_end_beats: 0,
                loop_start_seconds: 0,
                loop_end_seconds: 0,
                bar_start: ((beat_pos / 4.0).floor() * 4.0 * CLAP_BEATTIME_FACTOR as f64) as i64,
                bar_number: (beat_pos / 4.0) as i32,
                tsig_num: 4,
                tsig_denom: 4,
            };
            let mut chans = [bl.as_mut_ptr(), br.as_mut_ptr()];
            let mut out = clap_audio_buffer {
                data32: chans.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: 2,
                latency: 0,
                constant_mask: 0,
            };
            let proc_ = clap_process {
                steady_time: pos as i64,
                frames_count: n as u32,
                transport: &transport,
                audio_inputs: std::ptr::null(),
                audio_outputs: &mut out,
                audio_inputs_count: 0,
                audio_outputs_count: 1,
                in_events: &in_ev,
                out_events: &out_ev,
            };
            let status = (*p).process.unwrap()(p, &proc_);
            assert!(status != 0, "process returned error");
            out_l[pos..pos + n].copy_from_slice(&bl[..n]);
            out_r[pos..pos + n].copy_from_slice(&br[..n]);
            pos += n;
        }
        (*p).stop_processing.unwrap()(p);
        (out_l, out_r)
    }
}

/// Applies `values` (id -> plain value) and step data on top of the default state.
fn patched_with(default: &Value, values: &[(String, f32)], patterns: Option<&Patterns>) -> Value {
    let mut st = patched(default, values);
    let pats = patterns.copied().unwrap_or_default();
    st["fields"]["patterns"] = Value::String(serde_json::to_string(&pats).unwrap());
    st
}

/// Applies `values` (id -> plain value) on top of the default state.
fn patched(default: &Value, values: &[(String, f32)]) -> Value {
    let mut st = default.clone();
    let params = st["params"].as_object_mut().unwrap();
    for (id, v) in values {
        let slot = params.get_mut(id).unwrap_or_else(|| panic!("unknown param {id}"));
        let (kind, _) = slot.as_object().unwrap().iter().next().map(|(k, v)| (k.clone(), v.clone())).unwrap();
        *slot = match kind.as_str() {
            "f32" => serde_json::json!({ "f32": v }),
            "i32" => serde_json::json!({ "i32": v.round() as i32 }),
            "bool" => serde_json::json!({ "bool": *v > 0.5 }),
            other => panic!("unsupported param kind {other} for {id}"),
        };
    }
    st
}

fn write_wav(path: &Path, l: &[f32], r: &[f32]) {
    let spec = hound::WavSpec { channels: 2, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for (a, b) in l.iter().zip(r) {
        w.write_sample(*a).unwrap();
        w.write_sample(*b).unwrap();
    }
    w.finalize().unwrap();
}

fn stats(x: &[f32]) -> (f32, f32) {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    (peak, rms)
}

/// Dominant period (in samples) of the amplitude envelope within [min, max] lag.
fn envelope_period(x: &[f32], min: usize, max: usize) -> usize {
    // Rectify + smooth (2 ms) + remove DC.
    let mut env = Vec::with_capacity(x.len());
    let mut z = 0.0f32;
    let a = 1.0 - (-1.0 / (0.002 * SR as f32)).exp();
    for v in x {
        z += (v.abs() - z) * a;
        env.push(z);
    }
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    for e in env.iter_mut() {
        *e -= mean;
    }
    let mut best = (min, f32::MIN);
    for lag in min..=max {
        let s: f32 = env.iter().zip(&env[lag..]).map(|(a, b)| a * b).sum::<f32>() / (env.len() - lag) as f32;
        if s > best.1 {
            best = (lag, s);
        }
    }
    best.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let plugin_path = PathBuf::from(args.get(1).expect("usage: render <Stampede.clap> [out_dir]"));
    let out_dir = PathBuf::from(args.get(2).cloned().unwrap_or_else(|| "target/renders".into()));
    std::fs::create_dir_all(&out_dir).unwrap();
    let mut failures = Vec::new();

    unsafe {
        let pl = Plugin::load(&plugin_path);
        let default = pl.save();

        // ---- every factory preset
        let phrase: Vec<(i16, f64, f64, f64)> = vec![
            (36, 0.0, 0.5, 1.0),
            (48, 1.0, 0.25, 0.7),
            (43, 1.5, 0.3, 0.9),
            (48, 2.0, 1.5, 0.8),
            (51, 2.5, 1.0, 0.6),
            (36, 4.0, 4.0, 0.9),
        ];
        println!("{:<26} {:>8} {:>8}", "preset", "peak", "rms");
        let mut worst_rt = 0.0f64;
        for preset in stampede::presets::factory() {
            let st = patched_with(&default, &preset.values, preset.patterns.as_ref());
            pl.load_state(&st);
            let t0 = std::time::Instant::now();
            let (l, r) = pl.render(140.0, 10.0, &phrase);
            let secs = t0.elapsed().as_secs_f64();
            let audio_secs = l.len() as f64 / SR;
            worst_rt = worst_rt.max(secs / audio_secs);
            let (pk, rms) = stats(&l);
            let (pkr, _) = stats(&r);
            let finite = l.iter().chain(&r).all(|v| v.is_finite());
            let name = preset.name.replace([' ', '/'], "_");
            write_wav(&out_dir.join(format!("{name}.wav")), &l, &r);
            let ok = finite && rms > 1e-3 && pk.max(pkr) < 2.0;
            println!("{:<26} {:>8.3} {:>8.4} {}", preset.name, pk.max(pkr), rms, if ok { "ok" } else { "FAIL" });
            if !ok {
                failures.push(format!("{}: finite={finite} peak={pk} rms={rms}", preset.name));
            }
        }

        println!("slowest preset renders at {:.1}% of real time (one core, release build)", worst_rt * 100.0);
        if worst_rt > 1.0 {
            failures.push(format!("a preset renders slower than real time ({:.0}%)", worst_rt * 100.0));
        }

        // ---- internal kick: four on the floor at 128 BPM, with no MIDI at all
        pl.load_state(&patched(&default, &[("mx_synon".into(), 0.0), ("k_on".into(), 1.0), ("k_trig".into(), 1.0)]));
        let (l, _) = pl.render(128.0, 8.0, &[]);
        let expected = (60.0 / 128.0 * SR) as usize;
        let got = envelope_period(&l[(SR as usize / 4)..], expected / 2, expected * 3 / 2);
        let err = (got as f64 - expected as f64).abs() / expected as f64;
        let (pk, _) = stats(&l);
        println!("internal kick at 128 BPM: period {got}, expected {expected} ({:.2}% off), peak {pk:.2}", err * 100.0);
        if err > 0.02 || pk < 0.2 {
            failures.push("internal kick not on the quarter notes".into());
        }

        // ---- percussion lane timing: hits every 4th sixteenth = once per beat
        let mut pats = Patterns::default();
        pats.perc[0] = Lane::from_str("x...x...x...x...", 0.9);
        let vals: Vec<(String, f32)> = vec![
            ("mx_synon".into(), 0.0),
            ("pc_on".into(), 1.0),
            ("pc_swing".into(), 0.0),
            ("pc_hum".into(), 0.0),
            ("pc_var".into(), 0.0),
            ("pon_2".into(), 0.0),
            ("pon_3".into(), 0.0),
            ("pon_4".into(), 0.0),
        ];
        pl.load_state(&patched_with(&default, &vals, Some(&pats)));
        let (l, _) = pl.render(120.0, 8.0, &[]);
        let expected = (60.0 / 120.0 * SR) as usize;
        let got = envelope_period(&l[(SR as usize / 4)..], expected / 2, expected * 3 / 2);
        let err = (got as f64 - expected as f64).abs() / expected as f64;
        println!("perc lane at 120 BPM: period {got}, expected {expected} ({:.2}% off)", err * 100.0);
        if err > 0.02 {
            failures.push("percussion lane timing wrong".into());
        }

        // ---- percussion samples: a lane plays a file named in the saved state
        let smp_path = std::fs::canonicalize(&out_dir).unwrap().join("_test_sample.wav");
        let burst: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.0916).sin() * (-(i as f32) / 1200.0).exp() * 0.9).collect();
        write_wav(&smp_path, &burst, &vec![0.0; burst.len()]); // left only, so the sample is easy to tell from the mono synth
        let with_sample = |path: &str| {
            let mut st = patched_with(&default, &vals, Some(&pats));
            let slots = serde_json::json!({ "lanes": [path, null, null, null, null, null] });
            st["fields"]["perc-samples"] = Value::String(slots.to_string());
            st
        };
        pl.load_state(&with_sample(&smp_path.to_string_lossy()));
        let (l, r) = pl.render(120.0, 8.0, &[]);
        write_wav(&out_dir.join("_perc_sample.wav"), &l, &r);
        let (pk_l, rms_l) = stats(&l);
        let (_, rms_r) = stats(&r);
        let got = envelope_period(&l[(SR as usize / 4)..], expected / 2, expected * 3 / 2);
        let err = (got as f64 - expected as f64).abs() / expected as f64;
        println!("perc sample: peak {pk_l:.3}, rms L {rms_l:.4} R {rms_r:.5}, period {got} ({:.2}% off)", err * 100.0);
        if rms_l < 0.01 || rms_r > rms_l * 0.01 || err > 0.02 {
            failures.push(format!("percussion sample did not play (rms L {rms_l}, R {rms_r}, period err {err})"));
        }
        let back = pl.save();
        let saved = back["fields"]["perc-samples"].as_str().unwrap_or_default().to_string();
        if !saved.contains("_test_sample.wav") {
            failures.push(format!("sample path not saved with the state: {saved}"));
        }
        // A missing file falls back to the synthesized instrument (mono, both sides).
        pl.load_state(&with_sample("/nonexistent/gone.wav"));
        let (l, r) = pl.render(120.0, 4.0, &[]);
        let (_, rms_l) = stats(&l);
        let (_, rms_r) = stats(&r);
        println!("perc sample missing: rms L {rms_l:.4} R {rms_r:.4} (instrument plays)");
        if rms_l < 0.01 || rms_r < rms_l * 0.3 {
            failures.push("missing sample did not fall back to the instrument".into());
        }

        // ---- everything on at once: stable and finite
        let mut all: Vec<(String, f32)> = [
            "k_on", "rb_on", "rs_on", "tr_on", "sh_on", "wf_on", "mt_on", "pc_on", "lon_1", "lon_2", "lon_3", "lon_4",
            "ev_on", "ac_on", "vx_on", "vs_on", "rt_on", "gr_on", "sf_on", "mb_on", "sm_on", "mron_1", "drvon", "dlyon", "rvbon",
            "phson", "gon", "scon",
        ]
        .iter()
        .map(|id| (id.to_string(), 1.0))
        .collect();
        all.extend([("vx_trig".to_string(), 2.0), ("k_trig".to_string(), 2.0), ("msrc_1".to_string(), 1.0), ("mdest_1".to_string(), 2.0)]);
        pl.load_state(&patched_with(&default, &all, None));
        let t0 = std::time::Instant::now();
        let (l, r) = pl.render(140.0, 16.0, &phrase);
        let rt = t0.elapsed().as_secs_f64() / (l.len() as f64 / SR);
        let (pk, rms) = stats(&l);
        let finite = l.iter().chain(&r).all(|v| v.is_finite());
        write_wav(&out_dir.join("_everything_on.wav"), &l, &r);
        println!("everything on: peak {pk:.3}, rms {rms:.4}, {:.1}% of real time", rt * 100.0);
        if !finite || pk > 2.0 || rms < 1e-3 {
            failures.push(format!("everything-on patch unstable: finite={finite} peak={pk} rms={rms}"));
        }

        // ---- step data survives a save / load round trip
        let preset = stampede::presets::factory().into_iter().find(|p| p.patterns.is_some()).expect("a preset with patterns");
        pl.load_state(&patched_with(&default, &preset.values, preset.patterns.as_ref()));
        let back = pl.save();
        let saved: Patterns = serde_json::from_str(back["fields"]["patterns"].as_str().unwrap()).unwrap();
        if Some(saved) != preset.patterns {
            failures.push("step data did not round-trip".into());
        } else {
            println!("step data round-trip ok ({})", preset.name);
        }

        // ---- tempo lock: the default gate pattern opens every other 1/16 step = period of 1/8 note.
        let gate = |extra: &[(String, f32)]| {
            let mut v = vec![
                ("gon".to_string(), 1.0),
                ("gsmooth".to_string(), 0.5),
                ("ae_s".to_string(), 1.0),
                ("oa_wave".to_string(), 0.0), // sine: steady amplitude
                ("fon".to_string(), 0.0),
            ];
            v.extend_from_slice(extra);
            patched(&default, &v)
        };
        for (host_bpm, manual, expect_bpm) in [(120.0, None, 120.0), (150.0, None, 150.0), (150.0, Some(100.0), 100.0)] {
            let mut extra = Vec::new();
            if let Some(m) = manual {
                extra.push(("tsrc".to_string(), 1.0));
                extra.push(("bpm".to_string(), m as f32));
            }
            pl.load_state(&gate(&extra));
            let (l, _) = pl.render(host_bpm, 8.0, &[(60, 0.0, 8.0, 1.0)]);
            let expected = (60.0 / expect_bpm / 2.0 * SR) as usize;
            let got = envelope_period(&l[(SR as usize / 4)..], expected / 2, expected * 3 / 2);
            let err = (got as f64 - expected as f64).abs() / expected as f64;
            let label = match manual {
                Some(m) => format!("host {host_bpm} BPM, manual {m}"),
                None => format!("host {host_bpm} BPM"),
            };
            println!("tempo lock ({label}): gate period {got} samples, expected {expected} ({:.2}% off)", err * 100.0);
            if err > 0.02 {
                failures.push(format!("tempo lock failed for {label}"));
            }
        }

        // ---- sidechain pumps at the quarter note
        pl.load_state(&patched(
            &default,
            &[("scon".into(), 1.0), ("ae_s".into(), 1.0), ("oa_wave".into(), 0.0), ("fon".into(), 0.0)],
        ));
        let (l, _) = pl.render(128.0, 8.0, &[(60, 0.0, 8.0, 1.0)]);
        let expected = (60.0 / 128.0 * SR) as usize;
        let got = envelope_period(&l[(SR as usize / 4)..], expected / 2, expected * 3 / 2);
        let err = (got as f64 - expected as f64).abs() / expected as f64;
        println!("sidechain pump at 128 BPM: period {got}, expected {expected} ({:.2}% off)", err * 100.0);
        if err > 0.02 {
            failures.push("sidechain period wrong".into());
        }

        // ---- state round trip
        let st = patched(&default, &stampede::presets::factory()[3].values);
        pl.load_state(&st);
        let back = pl.save();
        // Values are f32 inside the plugin, so compare at f32 precision.
        let same = |a: &Value, b: &Value| match (a.get("f32"), b.get("f32")) {
            (Some(x), Some(y)) => x.as_f64().map(|v| v as f32) == y.as_f64().map(|v| v as f32),
            _ => a == b,
        };
        let params = st["params"].as_object().unwrap();
        if params.iter().any(|(k, v)| !same(&back["params"][k], v)) {
            for (k, v) in params {
                if !same(&back["params"][k], v) {
                    eprintln!("  {k}: loaded {v}, saved back {}", back["params"][k]);
                }
            }
            failures.push("state did not round-trip".into());
        } else {
            println!("state round-trip ok");
        }

        (*pl.plugin).deactivate.unwrap()(pl.plugin);
        (*pl.plugin).destroy.unwrap()(pl.plugin);
    }

    if failures.is_empty() {
        println!("ALL CHECKS PASSED  (wavs in {})", out_dir.display());
    } else {
        for f in &failures {
            eprintln!("FAIL: {f}");
        }
        std::process::exit(1);
    }
}
