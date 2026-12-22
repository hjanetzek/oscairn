// SPDX-License-Identifier: MIT
//! Write a CLAP instrument or effect for Oscairn in safe Rust (RFC 0048, "The SDK", layer 3).
//!
//! A plugin is a type implementing [`Plugin`]: its descriptor, its parameter table, its ports and a `render` for
//! each run of samples between two events. [`entry!`] exports one or more of them as a CLAP binary. The crate does
//! the CLAP side: the entry and factory, parameters as atomics, the event loop that splits each block at every
//! event (sample-accurate), state with a version, and the Oscairn extensions (`oscairn.ui` hints, `oscairn.memory`,
//! `oscairn.voice-budget`, `oscairn.asset-dependencies` and the host's `oscairn.assets`). Nothing on the audio
//! thread allocates or locks: the events are read where the host keeps them, the parameters are atomics, and the
//! audio is the host's buffers. See README.md and docs/plugin-porting.md's "The Rust SDK" for what a plugin must
//! still do itself.

pub use clap_sys;
pub use oscairn_clap_sys as sys;

mod ffi;
mod state;
pub mod testing;
pub mod voices;

/// The README's example, compiled.
#[cfg(doctest)]
#[doc = include_str!("../../README.md")]
pub struct ReadmeExample;

#[doc(hidden)]
pub use ffi::{Class, Factory};
pub use state::{read as read_state, write as write_state, SavedState};

use clap_sys::events::clap_event_transport;
use std::ffi::CStr;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The CLAP version the entry announces: the vendored headers' (1.2.10), as the Rust host's.
pub const CLAP_VERSION: clap_sys::version::clap_version = clap_sys::version::clap_version { major: 1, minor: 2, revision: 10 };

/// Who the plugin is: its CLAP descriptor. `id` and `version` must stay the same on every platform; Oscairn keys
/// saved sounds, measured costs and the RFC 0043 claim by them.
#[derive(Clone, Copy, Debug)]
pub struct Descriptor {
    pub id: &'static CStr,
    pub name: &'static CStr,
    pub vendor: &'static CStr,
    pub version: &'static CStr,
    pub description: &'static CStr,
    pub url: &'static CStr,
    /// CLAP features (`clap_sys::plugin_features`): "instrument" or "audio-effect", "note-effect", "stereo", ...
    pub features: &'static [&'static CStr],
}

impl Descriptor {
    /// The fields a plugin usually leaves alone: `Descriptor { id: c"...", name: c"...", ..Descriptor::DEFAULT }`.
    pub const DEFAULT: Descriptor = Descriptor { id: c"", name: c"", vendor: c"", version: c"0.1.0", description: c"", url: c"", features: &[] };
}

/// How a parameter is best shown and played (`oscairn.ui`'s hint): the widget, its priority for small screens and
/// the physical knobs, a role (`sys::oscairn_role`), and its place in a rich view. A layout file
/// (docs/layout-file.md) binds a parameter by its module path, `field` and `index`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hint {
    pub widget: u32,
    pub priority: u32,
    pub range_high: u32,
    pub group: u32,
    pub role: u32,
    pub view: u32,
    pub field: u32,
    pub index: u32,
}

impl Hint {
    pub const NONE: Hint = Hint { widget: 0, priority: 0, range_high: u32::MAX, group: 0, role: 0, view: 0, field: 0, index: 0 };
}

/// One parameter: declared once, in [`Plugin::PARAMS`], from which the crate makes the CLAP parameter, its value
/// texts, its `oscairn.ui` hint and its place in the saved state. Ids are the plugin's forever: a state keeps values
/// by id, and RFC 0043's claim says every id keeps its value and meaning.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub id: u32,
    pub name: &'static str,
    /// The CLAP module path ("Filter/Envelope"): the generated editor's page and tab, and what a layout file names.
    pub module: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// CLAP_PARAM_* flags; automatable by default.
    pub flags: u32,
    /// Shown after the value ("dB", "s", "Hz").
    pub unit: &'static str,
    /// A stepped parameter's value names, from `min` up.
    pub labels: &'static [&'static str],
    pub hint: Hint,
}

use clap_sys::ext::params::{CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_ENUM, CLAP_PARAM_IS_HIDDEN, CLAP_PARAM_IS_STEPPED};

impl Param {
    pub const fn new(id: u32, name: &'static str, min: f64, max: f64, default: f64) -> Param {
        Param { id, name, module: "", min, max, default, flags: CLAP_PARAM_IS_AUTOMATABLE, unit: "", labels: &[], hint: Hint::NONE }
    }
    pub const fn module(mut self, module: &'static str) -> Param {
        self.module = module;
        self
    }
    pub const fn unit(mut self, unit: &'static str) -> Param {
        self.unit = unit;
        self
    }
    pub const fn stepped(mut self) -> Param {
        self.flags |= CLAP_PARAM_IS_STEPPED;
        self
    }
    /// A stepped list of named values, `min` to `min + labels.len() - 1`.
    pub const fn labels(mut self, labels: &'static [&'static str]) -> Param {
        self.labels = labels;
        self.flags |= CLAP_PARAM_IS_STEPPED | CLAP_PARAM_IS_ENUM;
        self
    }
    pub const fn hidden(mut self) -> Param {
        self.flags |= CLAP_PARAM_IS_HIDDEN;
        self
    }
    pub const fn flags(mut self, flags: u32) -> Param {
        self.flags = flags;
        self
    }
    pub const fn widget(mut self, widget: u32) -> Param {
        self.hint.widget = widget;
        self
    }
    pub const fn priority(mut self, priority: u32) -> Param {
        self.hint.priority = priority;
        self
    }
    pub const fn group(mut self, group: u32) -> Param {
        self.hint.group = group;
        self
    }
    pub const fn role(mut self, role: u32) -> Param {
        self.hint.role = role;
        self
    }
    /// Its place in rich view `view` (nonzero): `field` (`sys::oscairn_field`) of `index`.
    pub const fn view(mut self, view: u32, field: u32, index: u32) -> Param {
        self.hint.view = view;
        self.hint.field = field;
        self.hint.index = index;
        self
    }
    pub fn is_stepped(&self) -> bool {
        self.flags & CLAP_PARAM_IS_STEPPED != 0
    }
    /// A value brought into the range (stepped: to a whole step); NaN becomes the default.
    pub fn clamp(&self, value: f64) -> f64 {
        if value.is_nan() {
            return self.default;
        }
        let v = value.clamp(self.min, self.max);
        if self.is_stepped() {
            v.round()
        } else {
            v
        }
    }
    /// The value's text: its label, else the number (whole when stepped) and the unit.
    pub fn text(&self, value: f64) -> String {
        let value = self.clamp(value);
        if let Some(label) = self.labels.get((value - self.min).round().max(0.0) as usize) {
            return (*label).to_owned();
        }
        let number = if self.is_stepped() { format!("{value:.0}") } else { format!("{value:.2}") };
        if self.unit.is_empty() {
            number
        } else {
            format!("{number} {}", self.unit)
        }
    }
    /// A text as [`Param::text`] writes it (or a label, or a leading number) back to a value.
    pub fn parse(&self, text: &str) -> Option<f64> {
        let text = text.trim();
        if let Some(i) = self.labels.iter().position(|l| l.eq_ignore_ascii_case(text)) {
            return Some(self.clamp(self.min + i as f64));
        }
        let number = text.strip_suffix(self.unit).unwrap_or(text).trim();
        number.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| self.clamp(v))
    }
}

/// The parameters' current values, one atomic each in the table's order: written by the host's events on the audio
/// thread (or by a flush or a state load on the main thread), read anywhere without a lock.
pub struct Params {
    table: &'static [Param],
    values: Box<[AtomicU64]>,
}

impl Params {
    pub fn new(table: &'static [Param]) -> Params {
        Params { table, values: table.iter().map(|p| AtomicU64::new(p.default.to_bits())).collect() }
    }
    pub fn table(&self) -> &'static [Param] {
        self.table
    }
    /// Where `id` is in the table. A linear search: tables are small, but a plugin reading many values per sample
    /// keeps the index (or reads once per block).
    pub fn index(&self, id: u32) -> Option<usize> {
        self.table.iter().position(|p| p.id == id)
    }
    /// The value of parameter `id`; 0 for an id the table does not have.
    pub fn get(&self, id: u32) -> f64 {
        self.index(id).map_or(0.0, |i| self.at(i))
    }
    /// The value of the table's `index`th parameter.
    pub fn at(&self, index: usize) -> f64 {
        f64::from_bits(self.values[index].load(Relaxed))
    }
    /// Sets parameter `id`, rounded first when stepped then clamped to its range (the order
    /// splitters.cpp's parameter events use); false for an unknown id.
    pub fn set(&self, id: u32, value: f64) -> bool {
        let Some(i) = self.index(id) else { return false };
        let p = &self.table[i];
        let value = if p.is_stepped() { value.round() } else { value };
        let value = if value.is_nan() { p.default } else { value.clamp(p.min, p.max) };
        self.values[i].store(value.to_bits(), Relaxed);
        true
    }
    /// Sets parameter `id` clamped to its range first, then rounded when stepped ([`Param::clamp`]; the order the
    /// C++ Basic Synth's parameter events use, which differs from `set` only in the sign of a zero).
    pub fn set_clamped(&self, id: u32, value: f64) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.values[i].store(self.table[i].clamp(value).to_bits(), Relaxed);
        true
    }
    /// Sets parameter `id` to `value` exactly, without clamping or step rounding (a state that
    /// already checked its range); false for an unknown id.
    pub fn set_exact(&self, id: u32, value: f64) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.values[i].store(value.to_bits(), Relaxed);
        true
    }
    /// Every parameter back at its default.
    pub fn reset(&self) {
        for (v, p) in self.values.iter().zip(self.table) {
            v.store(p.default.to_bits(), Relaxed);
        }
    }
}

/// An audio port: its name and channel count. The first port of each direction is the main one.
#[derive(Clone, Copy, Debug)]
pub struct AudioPort {
    pub name: &'static str,
    pub channels: u32,
}

impl AudioPort {
    pub const STEREO: AudioPort = AudioPort { name: "Main", channels: 2 };
    pub const MONO: AudioPort = AudioPort { name: "Main", channels: 1 };
}

/// A note port: its name and the dialects it takes (`clap_sys::ext::note_ports::CLAP_NOTE_DIALECT_*`). MIDI note
/// on and off reach [`Plugin::event`] as [`Event::NoteOn`] and [`Event::NoteOff`] (note id -1), so a plugin taking
/// both dialects handles notes once.
#[derive(Clone, Copy, Debug)]
pub struct NotePort {
    pub name: &'static str,
    pub dialects: u32,
}

impl NotePort {
    pub const CLAP_AND_MIDI: NotePort =
        NotePort { name: "Notes", dialects: clap_sys::ext::note_ports::CLAP_NOTE_DIALECT_CLAP | clap_sys::ext::note_ports::CLAP_NOTE_DIALECT_MIDI };
}

/// A note's address as the host gave it. A host matches a NOTE_END (and the voice budget's report) by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: i32,
    pub port: i16,
    pub channel: i16,
    pub key: i16,
}

impl Note {
    /// The address that names every note (a parameter event that is not per-note).
    pub const ANY: Note = Note { id: -1, port: -1, channel: -1, key: -1 };
}

/// What reaches a plugin between runs of samples, at its sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    NoteOn {
        note: Note,
        velocity: f64,
    },
    NoteOff {
        note: Note,
        velocity: f64,
    },
    /// End the note now: a 2 to 5 ms fade, never a cut (docs/plugin-porting.md, "Behaving well").
    Choke(Note),
    /// A per-note expression (`clap_sys::events::CLAP_NOTE_EXPRESSION_*`); volume is linear, 0 to 4.
    Expression {
        note: Note,
        kind: i32,
        value: f64,
    },
    /// A parameter's new value. When `note` is [`Note::ANY`] the crate has already stored it in [`Params`].
    Param {
        id: u32,
        value: f64,
        note: Note,
    },
    /// A modulation offset for a parameter (CLAP_EVENT_PARAM_MOD).
    Modulation {
        id: u32,
        amount: f64,
        note: Note,
    },
    /// Any other short MIDI message (controllers, pitch bend, pressure).
    Midi {
        port: u16,
        data: [u8; 3],
    },
}

/// What `process` returns: whether the host may stop calling it (docs/plugin-porting.md, "Say when you are
/// silent"). Oscairn stops calling a plugin only on [`Status::Sleep`], until audio, an event or a transport change
/// comes for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Continue,
    ContinueIfNotQuiet,
    Tail,
    Sleep,
}

/// A run of samples, or an event's instant: the host's buffers between two events, the parameter values and the
/// output event queue. Everything here is the host's memory or atomics; nothing allocates.
pub struct Block<'a> {
    inputs: &'a [clap_sys::audio_buffer::clap_audio_buffer],
    outputs: &'a [clap_sys::audio_buffer::clap_audio_buffer],
    out: Option<&'a clap_sys::events::clap_output_events>,
    transport: Option<&'a clap_event_transport>,
    params: &'a Params,
    start: u32,
    end: u32,
    rate: f64,
    steady_time: i64,
    frames: u32, // the host's whole block
}

impl<'a> Block<'a> {
    /// Samples in this run (0 while an event is delivered).
    pub fn frames(&self) -> usize {
        (self.end - self.start) as usize
    }
    /// Where this run starts in the host's block.
    pub fn offset(&self) -> u32 {
        self.start
    }
    pub fn rate(&self) -> f64 {
        self.rate
    }
    /// The host's sample clock at this run's start (CLAP steady_time, -1 when it has none).
    pub fn steady_time(&self) -> i64 {
        if self.steady_time < 0 {
            -1
        } else {
            self.steady_time + i64::from(self.start)
        }
    }
    pub fn params(&self) -> &Params {
        self.params
    }
    /// Parameter `id`'s value now.
    pub fn param(&self, id: u32) -> f64 {
        self.params.get(id)
    }
    pub fn transport(&self) -> Option<&clap_event_transport> {
        self.transport
    }
    pub fn output_ports(&self) -> usize {
        self.outputs.len()
    }
    pub fn input_ports(&self) -> usize {
        self.inputs.len()
    }
    /// Output `port`'s channel count (0 for no such port).
    pub fn channels(&self, port: usize) -> usize {
        self.outputs.get(port).map_or(0, |b| b.channel_count as usize)
    }
    /// Input `port`'s channel count (0 for no such port).
    pub fn input_channels(&self, port: usize) -> usize {
        self.inputs.get(port).map_or(0, |b| b.channel_count as usize)
    }
    fn has_channel(buffer: &clap_sys::audio_buffer::clap_audio_buffer, channel: usize) -> bool {
        // SAFETY: data32 holds channel_count channel pointers (CLAP).
        !buffer.data32.is_null() && channel < buffer.channel_count as usize && !unsafe { *buffer.data32.add(channel) }.is_null()
    }
    /// Whether input `port` has a non-null `channel` pointer.
    pub fn input_has_channel(&self, port: usize, channel: usize) -> bool {
        self.inputs.get(port).is_some_and(|b| Self::has_channel(b, channel))
    }
    /// Whether output `port` has a non-null `channel` pointer.
    pub fn output_has_channel(&self, port: usize, channel: usize) -> bool {
        self.outputs.get(port).is_some_and(|b| Self::has_channel(b, channel))
    }
    fn channel(&self, buffer: &clap_sys::audio_buffer::clap_audio_buffer, channel: usize) -> Option<*mut f32> {
        if buffer.data32.is_null() || channel >= buffer.channel_count as usize {
            return None;
        }
        // SAFETY: data32 holds channel_count channel pointers (CLAP).
        let p = unsafe { *buffer.data32.add(channel) };
        (!p.is_null()).then(|| {
            // SAFETY: each channel holds the block's frames; start is within them.
            unsafe { p.add(self.start as usize) }
        })
    }
    /// One channel of an output port, for this run. Before the first run the crate copies each input port into the
    /// output port of the same index (and zeroes the outputs with no input), so an effect works in place here.
    pub fn output(&mut self, port: usize, channel: usize) -> Option<&mut [f32]> {
        let p = self.channel(self.outputs.get(port)?, channel)?;
        // SAFETY: the host's channel, this run's frames; borrowed through &mut self, so no other slice of it lives.
        Some(unsafe { std::slice::from_raw_parts_mut(p, self.frames()) })
    }
    /// The first N channels of an output port at once (`outputs::<2>(0)` for a stereo main port); None when the port
    /// has fewer or the host gave two of them the same memory.
    pub fn outputs<const N: usize>(&mut self, port: usize) -> Option<[&mut [f32]; N]> {
        let buffer = self.outputs.get(port)?;
        let mut pointers = [std::ptr::null_mut(); N];
        for c in 0..N {
            let p = self.channel(buffer, c)?;
            if pointers[..c].contains(&p) {
                return None;
            }
            pointers[c] = p;
        }
        let frames = self.frames();
        // SAFETY: N distinct host channels, this run's frames, borrowed through &mut self.
        Some(pointers.map(|p| unsafe { std::slice::from_raw_parts_mut(p, frames) }))
    }
    /// One channel of an input port, for a side chain; None when the host shares its memory with an output channel
    /// (in-place processing: the input is then already in that output).
    pub fn input(&self, port: usize, channel: usize) -> Option<&[f32]> {
        let p = self.channel(self.inputs.get(port)?, channel)?;
        let shared = self.outputs.iter().any(|b| (0..b.channel_count as usize).any(|c| self.channel(b, c) == Some(p)));
        // SAFETY: the host's channel, this run's frames, written by no output slice (checked above).
        (!shared).then(|| unsafe { std::slice::from_raw_parts(p.cast_const(), self.frames()) })
    }
    /// Tells the host a note and its tail have finished (CLAP_EVENT_NOTE_END) at `start + at`, capped at the block's
    /// frames (it may be the block's end). An instrument sends one for every note it ends, so the host stops
    /// charging it for the voice. False when the host's queue is full.
    pub fn note_end(&mut self, note: Note, at: u32) -> bool {
        let Some(out) = self.out else { return false };
        let event = clap_sys::events::clap_event_note {
            header: clap_sys::events::clap_event_header {
                size: std::mem::size_of::<clap_sys::events::clap_event_note>() as u32,
                time: self.start.saturating_add(at).min(self.frames),
                space_id: clap_sys::events::CLAP_CORE_EVENT_SPACE_ID,
                type_: clap_sys::events::CLAP_EVENT_NOTE_END,
                flags: 0,
            },
            note_id: note.id,
            port_index: note.port,
            channel: note.channel,
            key: note.key,
            velocity: 0.0,
        };
        // SAFETY: the host's queue, during its process or flush call; the event is copied before try_push returns.
        out.try_push.is_some_and(|push| unsafe { push(out, &event.header) })
    }
}

/// The host, as a plugin may call it. `request_process` and `request_callback` are for any thread; `resolve` is
/// main-thread only.
#[derive(Clone, Copy, Debug)]
pub struct Host(*const clap_sys::host::clap_host);
// SAFETY: a clap_host is the host's for the plugin's life; which of its calls a thread may make is CLAP's rule,
// documented on each method.
unsafe impl Send for Host {}
// SAFETY: as Send.
unsafe impl Sync for Host {}

impl Host {
    /// Asks for a process call even while the plugin sleeps (a NOTE_END owed after a state load).
    pub fn request_process(&self) {
        // SAFETY: the host's table; request_process is thread-safe (CLAP).
        unsafe {
            if let Some(f) = (*self.0).request_process {
                f(self.0)
            }
        }
    }
    /// Asks for a full restart (deactivate and activate again), for example after latency changed while active.
    pub fn request_restart(&self) {
        // SAFETY: the host's table; request_restart is thread-safe (CLAP).
        unsafe {
            if let Some(f) = (*self.0).request_restart {
                f(self.0)
            }
        }
    }
    /// Asks for [`Plugin::on_main_thread`] on the main thread.
    pub fn request_callback(&self) {
        // SAFETY: as request_process.
        unsafe {
            if let Some(f) = (*self.0).request_callback {
                f(self.0)
            }
        }
    }
    /// [main-thread, being-activated] Tells the host that [`Plugin::latency`] changed. While already active, call
    /// [`Host::request_restart`] instead.
    pub fn latency_changed(&self) {
        let changed =
            self.extension::<clap_sys::ext::latency::clap_host_latency>(clap_sys::ext::latency::CLAP_EXT_LATENCY.to_bytes_with_nul()).and_then(|e| e.changed);
        if let Some(f) = changed {
            // SAFETY: the host's table, during activation on the main thread (CLAP's rule).
            unsafe { f(self.0) }
        }
    }
    /// [audio-thread] Tells the host that [`Plugin::tail`] changed.
    pub fn tail_changed(&self) {
        let changed = self.extension::<clap_sys::ext::tail::clap_host_tail>(clap_sys::ext::tail::CLAP_EXT_TAIL.to_bytes_with_nul()).and_then(|e| e.changed);
        if let Some(f) = changed {
            // SAFETY: the host's table, on the audio thread (CLAP's rule).
            unsafe { f(self.0) }
        }
    }
    /// [main-thread] Tells the host to read the parameters again (`clap_sys::ext::params::CLAP_PARAM_RESCAN_*`):
    /// RESCAN_INFO after [`Plugin::param_default`] changed, RESCAN_VALUES after the plugin set values itself.
    pub fn rescan_params(&self, flags: u32) {
        let rescan =
            self.extension::<clap_sys::ext::params::clap_host_params>(clap_sys::ext::params::CLAP_EXT_PARAMS.to_bytes_with_nul()).and_then(|e| e.rescan);
        if let Some(f) = rescan {
            // SAFETY: the host's table, on the main thread (the caller's, CLAP's rule for rescan).
            unsafe { f(self.0, flags) }
        }
    }
    fn extension<T>(&self, id: &[u8]) -> Option<&T> {
        // SAFETY: the host's table; get_extension takes a NUL-terminated id (the sys constants are).
        unsafe { (*self.0).get_extension.map(|f| f(self.0, id.as_ptr().cast()).cast::<T>()).and_then(|p| p.as_ref()) }
    }
    /// [main-thread] A local, verified path for an asset (`oscairn.assets`, RFC 0009), and the asset with its
    /// SHA-256 filled in when it had none. Err with the host's reason, or when the host has no `oscairn.assets`.
    pub fn resolve(&self, asset: &Asset) -> Result<(std::path::PathBuf, Asset), String> {
        let ext = [sys::OSCAIRN_EXT_ASSETS.as_slice(), sys::OSCAIRN_EXT_ASSETS_DRAFT_3, sys::OSCAIRN_EXT_ASSETS_DRAFT_2, sys::OSCAIRN_EXT_ASSETS_DRAFT_1]
            .into_iter()
            .find_map(|id| self.extension::<sys::oscairn_host_assets>(id));
        let resolve = ext.and_then(|e| e.resolve).ok_or("the host resolves no assets (oscairn.assets)")?;
        let mut reference = asset.to_ref()?;
        let mut path = vec![0 as std::ffi::c_char; 4096];
        let mut message = [0 as std::ffi::c_char; 512];
        // SAFETY: the host's call with its buffers' true capacities, on the main thread (this method's contract).
        let ok = unsafe { resolve(self.0, &mut reference, path.as_mut_ptr(), path.len() as u32, message.as_mut_ptr(), message.len() as u32) };
        if !ok {
            return Err(text(&message));
        }
        let mut resolved = asset.clone();
        resolved.sha256 = text(&reference.sha256);
        Ok((std::path::PathBuf::from(text(&path)), resolved))
    }
}

/// A C string in a fixed array, up to its NUL.
fn text(chars: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Copies `s` into a fixed C array with its NUL; false when it does not fit.
fn copy(s: &str, to: &mut [std::ffi::c_char]) -> bool {
    let fits = s.len() < to.len();
    let n = s.len().min(to.len().saturating_sub(1));
    for (d, b) in to.iter_mut().zip(&s.as_bytes()[..n]) {
        *d = *b as std::ffi::c_char;
    }
    if let Some(end) = to.get_mut(n) {
        *end = 0;
    }
    fits
}

/// A sound asset the plugin's state uses (RFC 0009): a library, a path in it and its SHA-256 (64 lowercase hex digits,
/// or empty when not known yet), or a sample or waveform by id (`path` "sample:<id>" or "waveform:<id>", `library`
/// empty). State keeps these, never local paths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asset {
    pub library: String,
    pub path: String,
    pub sha256: String,
    /// The plugin plays without it (it keeps a fallback): the host loads it with this asset missing.
    pub optional: bool,
}

impl Asset {
    fn to_ref(&self) -> Result<sys::oscairn_asset_ref, String> {
        let mut r = sys::oscairn_asset_ref { library: [0; 64], path: [0; 1024], sha256: [0; 65] };
        if copy(&self.library, &mut r.library) && copy(&self.path, &mut r.path) && copy(&self.sha256, &mut r.sha256) {
            Ok(r)
        } else {
            Err(format!("asset reference too long: {}/{}", self.library, self.path))
        }
    }
}

/// What activating allocates (`oscairn.memory`, RFC 0025): bytes once per instance, per context, and of assets.
pub type Memory = sys::oscairn_memory;
/// An effect context's shared and per-context resource report (`oscairn.effect-contexts`).
pub type EffectResources = sys::oscairn_effect_resources;
/// A sound context's voice settings from the host (`oscairn.voice-budget`'s set_limits).
pub type VoiceContext = sys::oscairn_voice_budget_context;
/// A sounding note, for the voice budget's `notes` report.
pub type VoiceNote = sys::oscairn_voice_budget_note;
/// A context's least important voices, for the voice budget's draft-2 `importance` report (RFC 0046).
pub type VoiceImportance = sys::oscairn_voice_budget_importance;

/// Whether the host is rendering in real time or offline (`clap.render`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderMode {
    Realtime,
    Offline,
}

/// A CLAP plugin. Every method has a default but [`Plugin::new`] and [`Plugin::render`].
///
/// Threads: `new`, `activate`, `deactivate`, `save`, `load`, `memory` and `assets` run on the main thread;
/// `event`, `render`, `status`, `reset` and the voice budget calls on the audio thread. The crate never runs two of
/// them at once on one instance, so `&mut self` is safe: a main-thread call that comes while a block is being
/// processed (CLAP allows a state save then) waits for the block to end, and a block that would start while one runs
/// is output as silence instead of waiting (Oscairn never does either: it keeps control calls and blocks apart).
pub trait Plugin: Sized + Send + 'static {
    const DESCRIPTOR: Descriptor;
    const PARAMS: &'static [Param] = &[];
    const AUDIO_INPUTS: &'static [AudioPort] = &[];
    const AUDIO_OUTPUTS: &'static [AudioPort] = &[];
    const NOTE_INPUTS: &'static [NotePort] = &[];
    const NOTE_OUTPUTS: &'static [NotePort] = &[];
    /// The version of what [`Plugin::save`] writes. Raise it when that changes, and keep [`Plugin::load`] reading
    /// every older one: RFC 0043's claim (`oscairn-sign plugin-package --opens-state-from`) promises it.
    const STATE_VERSION: u32 = 1;

    /// Offer `oscairn.memory` ([`Plugin::memory`]).
    const DECLARES_MEMORY: bool = false;
    /// Offer `oscairn.effect-contexts` ([`Plugin::create_effect_context`] and [`Plugin::effect_resources`]).
    const EFFECT_CONTEXTS: bool = false;
    /// Offer `clap.render` ([`Plugin::has_hard_realtime_requirement`] and [`Plugin::set_render_mode`]).
    const RENDER_MODE: bool = false;
    /// Offer `oscairn.asset-dependencies` ([`Plugin::assets`]).
    const LISTS_ASSETS: bool = false;
    /// Offer `oscairn.voice-budget` draft 1: [`Plugin::set_voice_limits`], [`Plugin::active_voices`] and
    /// [`Plugin::voice_notes`].
    const VOICE_BUDGET: bool = false;
    /// With [`Plugin::VOICE_BUDGET`], offer draft 2 too: [`Plugin::voice_importance`].
    const VOICE_IMPORTANCE: bool = false;
    /// Every voice follows CLAP_NOTE_EXPRESSION_VOLUME, so the host's own fade before a choke works.
    const HONORS_VOLUME: bool = false;
    /// Apply every event before rendering the block, ignoring CLAP event times (the C++ Split and
    /// Join do: a parameter change inside the block applies to the whole block). `render` is called
    /// once for the whole block; `event` receives every event first with an empty run.
    const EVENTS_BEFORE_RENDER: bool = false;
    /// Apply a parameter event's value with [`Params::set_clamped`] (clamp, then round a stepped value) rather than
    /// [`Params::set`] (round, then clamp).
    const CLAMP_BEFORE_ROUND: bool = false;

    /// [main-thread] A new instance with every parameter at its default. Allocate here or in `activate`, never in
    /// `render`.
    fn new(host: Host) -> Self;
    /// [main-thread] Whether this plugin accepts activation at `rate`.
    fn accepts_rate(_rate: f64) -> bool {
        true
    }
    /// [main-thread] Size rate-dependent buffers and clear voices and tails: a host activates again at a new rate,
    /// and an instance that has played must sound as a fresh one.
    fn activate(&mut self, _rate: f64, _max_frames: u32) {}
    fn deactivate(&mut self) {}
    /// [audio-thread] End every voice at once, keep the parameter values; a note in the next block must sound.
    fn reset(&mut self) {}
    /// [audio-thread] An event at its own sample time (even when it comes after a later-timed event), before the
    /// run of samples that follows it.
    fn event(&mut self, _event: &Event, _block: &mut Block) {}
    /// [audio-thread] Renders one run of samples between two events. The crate calls it once at the end of every
    /// block for the remaining run, possibly with zero frames; events outside the core event space are ignored.
    fn render(&mut self, block: &mut Block);
    /// [audio-thread] Whether the host's audio buffers fit this plugin; false makes `process` return
    /// CLAP_PROCESS_ERROR without touching the outputs.
    fn buffers_ok(&self, _block: &Block) -> bool {
        true
    }
    /// [audio-thread] After the block: [`Status::Sleep`] when the plugin makes no sound until something comes for it
    /// (no voice, no tail). `input_silent`: every input sample of the block was zero (true with no inputs).
    fn status(&self, _input_silent: bool) -> Status {
        Status::Continue
    }
    /// [main-thread] What [`Plugin::request_callback`](Host::request_callback) asked for.
    fn on_main_thread(&mut self) {}

    /// [main-thread] Writes the whole saved state in this plugin's own format (for a plugin whose
    /// non-SDK build saved its own format), from the current parameter values. Return false to let
    /// the crate save the parameters and [`Plugin::save`]'s body in its own format.
    fn save_state(&self, _params: &Params, _out: &mut Vec<u8>) -> bool {
        false
    }
    /// [main-thread] The state beyond the parameter values (which the crate saves itself), in this plugin's own
    /// format, version [`Plugin::STATE_VERSION`]. Deterministic, the same on every CPU architecture.
    fn save(&self, _body: &mut Vec<u8>) {}
    /// [main-thread] A saved state: `version` is the [`Plugin::STATE_VERSION`] that wrote `body`, and `params`
    /// already holds its values (every parameter it did not name at its default). Keep nothing from the last state
    /// that this one does not set. On Err the crate puts the parameters back as they were.
    fn load(&mut self, _version: u32, _body: &[u8], _params: &Params) -> Result<(), String> {
        Ok(())
    }
    /// [main-thread] A state this crate did not write (one a plugin's earlier, non-SDK build saved), whole; `params`
    /// is at the defaults. A port to this crate reads its old states here.
    fn load_foreign(&mut self, _bytes: &[u8], _params: &Params) -> Result<(), String> {
        Err("not a state this plugin saved".into())
    }
    /// [main-thread] Parameter `id`'s default when it is not the table's: a plugin whose models set defaults returns
    /// the loaded model's here, and calls [`Host::rescan_params`] with CLAP_PARAM_RESCAN_INFO when it changes.
    /// Clamped to the parameter's range.
    fn param_default(&self, _id: u32) -> Option<f64> {
        None
    }
    /// [main-thread] Whether parameter `id` is hidden (`CLAP_PARAM_IS_HIDDEN`) when it differs from the table's
    /// `.hidden()` flag: `Some(true)` hides it, `Some(false)` shows it, `None` keeps the table's flag. Call
    /// [`Host::rescan_params`] with CLAP_PARAM_RESCAN_INFO when it changes.
    fn param_hidden(&self, _id: u32) -> Option<bool> {
        None
    }
    /// [main-thread] A value's text; the default is [`Param::text`]. Return Err(()) to refuse the value.
    fn value_to_text(id: u32, value: f64) -> Result<String, ()> {
        Self::PARAMS.iter().find(|p| p.id == id).map(|p| p.text(value)).ok_or(())
    }
    /// [main-thread] Parameter `id`'s value from `text`; the default is [`Param::parse`]. Return Err(()) to refuse.
    fn text_to_value(id: u32, text: &str) -> Result<f64, ()> {
        Self::PARAMS.iter().find(|p| p.id == id).and_then(|p| p.parse(text)).ok_or(())
    }

    /// [main-thread, being-activated or active] Latency in samples (`clap.latency`); 0 when none.
    fn latency(&self) -> u32 {
        0
    }
    /// [main-thread or audio-thread] Tail length in samples (`clap.tail`); 0 when none, `>= i32::MAX as u32` for
    /// infinite. Must not allocate or lock.
    fn tail(&self) -> u32 {
        0
    }
    /// [main-thread] Whether the plugin requires real-time processing (`clap.render`, when [`Plugin::RENDER_MODE`] is
    /// set).
    fn has_hard_realtime_requirement(&self) -> bool {
        false
    }
    /// [main-thread] Applies a rendering mode (`clap.render`, when [`Plugin::RENDER_MODE`] is set). Return false if
    /// the mode cannot be applied.
    fn set_render_mode(&mut self, _mode: RenderMode) -> bool {
        true
    }
    /// [main-thread] Creates a sibling effect context sharing this instance's engine state (for example via `Arc`),
    /// with its own `host`, parameters and lifecycle (`oscairn.effect-contexts`, when [`Plugin::EFFECT_CONTEXTS`] is
    /// set). Return None when capacity is exhausted or unsupported.
    fn create_effect_context(&self, _host: Host) -> Option<Self> {
        None
    }
    /// [main-thread] Shared and per-context memory usage, context capacity and prepared count (including this
    /// instance), and whether the tail is still active (`oscairn.effect-contexts`).
    fn effect_resources(&self) -> Option<EffectResources> {
        None
    }

    /// [main-thread] What activating at this rate and block size would allocate for the current state, without
    /// allocating it; None when not known.
    fn memory(&self, _rate: f64, _max_frames: u32) -> Option<Memory> {
        None
    }
    /// [main-thread] Every asset the current state uses.
    fn assets(&self, _out: &mut Vec<Asset>) {}

    /// [audio-thread] The voices the instance may keep from the next block on (0: as many as it holds), and each
    /// context's settings; give up the voices past them at the start of the next block, faded.
    fn set_voice_limits(&mut self, _limit: u32, _contexts: &[VoiceContext]) {}
    /// [audio-thread] The voices sounding now, fading ones included, and one voice's cost estimate in microseconds a
    /// block (0: none).
    fn active_voices(&self) -> (u32, f64) {
        (0, 0.0)
    }
    /// [audio-thread] Each sounding note; returns how many it wrote.
    fn voice_notes(&self, _out: &mut [VoiceNote]) -> usize {
        0
    }
    /// [audio-thread] Each sounding context's least important voices (voice-budget.h says the order); returns how
    /// many contexts it wrote.
    fn voice_importance(&self, _out: &mut [VoiceImportance]) -> usize {
        0
    }
}

/// Exports plugins as this binary's `clap_entry`: `oscairn_plugin::entry!(Gain, Sine);` once, at the crate's root
/// (a `cdylib`). One binary may hold several plugins; each needs its own id.
#[macro_export]
macro_rules! entry {
    ($($plugin:ty),+ $(,)?) => {
        #[doc(hidden)]
        static OSCAIRN_PLUGIN_FACTORY: $crate::Factory = $crate::Factory::new(&[$($crate::Class::of::<$plugin>()),+]);
        #[doc(hidden)]
        unsafe extern "C" fn oscairn_plugin_get_factory(id: *const ::std::ffi::c_char) -> *const ::std::ffi::c_void {
            // SAFETY: the host's NUL-terminated id (CLAP).
            unsafe { OSCAIRN_PLUGIN_FACTORY.get(id) }
        }
        /// The CLAP entry point.
        #[no_mangle]
        #[allow(non_upper_case_globals)]
        pub static clap_entry: $crate::clap_sys::entry::clap_plugin_entry = $crate::clap_sys::entry::clap_plugin_entry {
            clap_version: $crate::CLAP_VERSION,
            init: Some($crate::Factory::init),
            deinit: Some($crate::Factory::deinit),
            get_factory: Some(oscairn_plugin_get_factory),
        };
    };
}
