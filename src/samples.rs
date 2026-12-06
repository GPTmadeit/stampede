//! Samples for the percussion lanes: decoding audio files, the persisted list of which file each
//! lane uses, and the bank that hands decoded audio to the audio thread without allocating there.
//!
//! The project / preset only stores each lane's file path. Decoded audio lives in [`SampleBank`]
//! (inside `Shared`), filled by `initialize()` after a state load and by the editor when you pick a
//! file. The audio thread takes cheap `Arc` clones when the bank's revision changes. Replaced
//! samples are parked in a "retired" list until the audio thread has let go of them, so the last
//! reference is never dropped (deallocated) on the audio thread.

use crate::xparams::PERC_LANES;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Longest sample kept (longer files are cut). Percussion rarely needs more.
pub const MAX_SECONDS: f32 = 30.0;
/// Number of bins in the waveform overview drawn by the editor.
pub const OVERVIEW: usize = 240;
/// File extensions offered by the picker and the prev / next buttons.
pub const EXTENSIONS: [&str; 8] = ["wav", "wave", "aif", "aiff", "flac", "mp3", "ogg", "oga"];

/// Which file each percussion lane plays. Persisted with the project and in user presets.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct SampleSlots {
    pub lanes: [Option<String>; PERC_LANES],
}

/// A decoded sample at its own sample rate. `r` is empty for mono files.
pub struct SampleData {
    pub path: String,
    pub name: String,
    pub sr: f32,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Peak per bin for the editor's waveform.
    pub overview: Vec<f32>,
}

impl SampleData {
    pub fn len(&self) -> usize {
        self.l.len()
    }

    pub fn is_empty(&self) -> bool {
        self.l.is_empty()
    }

    pub fn stereo(&self) -> bool {
        !self.r.is_empty()
    }

    pub fn seconds(&self) -> f32 {
        self.len() as f32 / self.sr
    }

    /// Builds a sample from raw channels (used by the decoder and by tests).
    pub fn from_channels(path: &str, sr: f32, mut l: Vec<f32>, mut r: Vec<f32>) -> Self {
        // Identical channels: keep it mono, half the work.
        if !r.is_empty() && l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6) {
            r = Vec::new();
        }
        // Drop the silent tail so voices end where the sound does.
        let loud = |i: usize| l[i].abs().max(r.get(i).map_or(0.0, |v| v.abs())) > 1e-4;
        let mut end = l.len();
        while end > 0 && !loud(end - 1) {
            end -= 1;
        }
        let end = (end + 64).min(l.len());
        l.truncate(end);
        if !r.is_empty() {
            r.truncate(end);
        }
        let mut overview = vec![0.0f32; OVERVIEW];
        if !l.is_empty() {
            for (i, v) in l.iter().enumerate() {
                let b = i * OVERVIEW / l.len();
                let a = v.abs().max(r.get(i).map_or(0.0, |x| x.abs()));
                overview[b] = overview[b].max(a);
            }
        }
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
        Self { path: path.to_string(), name, sr, l, r, overview }
    }

    /// Reads one channel with 4-point (Catmull-Rom) interpolation. Out-of-range points are 0.
    #[inline]
    pub fn read(&self, right: bool, pos: f64) -> f32 {
        let ch = if right && !self.r.is_empty() { &self.r } else { &self.l };
        let n = ch.len() as i64;
        let i = pos.floor() as i64;
        let t = (pos - i as f64) as f32;
        let at = |k: i64| if k >= 0 && k < n { ch[k as usize] } else { 0.0 };
        let (y0, y1, y2, y3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }
}

/// Decodes WAV, AIFF, FLAC, MP3 or Ogg Vorbis into a [`SampleData`].
pub fn decode(path: &Path) -> Result<SampleData, String> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "file not found".to_string(),
        _ => e.to_string(),
    })?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|_| "not an audio file Stampede can read (use WAV, AIFF, FLAC, MP3 or Ogg)".to_string())?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
        .ok_or("the file has no audio track")?;
    let track_id = track.id;
    let sr = track.codec_params.sample_rate.ok_or("unknown sample rate")?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("unsupported codec ({e})"))?;
    let max = (sr as f32 * MAX_SECONDS) as usize;
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => {
                if l.is_empty() {
                    return Err(e.to_string());
                }
                break;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.to_string()),
        };
        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        let b = match &mut buf {
            Some(b) if b.capacity() >= decoded.capacity() * ch => b,
            _ => buf.insert(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)),
        };
        b.copy_interleaved_ref(decoded);
        for frame in b.samples().chunks(ch) {
            l.push(frame[0]);
            if ch > 1 {
                r.push(frame[1]);
            }
        }
        if l.len() >= max {
            break;
        }
    }
    l.truncate(max);
    r.truncate(max);
    if l.is_empty() {
        return Err("the file is empty".into());
    }
    Ok(SampleData::from_channels(&path.to_string_lossy(), sr as f32, l, r))
}

/// What the editor shows for a lane.
#[derive(Clone, PartialEq, Debug)]
pub enum SlotStatus {
    Empty,
    Loading,
    Ready,
    Failed(String),
}

struct Slot {
    path: Option<String>,
    data: Option<Arc<SampleData>>,
    status: SlotStatus,
    /// Bumped per request so a slow load can't overwrite a newer one.
    ticket: u32,
}

pub struct SampleBank {
    slots: [Mutex<Slot>; PERC_LANES],
    rev: AtomicU32,
    retired: Mutex<Vec<Arc<SampleData>>>,
    /// Bumped by the editor to play a lane once (audition).
    pub audition: [AtomicU32; PERC_LANES],
}

impl Default for SampleBank {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| Mutex::new(Slot { path: None, data: None, status: SlotStatus::Empty, ticket: 0 })),
            rev: AtomicU32::new(1),
            retired: Mutex::new(Vec::new()),
            audition: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
}

impl SampleBank {
    pub fn rev(&self) -> u32 {
        self.rev.load(Ordering::Acquire)
    }

    /// Path, status and data of a lane, for the editor.
    pub fn info(&self, lane: usize) -> (Option<String>, SlotStatus, Option<Arc<SampleData>>) {
        let s = self.slots[lane].lock();
        (s.path.clone(), s.status.clone(), s.data.clone())
    }

    fn install(&self, lane: usize, ticket: Option<u32>, path: Option<String>, result: Option<Result<SampleData, String>>) {
        let mut s = self.slots[lane].lock();
        if ticket.is_some_and(|t| t != s.ticket) {
            return;
        }
        let old = s.data.take();
        s.path = path;
        match result {
            None => s.status = if s.path.is_some() { SlotStatus::Loading } else { SlotStatus::Empty },
            Some(Ok(d)) => {
                s.data = Some(Arc::new(d));
                s.status = SlotStatus::Ready;
            }
            Some(Err(e)) => s.status = SlotStatus::Failed(e),
        }
        drop(s);
        let mut retired = self.retired.lock();
        if let Some(o) = old {
            retired.push(o);
        }
        // Free what the audio thread no longer holds.
        retired.retain(|d| Arc::strong_count(d) > 1);
        drop(retired);
        self.rev.fetch_add(1, Ordering::AcqRel);
    }

    /// Makes the bank match `slots`, decoding changed lanes right away (used after a state load).
    pub fn sync(&self, slots: &SampleSlots) {
        for (lane, want) in slots.lanes.iter().enumerate() {
            let (have, status, _) = self.info(lane);
            if have == *want && status != SlotStatus::Loading {
                continue;
            }
            let ticket = self.next_ticket(lane);
            let result = want.as_ref().map(|p| decode(Path::new(p)));
            self.install(lane, Some(ticket), want.clone(), result);
        }
    }

    fn next_ticket(&self, lane: usize) -> u32 {
        let mut s = self.slots[lane].lock();
        s.ticket = s.ticket.wrapping_add(1);
        s.ticket
    }

    /// Loads a file for a lane on a worker thread (editor). `None` clears the lane.
    pub fn load_async(self: &Arc<Self>, lane: usize, path: Option<String>) {
        let ticket = self.next_ticket(lane);
        self.install(lane, Some(ticket), path.clone(), None);
        if let Some(p) = path {
            let bank = self.clone();
            std::thread::spawn(move || {
                let result = decode(Path::new(&p));
                bank.install(lane, Some(ticket), Some(p), Some(result));
            });
        }
    }

    /// Audio thread: refreshes `out` if the bank changed. Never allocates or frees: it only clones
    /// and drops `Arc`s that the bank (or its retired list) also holds. Skips the update if the
    /// editor holds a lock right now and tries again on the next call.
    pub fn fetch(&self, seen: &mut u32, out: &mut [Option<Arc<SampleData>>; PERC_LANES]) {
        let rev = self.rev.load(Ordering::Acquire);
        if rev == *seen {
            return;
        }
        let Some(retired) = self.retired.try_lock() else {
            return;
        };
        for (lane, o) in out.iter_mut().enumerate() {
            let Some(s) = self.slots[lane].try_lock() else {
                return;
            };
            *o = s.data.clone();
        }
        drop(retired);
        *seen = rev;
    }
}

/// Audio files next to `path` (same folder), sorted by name, for the prev / next buttons.
pub fn siblings(path: &Path) -> Vec<PathBuf> {
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file() && is_audio(p))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

pub fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal 16-bit PCM WAV writer for the tests.
    pub fn write_wav(path: &Path, sr: u32, chans: &[&[f32]]) {
        let n = chans[0].len();
        let ch = chans.len() as u16;
        let mut b = Vec::new();
        let data_len = (n * ch as usize * 2) as u32;
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&ch.to_le_bytes());
        b.extend_from_slice(&sr.to_le_bytes());
        b.extend_from_slice(&(sr * ch as u32 * 2).to_le_bytes());
        b.extend_from_slice(&(ch * 2).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..n {
            for c in chans {
                b.extend_from_slice(&((c[i].clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
        }
        std::fs::write(path, b).unwrap();
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stampede-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    #[test]
    fn decodes_wav_and_trims_silence() {
        let sr = 44_100;
        let mut l: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        l.extend(std::iter::repeat(0.0).take(44_100));
        let r: Vec<f32> = l.iter().map(|v| -v).collect();
        let p = tmp("stereo.wav");
        write_wav(&p, sr, &[&l, &r]);
        let d = decode(&p).unwrap();
        assert_eq!(d.sr, 44_100.0);
        assert!(d.stereo());
        assert!(d.len() < 4600 && d.len() >= 4410, "len {}", d.len());
        assert!((d.l[100] - l[100]).abs() < 1e-3);
        assert!((d.r[100] + l[100]).abs() < 1e-3);
        assert_eq!(d.name, "stereo.wav");

        let p2 = tmp("mono_as_stereo.wav");
        write_wav(&p2, sr, &[&l, &l]);
        assert!(!decode(&p2).unwrap().stereo(), "identical channels become mono");
    }

    #[test]
    fn bad_files_report_errors() {
        assert_eq!(decode(Path::new("/nonexistent/x.wav")).err().unwrap(), "file not found");
        let p = tmp("junk.wav");
        std::fs::write(&p, b"definitely not audio").unwrap();
        assert!(decode(&p).is_err());
    }

    #[test]
    fn bank_sync_and_fetch() {
        let p = tmp("kick.wav");
        let l: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.01).sin()).collect();
        write_wav(&p, 48_000, &[&l]);
        let bank = SampleBank::default();
        let mut slots = SampleSlots::default();
        slots.lanes[2] = Some(p.to_string_lossy().into_owned());
        slots.lanes[4] = Some("/nonexistent/y.wav".into());
        bank.sync(&slots);
        let mut seen = 0;
        let mut out: [Option<Arc<SampleData>>; PERC_LANES] = Default::default();
        bank.fetch(&mut seen, &mut out);
        assert!(out[2].is_some() && out[4].is_none() && out[0].is_none());
        assert!(matches!(bank.info(4).1, SlotStatus::Failed(_)));
        assert_eq!(bank.info(4).0.as_deref(), Some("/nonexistent/y.wav"), "a missing file keeps its path");
        // Replacing keeps the old data alive (retired) while the audio side still holds it.
        slots.lanes[2] = None;
        bank.sync(&slots);
        let held = out[2].clone().unwrap();
        assert_eq!(Arc::strong_count(&held), 3); // out, held, retired
        bank.fetch(&mut seen, &mut out);
        assert!(out[2].is_none());
    }

    #[test]
    fn interpolation_hits_the_samples() {
        let d = SampleData::from_channels("x", 48_000.0, (0..100).map(|i| i as f32 / 100.0).collect(), Vec::new());
        assert!((d.read(false, 10.0) - 0.10).abs() < 1e-6);
        assert!((d.read(false, 10.5) - 0.105).abs() < 1e-4);
        assert!((d.read(true, 20.0) - 0.20).abs() < 1e-6, "right of a mono sample reads left");
    }
}
