// SPDX-License-Identifier: AGPL-3.0-or-later
//! Recording and capture (RFC 0049 step 4.7, RFC 0020): the first PR slice covers the capture
//! buffer setting and policy (`capture.policy`, `capture.buffer`), retroactive buffer sizing and
//! tap validation (`record.retro`), disk-backed take discovery and management (`record.get`,
//! `record.takes`, `record.delete`, `record.rename`, `record.stop`, `record.storage`), and the
//! `record` subscription state. Live RT recording (`record.start`, `record.play`, rings, writer
//! thread, and `GraphAudio` hooks) lands in the next slice.

use super::{channels_of, main_port, sends_audio, Session, WireKind, WireOwner, GRAPH_INPUT, GRAPH_OUTPUT};
use crate::files::{data_home, write_atomically};
use crate::json::{self, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Events held by a notes ring (`Recorder::noteCapacity`), 16 bytes each (`Recorder::Notes::Note`).
const NOTE_CAPACITY: u64 = 65_536;
const NOTE_EVENT_BYTES: u64 = 16;
const NOTES_BYTES: u64 = NOTE_CAPACITY * NOTE_EVENT_BYTES;
/// Maximum channels per audio tap (`Graph::maxAudioChannels`).
const MAX_AUDIO_CHANNELS: u32 = 256;
/// Maximum `take.json` size read from disk (1 MiB, `session.cpp`'s `readTake`).
const MAX_TAKE_JSON_BYTES: u64 = 1 << 20;
/// Discrete capture buffer choices in seconds, beside Off (0) (`Session::captureBufferChoices`).
const CAPTURE_CHOICES: [f64; 5] = [10.0, 15.0, 30.0, 60.0, 120.0];
/// First ID assigned to takes discovered on disk (`Session::nextFound_`), apart from live takes.
const FIRST_FOUND_ID: u32 = 1 << 24;

/// A failure returned by a recording or capture operation, mapped to C++ JSON-RPC codes in `rpc::recording`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    Invalid(String),
    Memory(String),
    Busy(String),
    Other(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapKind {
    Output,
    Input,
    Part,
    Node,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordTap {
    pub kind: TapKind,
    pub port: u32,
    pub part: u32,
    pub node: u32,
    pub pre_fader: bool,
}

impl Default for RecordTap {
    fn default() -> Self {
        Self { kind: TapKind::Output, port: 0, part: 0, node: 0, pre_fader: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overrun {
    pub start: u64,
    pub frames: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub take: u32,
    pub state: String,
    pub folder: String,
    pub error: String,
    pub files: Vec<String>,
    pub start: u64,
    pub frames: u64,
    pub overruns: Vec<Overrun>,
    pub dropped_notes: u64,
    pub sample_rate: f64,
    pub behind: bool,
    pub playing: bool,
}

#[derive(Debug)]
pub(super) struct State {
    pub(super) capture_buffer: f64,
    capture_buffer_default: f64,
    capture_buffer_max: f64,
    retro_seconds: f64,
    retro_taps: Vec<RecordTap>,
    scanned: Vec<Take>,
    scanned_at: Option<SystemTime>,
    take_ids: BTreeMap<String, u32>,
    next_found: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capture_buffer: 30.0,
            capture_buffer_default: 30.0,
            capture_buffer_max: 120.0,
            retro_seconds: 0.0,
            retro_taps: Vec::new(),
            scanned: Vec::new(),
            scanned_at: None,
            take_ids: BTreeMap::new(),
            next_found: FIRST_FOUND_ID,
        }
    }
}

struct CompiledTaps {
    audio_channels: Vec<u32>,
    has_notes: bool,
}

fn choices_for(max_seconds: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(CAPTURE_CHOICES.len() + 1);
    out.push(0.0);
    for s in CAPTURE_CHOICES {
        if max_seconds == 0.0 || s <= max_seconds {
            out.push(s);
        }
    }
    out
}

fn capacity_for(seconds: f64, sample_rate: f64, max_frames: u32) -> u64 {
    let raw = (seconds * sample_rate).ceil();
    let frames = if raw.is_finite() && raw > 0.0 { raw as u64 } else { 0 };
    frames.max(4_u64.saturating_mul(u64::from(max_frames)))
}

fn retro_bytes(seconds: f64, taps: &CompiledTaps, sample_rate: f64, max_frames: u32) -> u64 {
    if seconds <= 0.0 || (taps.audio_channels.is_empty() && !taps.has_notes) {
        return 0;
    }
    let capacity = capacity_for(seconds, sample_rate, max_frames);
    let mut total = if taps.has_notes { NOTES_BYTES } else { 0 };
    let stride = capacity.saturating_add(u64::from(max_frames));
    for &channels in &taps.audio_channels {
        total = total.saturating_add(u64::from(channels).saturating_mul(stride).saturating_mul(4));
    }
    total
}

/// Reads the persisted `capture-buffer` choice as `Session::Session` does (`session.cpp:56-59`).
/// Note: C++ initializes `double kept = 0` and writes `std::ifstream(saved) >> kept;` without
/// checking stream success, so an absent or unparseable file leaves `kept = 0` (which is in
/// `choices`) and sets `captureBuffer_` to `0`, whereas a parsed number outside `choices` (e.g.
/// `7`) leaves the default `30.0`. Kept identical here so transcripts match C++ bit for bit.
pub(super) fn saved_capture_buffer() -> f64 {
    let text = data_home().ok().and_then(|h| fs::read_to_string(h.join("capture-buffer")).ok()).unwrap_or_default();
    let kept = parse_leading_f64(&text).unwrap_or(0.0);
    if choices_for(120.0).contains(&kept) { kept } else { 30.0 }
}

fn parse_leading_f64(text: &str) -> Option<f64> {
    let token = text.split_whitespace().next()?;
    token.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn sanitize_title(s: &str) -> String {
    s.chars().map(|c| if (c as u32) < 0x20 || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect()
}

fn is_live(take: &Take) -> bool {
    matches!(take.state.as_str(), "waiting" | "recording" | "finishing")
}

fn json_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn json_number(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(s)) => s.parse::<f64>().ok().filter(|n| n.is_finite()).unwrap_or(0.0),
        _ => 0.0,
    }
}

fn json_u64(v: Option<&Value>) -> u64 {
    json_number(v).max(0.0) as u64
}

fn read_take(folder: &Path) -> Option<Take> {
    let path = folder.join("take.json");
    let meta = fs::metadata(&path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_TAKE_JSON_BYTES {
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    let doc = json::parse(&bytes)?;
    if json_string(doc.member("format")) != "oscairn.take" {
        return None;
    }
    let mut state = json_string(doc.member("state"));
    let mut error = json_string(doc.member("error"));
    if state != "done" && state != "failed" {
        state = "failed".to_owned();
        if error.is_empty() {
            error = "not closed".to_owned();
        }
    }
    let mut files = Vec::new();
    if let Some(Value::Array(items)) = doc.member("files") {
        for item in items {
            let f = json_string(item.member("file"));
            if !f.is_empty() {
                files.push(f);
            }
        }
    }
    let mut overruns = Vec::new();
    if let Some(Value::Array(items)) = doc.member("overruns") {
        for item in items {
            if let Value::Array(pair) = item {
                if let (Some(start), Some(frames)) = (pair.first(), pair.get(1)) {
                    overruns.push(Overrun { start: json_u64(Some(start)), frames: json_u64(Some(frames)) });
                }
            }
        }
    }
    Some(Take {
        take: 0,
        state,
        folder: folder.to_string_lossy().into_owned(),
        error,
        files,
        start: json_u64(doc.member("start")),
        frames: json_u64(doc.member("frames")),
        overruns,
        dropped_notes: json_u64(doc.member("droppedNotes")),
        sample_rate: json_number(doc.member("sampleRate")),
        behind: false,
        playing: false,
    })
}

fn recordings_root() -> Result<PathBuf, RecordError> {
    data_home().map(|h| h.join("recordings")).map_err(RecordError::Other)
}

impl Session {
    fn default_taps(&self) -> Vec<RecordTap> {
        let mut out = Vec::with_capacity(2);
        if let Some(first) = self.graph.output_ports().first() {
            out.push(RecordTap { kind: TapKind::Output, port: first.id, ..RecordTap::default() });
        }
        out.push(RecordTap { kind: TapKind::Notes, ..RecordTap::default() });
        out
    }

    fn compile_taps(&self, taps: &[RecordTap]) -> Result<CompiledTaps, RecordError> {
        let mut out = CompiledTaps { audio_channels: Vec::new(), has_notes: false };
        for t in taps {
            match t.kind {
                TapKind::Output => {
                    let ch = channels_of(&self.graph, GRAPH_OUTPUT, t.port, true).ok_or_else(|| RecordError::Invalid("no such audio port".into()))?;
                    out.audio_channels.push(ch);
                }
                TapKind::Input => {
                    let ch = channels_of(&self.graph, GRAPH_INPUT, t.port, false).ok_or_else(|| RecordError::Invalid("no such audio port".into()))?;
                    out.audio_channels.push(ch);
                }
                TapKind::Node => {
                    let Some(node) = self.graph.node(t.node) else {
                        return Err(RecordError::Invalid("unknown node".into()));
                    };
                    let mut id = t.port;
                    if id == 0 && !node.host.ports(false, |ps| ps.iter().any(|p| p.id == 0)) && sends_audio(&self.graph, t.node) {
                        if let Ok(main) = main_port(&self.graph, t.node, false) {
                            id = main;
                        }
                    }
                    let ch = channels_of(&self.graph, t.node, id, false).ok_or_else(|| RecordError::Invalid("no such audio port".into()))?;
                    out.audio_channels.push(ch);
                }
                TapKind::Part => {
                    if !self.parts.iter().any(|p| p.id == t.part) {
                        return Err(RecordError::Invalid("unknown part".into()));
                    }
                    let mut channels = 0_u32;
                    for w in &self.wires {
                        if w.kind == WireKind::Audio && w.owner == WireOwner::Part && w.part == t.part && w.fader {
                            if let Some(m) = channels_of(&self.graph, w.to, w.to_port, true) {
                                channels = channels.max(m);
                            }
                        }
                    }
                    if channels == 0 {
                        channels = 2;
                    }
                    out.audio_channels.push(channels);
                }
                TapKind::Notes => {
                    if t.part != 0 {
                        if !self.parts.iter().any(|p| p.id == t.part) {
                            return Err(RecordError::Invalid("unknown part".into()));
                        }
                    } else if t.node != 0 && self.graph.node(t.node).is_none() {
                        return Err(RecordError::Invalid("unknown node".into()));
                    }
                    out.has_notes = true;
                }
            }
        }
        Ok(out)
    }

    pub fn set_capture_buffer_policy(&mut self, default_seconds: f64, max_seconds: f64) {
        self.recording.capture_buffer_default = default_seconds;
        self.recording.capture_buffer_max = max_seconds;
    }

    pub fn capture_buffer(&self) -> f64 {
        self.recording.capture_buffer
    }

    pub fn capture_buffer_default(&self) -> f64 {
        self.recording.capture_buffer_default
    }

    pub fn capture_buffer_max(&self) -> f64 {
        self.recording.capture_buffer_max
    }

    pub fn capture_buffer_choices(&self) -> Vec<f64> {
        choices_for(self.recording.capture_buffer_max)
    }

    pub fn capture_buffer_bytes(&self, seconds: f64) -> Result<u64, RecordError> {
        if seconds <= 0.0 {
            return Ok(0);
        }
        let taps = self.default_taps();
        let compiled = self.compile_taps(&taps)?;
        Ok(retro_bytes(seconds, &compiled, self.rate, self.frames))
    }

    pub fn set_capture_buffer(&mut self, seconds: f64) -> Result<(), RecordError> {
        let choices = self.capture_buffer_choices();
        let max = self.recording.capture_buffer_max;
        if !seconds.is_finite() || !choices.contains(&seconds) {
            let suffix = if max != 0.0 && max < 120.0 { format!(" up to {} on this device", max as i64) } else { String::new() };
            return Err(RecordError::Invalid(format!("capture is Off, 10, 15, 30 or 60 seconds{suffix}")));
        }
        if max != 0.0 && seconds > max {
            return Err(RecordError::Invalid(format!("this device keeps at most {} seconds of capture", max as i64)));
        }
        self.record_retro(seconds, &[])?;
        self.recording.capture_buffer = seconds;
        let file = data_home().map_err(RecordError::Other)?.join("capture-buffer");
        write_atomically(&file, &format!("{}\n", seconds as i64)).map_err(RecordError::Other)?;
        Ok(())
    }

    pub fn record_retro(&mut self, seconds: f64, asked: &[RecordTap]) -> Result<(), RecordError> {
        if !seconds.is_finite() || !(0.0..=3600.0).contains(&seconds) {
            return Err(RecordError::Invalid("the retroactive buffer holds 0 to 3600 seconds".into()));
        }
        let taps = if asked.is_empty() { self.default_taps() } else { asked.to_vec() };
        if seconds > 0.0 {
            let compiled = self.compile_taps(&taps)?;
            for &ch in &compiled.audio_channels {
                if ch == 0 || ch > MAX_AUDIO_CHANNELS {
                    return Err(RecordError::Invalid("a tap needs 1 to 256 channels".into()));
                }
            }
            // shortcut: memory budget admission (`admitRecording`) joins when budget (step 4.4) lands.
            let _ = retro_bytes(seconds, &compiled, self.rate, self.frames);
            if compiled.audio_channels.is_empty() && !compiled.has_notes {
                self.recording.retro_seconds = 0.0;
                self.recording.retro_taps.clear();
            } else {
                self.recording.retro_seconds = seconds;
                self.recording.retro_taps = taps;
            }
        } else {
            self.recording.retro_seconds = 0.0;
            self.recording.retro_taps.clear();
        }
        Ok(())
    }

    pub fn record_retro_seconds(&self) -> f64 {
        self.recording.retro_seconds
    }

    pub fn record_stop(&mut self, _take: u32) -> Result<(), RecordError> {
        // No live RT recorder in slice 1, so no take is currently recording.
        Err(RecordError::Invalid("that take is not recording".into()))
    }

    pub fn record_takes(&mut self) -> Vec<Take> {
        let Ok(root) = recordings_root() else {
            self.recording.scanned.clear();
            return Vec::new();
        };
        match fs::metadata(&root).and_then(|m| m.modified()) {
            Err(_) => {
                self.recording.scanned.clear();
                self.recording.scanned_at = None;
            }
            Ok(changed) if self.recording.scanned_at != Some(changed) || self.recording.scanned.is_empty() => {
                self.recording.scanned_at = Some(changed);
                self.recording.scanned.clear();
                if let Ok(entries) = fs::read_dir(&root) {
                    for entry in entries.flatten() {
                        if entry.path().is_dir() {
                            if let Some(take) = read_take(&entry.path()) {
                                self.recording.scanned.push(take);
                            }
                        }
                    }
                }
            }
            Ok(_) => {}
        }
        let mut out = Vec::with_capacity(self.recording.scanned.len());
        for s in &self.recording.scanned {
            let mut t = s.clone();
            let id = match self.recording.take_ids.get(&t.folder) {
                Some(&existing) => existing,
                None => {
                    let allocated = self.recording.next_found;
                    self.recording.next_found = self.recording.next_found.wrapping_add(1);
                    self.recording.take_ids.insert(t.folder.clone(), allocated);
                    allocated
                }
            };
            t.take = id;
            out.push(t);
        }
        out.sort_by(|a, b| Path::new(&a.folder).file_name().cmp(&Path::new(&b.folder).file_name()));
        out
    }

    fn closed_take(&mut self, take: u32) -> Result<Take, RecordError> {
        let takes = self.record_takes();
        let found = takes.into_iter().find(|t| t.take == take).ok_or_else(|| RecordError::Invalid("no such take".into()))?;
        if is_live(&found) {
            return Err(RecordError::Busy("that take is still being written".into()));
        }
        let root = recordings_root()?;
        let canonical_folder = fs::canonicalize(&found.folder).map_err(|_| RecordError::Invalid("that take is not in the recordings folder".into()))?;
        let canonical_root = fs::canonicalize(&root).map_err(|_| RecordError::Invalid("that take is not in the recordings folder".into()))?;
        if canonical_folder.parent() != Some(canonical_root.as_path()) {
            return Err(RecordError::Invalid("that take is not in the recordings folder".into()));
        }
        Ok(found)
    }

    pub fn record_delete(&mut self, take: u32) -> Result<(), RecordError> {
        let t = self.closed_take(take)?;
        fs::remove_dir_all(&t.folder).map_err(|e| RecordError::Other(e.to_string()))?;
        self.recording.take_ids.remove(&t.folder);
        self.recording.scanned_at = None;
        Ok(())
    }

    pub fn record_rename(&mut self, take: u32, name: &str) -> Result<(), RecordError> {
        let t = self.closed_take(take)?;
        let title = sanitize_title(name);
        let title = title.trim_end_matches([' ', '.']).trim_start_matches(' ');
        if title.is_empty() {
            return Err(RecordError::Invalid("a take's name cannot be empty".into()));
        }
        let from = PathBuf::from(&t.folder);
        let old = from.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let bytes = old.as_bytes();
        let stamped = bytes.get(..19).is_some_and(|head| {
            head.get(4) == Some(&b'-') && head.get(10) == Some(&b' ') && head.iter().all(|b| b.is_ascii_digit() || *b == b'-' || *b == b' ')
        });
        let numbered = if let Some(rest) = old.strip_prefix("Take ") {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let total = 5 + digits;
            if total >= 9 && (total == old.len() || bytes.get(total) == Some(&b' ')) { total } else { 0 }
        } else {
            0
        };
        let new_name = if stamped {
            let prefix = old.get(..19).unwrap_or_default();
            format!("{prefix} {title}")
        } else if numbered > 0 {
            let prefix = old.get(..numbered).unwrap_or_default();
            format!("{prefix} {title}")
        } else {
            title.to_owned()
        };
        let parent = from.parent().ok_or_else(|| RecordError::Invalid("that take is not in the recordings folder".into()))?;
        let base = parent.join(&new_name);
        let mut to = base.clone();
        let mut suffix = 2_u32;
        while to.exists() && to != from {
            to = parent.join(format!("{new_name} {suffix}"));
            suffix = suffix.saturating_add(1);
        }
        if to == from {
            return Ok(());
        }
        fs::rename(&from, &to).map_err(|e| RecordError::Other(e.to_string()))?;
        self.recording.take_ids.remove(&t.folder);
        self.recording.take_ids.insert(to.to_string_lossy().into_owned(), take);
        self.recording.scanned_at = None;
        Ok(())
    }

    pub fn record_storage() -> Result<(u64, u64), String> {
        let home = data_home()?;
        let recordings = home.join("recordings");
        let at = if recordings.exists() { recordings } else { home };
        crate::sys::disk_space(&at).map_err(|e| format!("the recordings drive could not be read: {e}"))
    }
}
