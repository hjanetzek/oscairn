// SPDX-License-Identifier: AGPL-3.0-or-later
//! cpal's devices and streams, as a Rust API (`list`, `describe`, `open`, `Stream`) and behind the C table: names as the engine's earlier JUCE layer listed them (an ALSA device by its description,
//! or its address), a stream per direction opened stopped, errors counted for the engine to read.

use crate::core::{block_frames, input_block, Core, Process, Ring, Sample, Stats, MAX_CHANNELS};
use crate::{midi, put};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, Error, ErrorKind, InputCallbackInfo, OutputCallbackInfo, SampleFormat, StreamConfig, SupportedBufferSize, SupportedStreamConfigRange};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const RATES: [u32; 11] = [8000, 11025, 16000, 22050, 32000, 44100, 48000, 88200, 96000, 176400, 192000];

#[repr(C)]
pub struct Caps {
    pub max_channels: u32,
    pub default_rate: u32,
    pub rate_count: u32,
    pub rates: [u32; 16],
    pub buffer_min: u32,
    pub buffer_max: u32,
}

/// A stream to open: names as listed (or an address; empty: the default); 0 for the device's own rate or frames.
pub struct Request<'a> {
    pub output: &'a str,
    pub input: &'a str,
    pub output_channels: u32,
    pub input_channels: u32,
    pub exact_channels: bool,
    pub rate: u32,
    pub frames: u32,
}

/// What was opened.
pub struct Info {
    pub output: String,
    pub input: String,
    pub output_channels: u32,
    pub input_channels: u32,
    pub rate: u32,
    pub frames: u32,
    pub format: &'static str,
}

type CProcess = unsafe extern "C" fn(user: *mut c_void, inputs: *const *const f32, num_inputs: u32, outputs: *const *mut f32, num_outputs: u32, frames: u32);

#[repr(C)]
pub struct CRequest {
    output: *const c_char,
    input: *const c_char,
    output_channels: u32,
    input_channels: u32,
    exact_channels: i32,
    rate: u32,
    frames: u32,
    process: Option<CProcess>,
    user: *mut c_void,
}

#[repr(C)]
pub struct CInfo {
    output: [c_char; 256],
    input: [c_char; 256],
    output_channels: u32,
    input_channels: u32,
    rate: u32,
    frames: u32,
    format: [c_char; 8],
}

#[repr(C)]
pub struct StatsOut {
    pub callbacks: u64,
    /// -1: this host reports none.
    pub xruns: i64,
    pub input_short: u64,
    pub errors: u64,
    pub latency_ns: u64,
    pub lost: i32,
    reserved: i32,
}

/// An open stream. Dropping it waits for the callback to end.
pub struct Stream {
    // Dropped in this order: the output (which reads the ring) first.
    _output: cpal::Stream,
    _input: Option<cpal::Stream>,
    stats: Arc<Stats>,
    error: Arc<Mutex<String>>,
}

impl Stream {
    /// Callbacks begin.
    pub fn start(&self) -> Result<(), String> {
        if let Some(input) = &self._input {
            input.play().map_err(|e| e.to_string())?;
        }
        self._output.play().map_err(|e| e.to_string())
    }

    pub fn stats(&self) -> StatsOut {
        let s = &self.stats;
        StatsOut {
            callbacks: s.callbacks.load(Relaxed),
            xruns: if s.reports_xruns.load(Relaxed) != 0 { s.xruns.load(Relaxed) as i64 } else { -1 },
            input_short: s.input_short.load(Relaxed),
            errors: s.errors.load(Relaxed),
            latency_ns: s.latency_ns.load(Relaxed),
            lost: s.lost.load(Relaxed),
            reserved: 0,
        }
    }

    /// The last error the device reported other than an xrun, or "".
    pub fn last_error(&self) -> String {
        self.error.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

#[repr(C)]
pub struct Api {
    abi: u32,
    list: unsafe extern "C" fn(i32, *mut c_char, u64) -> i32,
    describe: unsafe extern "C" fn(*const c_char, i32, *mut Caps) -> i32,
    open: unsafe extern "C" fn(*const CRequest, *mut CInfo, *mut c_char, u64) -> *mut Stream,
    start: unsafe extern "C" fn(*mut Stream, *mut c_char, u64) -> i32,
    stats: unsafe extern "C" fn(*mut Stream, *mut StatsOut),
    close: unsafe extern "C" fn(*mut Stream),
    generation: extern "C" fn() -> u64,
    last_error: unsafe extern "C" fn(*mut Stream, *mut c_char, u64),
    midi_list: unsafe extern "C" fn(i32, *mut c_char, u64) -> i32,
    midi_open: unsafe extern "C" fn(i32, *const c_char, midi::Receive, *mut c_void, *mut c_char, u64) -> *mut midi::Port,
    midi_send: unsafe extern "C" fn(*mut midi::Port, *const u8, u32) -> i32,
    midi_close: unsafe extern "C" fn(*mut midi::Port),
    midi_generation: extern "C" fn() -> u64,
}

static API: Api = Api {
    abi: 2,
    list: c_list,
    describe: c_describe,
    open: c_open,
    start: c_start,
    stats: c_stats,
    close: c_close,
    generation: c_generation,
    last_error: c_last_error,
    midi_list: c_midi_list,
    midi_open: c_midi_open,
    midi_send: c_midi_send,
    midi_close: c_midi_close,
    midi_generation: c_midi_generation,
};

pub fn api() -> *const Api {
    &API
}

struct Entry {
    /// The name as the hint describes it, which two devices may share.
    raw: String,
    name: String,
    id: String,
    device: Device,
}

/// Every device of a direction, the default first, named as JUCE listed ALSA's: the hint's description lines joined
/// by "; " (a CoreAudio device by its name).
fn raw_entries(input: bool) -> Vec<Entry> {
    let host = cpal::default_host();
    let mut list: Vec<Entry> = Vec::new();
    let named = |d: Device| {
        let desc = d.description().ok()?;
        let lines: Vec<&str> = desc.extended().collect();
        let raw = if lines.len() > 1 { lines.join("; ") } else { desc.name().to_string() };
        let id = d.id().map(|i| i.to_string()).unwrap_or_default();
        Some(Entry { name: raw.clone(), raw, id, device: d })
    };
    if let Some(entry) = (if input { host.default_input_device() } else { host.default_output_device() }).and_then(named) {
        list.push(entry);
    }
    if let Ok(devices) = host.devices() {
        for d in devices {
            if !(if input { d.supports_input() } else { d.supports_output() }) {
                continue;
            }
            if let Some(entry) = named(d) {
                if !list.iter().any(|e| e.id == entry.id) {
                    list.push(entry);
                }
            }
        }
    }
    list
}

/// A card addressed by its number (`hw:CARD=1,DEV=0`), which cpal lists beside the hint that names the same card.
fn numbered(id: &str) -> bool {
    id.split("CARD=").nth(1).and_then(|t| t.split(',').next()).is_some_and(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit()))
}

/// The devices as listed: a numbered card with a hint of the same description left out, and a name two still share
/// carrying its address too.
fn entries(input: bool) -> Vec<Entry> {
    let all = raw_entries(input);
    let keep: Vec<bool> = all.iter().map(|e| !(numbered(&e.id) && all.iter().any(|o| o.raw == e.raw && !numbered(&o.id)))).collect();
    let mut list: Vec<Entry> = all.into_iter().zip(keep).filter(|(_, k)| *k).map(|(e, _)| e).collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for e in &list {
        *count.entry(e.raw.clone()).or_default() += 1;
    }
    for e in &mut list {
        if count[&e.raw] > 1 {
            e.name = format!("{} ({})", e.raw, e.id);
        }
    }
    list
}

/// The ALSA/system address a name may carry, in `hw:CARD=n,DEV=m` form (`hw:0` is `CARD=0,DEV=0`).
/// The names a listing gives two shared-description devices carry their addresses; a bare `hw:...` address is one too.
fn address_of(name: &str) -> Option<String> {
    for token in name.split(char::is_whitespace) {
        let token = token.trim_matches(['(', ')', '[', ']']);
        let Some(rest) = token.strip_prefix("hw:") else { continue };
        let Some((card, dev)) = card_dev(rest) else { continue };
        return Some(format!("hw:CARD={card},DEV={dev}"));
    }
    None
}

/// An `hw:` body as card and device: `CARD=n,DEV=m`, or `n,m` (a lone `n` is device 0); None if not one.
fn card_dev(rest: &str) -> Option<(String, String)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (card, dev) = if let Some(t) = rest.strip_prefix("CARD=") {
        let (card, dev) = t.split_once(",DEV=")?;
        (card.to_string(), dev.to_string())
    } else if digits(rest) || (rest.contains(',') && rest.split(',').all(digits)) {
        let mut parts = rest.split(',');
        let card = parts.next()?.to_string();
        let dev = parts.next().unwrap_or("0").to_string();
        (card, dev)
    } else {
        return None;
    };
    (digits(&card) && digits(&dev)).then_some((card, dev))
}

/// A name folded for comparing: each run of whitespace is one space, and a space before punctuation vanishes
/// (JUCE listed `"nocodec, ; Direct hardware"` where cpal lists `"nocodec,; Direct hardware"`).
fn canon(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut space = false;
    for c in name.chars() {
        if c.is_whitespace() {
            space = true;
        } else if c.is_ascii_punctuation() {
            out.push(c);
            space = false;
        } else {
            if space && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push(c);
            space = false;
        }
    }
    out
}

/// Which listed device a saved name picks: the exact listed name or address first, then by its ALSA/system
/// address when the name carries one, then by its name once whitespace collapses and spaces before punctuation
/// vanish. A genuinely different device matches none.
fn pick(name: &str, listed: &[(&str, &str)]) -> Option<usize> {
    if let Some(at) = listed.iter().position(|(n, id)| *n == name || *id == name) {
        return Some(at);
    }
    if let Some(address) = address_of(name) {
        if let Some(at) = listed.iter().position(|(_, id)| *id == address) {
            return Some(at);
        }
    }
    let want = canon(name);
    listed.iter().position(|(n, _)| canon(n) == want)
}

/// A device by its listed name, its address (`hw:1,0`, `hw:CARD=X,DEV=0`) or cpal's identifier; empty: the default.
/// Found by an address, it is the device as listed.
fn find(name: &str, input: bool) -> Result<Entry, String> {
    let list = entries(input);
    if name.is_empty() {
        return list.into_iter().next().ok_or_else(|| format!("no audio {} device", if input { "input" } else { "output" }));
    }
    let listed: Vec<(&str, &str)> = list.iter().map(|e| (e.name.as_str(), e.id.as_str())).collect();
    if let Some(at) = pick(name, &listed) {
        return Ok(list.into_iter().nth(at).unwrap());
    }
    let host = cpal::default_host();
    let prefix = host.id().to_string();
    let device = format!("{prefix}:{name}").parse().ok().and_then(|id| host.device_by_id(&id)).ok_or_else(|| format!("no audio {} device is named {name}", if input { "input" } else { "output" }))?;
    let id = device.id().map(|i| i.to_string()).unwrap_or_default();
    let raw = raw_entries(input).into_iter().find(|e| e.id == id).map(|e| e.raw);
    // Its twin in the list, the same hardware by another address, or itself.
    if let Some(twin) = raw.as_ref().and_then(|r| list.into_iter().find(|e| &e.raw == r)) {
        return Ok(twin);
    }
    Ok(Entry { raw: raw.unwrap_or_else(|| name.to_string()), name: name.to_string(), id, device })
}

fn rank(f: SampleFormat) -> Option<u8> {
    match f {
        SampleFormat::F32 => Some(0),
        SampleFormat::I32 => Some(1),
        SampleFormat::I16 => Some(2),
        _ => None,
    }
}

fn ranges(device: &Device, input: bool) -> Result<Vec<SupportedStreamConfigRange>, String> {
    let r = if input { device.supported_input_configs().map(|i| i.collect::<Vec<_>>()) } else { device.supported_output_configs().map(|i| i.collect::<Vec<_>>()) };
    r.map(|v| v.into_iter().filter(|c| rank(c.sample_format()).is_some()).collect()).map_err(|e| e.to_string())
}

/// The devices of a direction by name, the default first.
pub fn list(input: bool) -> Vec<String> {
    entries(input).into_iter().map(|e| e.name).collect()
}

/// What a device offers, asked without playing; None if it cannot say (busy, gone).
pub fn describe(name: &str, input: bool) -> Option<Caps> {
    find(name, input).ok().and_then(|e| device_caps(&e.device, input))
}

fn device_caps(device: &Device, input: bool) -> Option<Caps> {
    let ranges = ranges(device, input).ok()?;
    if ranges.is_empty() {
        return None;
    }
    let mut caps = Caps { max_channels: 0, default_rate: 0, rate_count: 0, rates: [0; 16], buffer_min: 0, buffer_max: 0 };
    caps.max_channels = ranges.iter().map(|r| u32::from(r.channels())).max().unwrap_or(0);
    for rate in RATES {
        if ranges.iter().any(|r| r.min_sample_rate() <= rate && rate <= r.max_sample_rate()) {
            caps.rates[caps.rate_count as usize] = rate;
            caps.rate_count += 1;
        }
    }
    caps.default_rate = (if input { device.default_input_config() } else { device.default_output_config() }).map(|c| c.sample_rate()).unwrap_or(caps.rates[0]);
    for r in &ranges {
        if let SupportedBufferSize::Range { min, max } = *r.buffer_size() {
            caps.buffer_min = if caps.buffer_min == 0 { min } else { caps.buffer_min.min(min) };
            caps.buffer_max = caps.buffer_max.max(max);
        }
    }
    Some(caps)
}

unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the caller's C string.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

unsafe extern "C" fn c_list(input: i32, buffer: *mut c_char, size: u64) -> i32 {
    let names = list(input != 0);
    put(&names.join("\n"), buffer, size);
    names.len() as i32
}

unsafe extern "C" fn c_describe(name: *const c_char, input: i32, caps: *mut Caps) -> i32 {
    // SAFETY: the engine's C string.
    let name = unsafe { text(name) };
    match describe(&name, input != 0) {
        Some(c) => {
            // SAFETY: the engine's struct.
            unsafe { caps.write(c) };
            0
        }
        None => -1,
    }
}

/// The channel count to open of those a device offers: exactly `want`, or not exactly: the most it has up to the request (a mono device
/// folds), else the fewest above it (an 8-channel interface plays the request in its first channels and leaves the rest silent, as the
/// engine's channel map does).
pub fn pick_channels(have: &[u32], want: u32, exact: bool) -> Option<u32> {
    if exact {
        return have.iter().copied().find(|&c| c == want);
    }
    have.iter().copied().filter(|&c| c <= want).max().or_else(|| have.iter().copied().filter(|&c| c > want).min())
}

/// The buffers are made for every channel a device opens, so the count it reports is bounded.
fn check_channels(channels: u32, direction: &str) -> Result<(), String> {
    if channels as usize > MAX_CHANNELS {
        return Err(format!("it opens {channels} {direction} channels, more than the {MAX_CHANNELS} this engine takes"));
    }
    Ok(())
}

/// The block asked for, within the device's range (even one reported backward).
pub fn pick_frames(min: u32, max: u32, want: u32) -> u32 {
    want.max(min).min(max)
}

/// The configuration to open `device` in: channels (exactly, or as many as it has up to them), rate and buffer.
fn choose(device: &Device, input: bool, want: u32, exact: bool, rate: u32, frames: u32) -> Result<(StreamConfig, SampleFormat), String> {
    let ranges = ranges(device, input)?;
    let direction = if input { "input" } else { "output" };
    if ranges.is_empty() {
        return Err(format!("it offers no {direction} format this engine plays (f32, 32-bit or 16-bit integers)"));
    }
    let have: Vec<u32> = ranges.iter().map(|r| u32::from(r.channels())).collect();
    let channels = pick_channels(&have, want, exact);
    let Some(channels) = channels else {
        return Err(format!("it has no {want}-channel {direction} (it offers {})", have.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")));
    };
    check_channels(channels, direction)?;
    let rate = if rate > 0 { rate } else { (if input { device.default_input_config() } else { device.default_output_config() }).map(|c| c.sample_rate()).unwrap_or(48000) };
    let best = ranges
        .iter()
        .filter(|r| u32::from(r.channels()) == channels && r.min_sample_rate() <= rate && rate <= r.max_sample_rate())
        .min_by_key(|r| rank(r.sample_format()).unwrap_or(u8::MAX))
        .ok_or_else(|| format!("{rate} Hz is not a sample rate it offers"))?;
    let size = match (*best.buffer_size(), frames) {
        (_, 0) => BufferSize::Default,
        (SupportedBufferSize::Range { min, max }, f) => BufferSize::Fixed(pick_frames(min, max, f)),
        (SupportedBufferSize::Unknown, f) => BufferSize::Fixed(f),
    };
    Ok((StreamConfig { channels: channels as u16, sample_rate: rate, buffer_size: size }, best.sample_format()))
}

fn on_error(stats: &Stats, error: &Mutex<String>, e: Error) {
    match e.kind() {
        ErrorKind::Xrun => {
            stats.xruns.fetch_add(1, Relaxed);
        }
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {}
        kind => {
            if matches!(kind, ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) {
                stats.lost.store(1, Relaxed);
            }
            stats.errors.fetch_add(1, Relaxed);
            if let Ok(mut last) = error.lock() {
                *last = e.to_string();
            }
        }
    }
}

fn build_output<T: Sample + cpal::SizedSample>(device: &Device, config: StreamConfig, mut core: Core, stats: Arc<Stats>, error: Arc<Mutex<String>>) -> Result<cpal::Stream, Error> {
    let (s, e) = (stats.clone(), error);
    device.build_output_stream::<T, _, _>(
        config,
        move |data: &mut [T], info: &OutputCallbackInfo| {
            let t = info.timestamp();
            stats.latency_ns.store(t.playback.duration_since(t.callback).as_nanos() as u64, Relaxed);
            core.output(data);
        },
        move |err| on_error(&s, &e, err),
        None::<Duration>,
    )
}

fn build_input<T: Sample + cpal::SizedSample>(device: &Device, config: StreamConfig, ring: Arc<Ring>, stats: Arc<Stats>, error: Arc<Mutex<String>>) -> Result<cpal::Stream, Error> {
    let s = stats.clone();
    device.build_input_stream::<T, _, _>(config, move |data: &[T], _: &InputCallbackInfo| input_block(&ring, &s, data), move |err| on_error(&stats, &error, err), None::<Duration>)
}

fn format_name(f: SampleFormat) -> &'static str {
    match f {
        SampleFormat::F32 => "f32",
        SampleFormat::I32 => "i32",
        _ => "i16",
    }
}

/// Opens a stream, stopped. `process` is called on the device's thread until the stream is dropped.
pub fn open(r: &Request, process: Process) -> Result<(Stream, Info), String> {
    let out = find(r.output, false)?;
    let (out_config, out_format) = choose(&out.device, false, r.output_channels, r.exact_channels, r.rate, r.frames)?;
    let in_side = if r.input_channels > 0 {
        let input = find(r.input, true)?;
        let (config, format) = choose(&input.device, true, r.input_channels, r.exact_channels, out_config.sample_rate, r.frames)?;
        if config.sample_rate != out_config.sample_rate {
            return Err("the input and output devices do not share a sample rate".into());
        }
        Some((input, config, format))
    } else {
        None
    };
    let frames = match out_config.buffer_size {
        BufferSize::Fixed(f) => f,
        BufferSize::Default => 0,
    };
    let in_channels = in_side.as_ref().map_or(0, |s| usize::from(s.1.channels));
    let stats = Arc::new(Stats::default());
    stats.reports_xruns.store(i64::from(cfg!(target_os = "linux")), Relaxed);
    let error = Arc::new(Mutex::new(String::new()));
    let max_frames = block_frames(frames);
    let ring = (in_channels > 0).then(|| {
        let ring = Arc::new(Ring::new(in_channels * max_frames * 4));
        // Two blocks of silence ahead, so the output finds the input's blocks whatever their phase.
        let ahead = in_channels * (frames as usize).clamp(128, max_frames) * 2;
        ring.write(std::iter::repeat_n(0.0, ahead));
        ring
    });
    let core = Core::new(usize::from(out_config.channels), in_channels, max_frames, process, ring.clone(), stats.clone());
    let to_error = |e: Error| e.to_string();
    let input_stream = match (&in_side, &ring) {
        (Some((device, config, format)), Some(ring)) => Some(match format {
            SampleFormat::F32 => build_input::<f32>(&device.device, *config, ring.clone(), stats.clone(), error.clone()),
            SampleFormat::I32 => build_input::<i32>(&device.device, *config, ring.clone(), stats.clone(), error.clone()),
            _ => build_input::<i16>(&device.device, *config, ring.clone(), stats.clone(), error.clone()),
        }
        .map_err(to_error)?),
        _ => None,
    };
    let output_stream = match out_format {
        SampleFormat::F32 => build_output::<f32>(&out.device, out_config, core, stats.clone(), error.clone()),
        SampleFormat::I32 => build_output::<i32>(&out.device, out_config, core, stats.clone(), error.clone()),
        _ => build_output::<i16>(&out.device, out_config, core, stats.clone(), error.clone()),
    }
    .map_err(to_error)?;
    let actual = output_stream.buffer_size().unwrap_or(frames);
    let info = Info {
        output: out.name,
        input: in_side.map_or_else(String::new, |(device, ..)| device.name),
        output_channels: u32::from(out_config.channels),
        input_channels: in_channels as u32,
        rate: out_config.sample_rate,
        frames: actual,
        format: format_name(out_format),
    };
    Ok((Stream { _output: output_stream, _input: input_stream, stats, error }, info))
}

fn fill(target: &mut [c_char], text: &str) {
    put(text, target.as_mut_ptr(), target.len() as u64);
}

/// The engine's C callback and the channel pointers it is handed, their room made once.
struct CCallback {
    process: CProcess,
    user: *mut c_void,
    inputs: Vec<*const f32>,
    outputs: Vec<*mut f32>,
}

// SAFETY: the engine's callback state is made to be called from the device's thread; the pointers are set anew in each call.
unsafe impl Send for CCallback {}

impl CCallback {
    fn call(&mut self, inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: u32) {
        self.inputs.clear();
        self.inputs.extend(inputs.iter().map(|c| c.as_ptr()));
        self.outputs.clear();
        self.outputs.extend(outputs.iter_mut().map(|c| c.as_mut_ptr()));
        // SAFETY: each channel holds `frames` samples; the engine's callback is not re-entered (one device thread).
        unsafe { (self.process)(self.user, self.inputs.as_ptr(), self.inputs.len() as u32, self.outputs.as_ptr(), self.outputs.len() as u32, frames) };
    }
}

/// A C callback as the `Process` a stream takes.
///
/// # Safety
/// `process` may be called with `user` from another thread for as long as the result lives.
pub unsafe fn c_callback(process: CProcess, user: *mut c_void) -> Process {
    let mut callback = CCallback { process, user, inputs: Vec::with_capacity(MAX_CHANNELS), outputs: Vec::with_capacity(MAX_CHANNELS) };
    Box::new(move |inputs, outputs, frames| callback.call(inputs, outputs, frames))
}

unsafe extern "C" fn c_open(request: *const CRequest, info: *mut CInfo, error: *mut c_char, size: u64) -> *mut Stream {
    // SAFETY: the engine's request.
    let r = unsafe { &*request };
    // SAFETY: the engine's C strings.
    let (output, input) = unsafe { (text(r.output), text(r.input)) };
    let opened = r.process.ok_or_else(|| "no callback".to_string()).and_then(|process| {
        let request = Request {
            output: &output,
            input: &input,
            output_channels: r.output_channels,
            input_channels: r.input_channels,
            exact_channels: r.exact_channels != 0,
            rate: r.rate,
            frames: r.frames,
        };
        // SAFETY: the engine's callback and its state, which outlives the stream.
        open(&request, unsafe { c_callback(process, r.user) })
    });
    match opened {
        Ok((stream, i)) => {
            let mut c = CInfo { output: [0; 256], input: [0; 256], output_channels: i.output_channels, input_channels: i.input_channels, rate: i.rate, frames: i.frames, format: [0; 8] };
            fill(&mut c.output, &i.output);
            fill(&mut c.input, &i.input);
            fill(&mut c.format, i.format);
            // SAFETY: the engine's struct.
            unsafe { info.write(c) };
            Box::into_raw(Box::new(stream))
        }
        Err(e) => {
            put(&e, error, size);
            std::ptr::null_mut()
        }
    }
}

unsafe extern "C" fn c_start(stream: *mut Stream, error: *mut c_char, size: u64) -> i32 {
    // SAFETY: a stream this library made and the engine has not closed.
    match unsafe { &*stream }.start() {
        Ok(()) => 0,
        Err(e) => {
            put(&e, error, size);
            -1
        }
    }
}

unsafe extern "C" fn c_stats(stream: *mut Stream, out: *mut StatsOut) {
    // SAFETY: a stream this library made and the engine has not closed; the engine's struct.
    unsafe { out.write((*stream).stats()) };
}

unsafe extern "C" fn c_close(stream: *mut Stream) {
    if !stream.is_null() {
        // SAFETY: a stream this library made; closed once.
        drop(unsafe { Box::from_raw(stream) });
    }
}

unsafe extern "C" fn c_last_error(stream: *mut Stream, buffer: *mut c_char, size: u64) {
    // SAFETY: a stream this library made and the engine has not closed.
    put(&unsafe { &*stream }.last_error(), buffer, size);
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// What the devices are, cheaply: ALSA's cards and PCMs where there is /proc/asound, else the names.
fn signature() -> String {
    #[cfg(target_os = "linux")]
    if let (Ok(cards), Ok(pcm)) = (std::fs::read_to_string("/proc/asound/cards"), std::fs::read_to_string("/proc/asound/pcm")) {
        return cards + &pcm;
    }
    let mut names = list(false);
    names.push(String::new());
    names.extend(list(true));
    names.join("\n")
}

extern "C" fn c_generation() -> u64 {
    generation()
}

/// Changes whenever the devices come or go: looked at once a second from a thread of the library's own, which starts with the first ask.
pub fn generation() -> u64 {
    static POLL: OnceLock<()> = OnceLock::new();
    POLL.get_or_init(|| {
        let _ = std::thread::Builder::new().name("oscairn audio devices".into()).spawn(|| {
            let mut last = signature();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let now = signature();
                if now != last {
                    last = now;
                    GENERATION.fetch_add(1, Relaxed);
                }
            }
        });
    });
    GENERATION.load(Relaxed)
}

unsafe extern "C" fn c_midi_list(input: i32, buffer: *mut c_char, size: u64) -> i32 {
    let ports = midi::ports(input != 0);
    put(&ports.iter().map(|(id, name)| format!("{id}\t{name}")).collect::<Vec<_>>().join("\n"), buffer, size);
    ports.len() as i32
}

unsafe extern "C" fn c_midi_open(input: i32, identifier: *const c_char, receive: midi::Receive, user: *mut c_void, error: *mut c_char, size: u64) -> *mut midi::Port {
    // SAFETY: the engine's C string.
    let id = unsafe { text(identifier) };
    match midi::open(input != 0, &id, receive, user) {
        Ok(port) => Box::into_raw(Box::new(port)),
        Err(e) => {
            put(&e, error, size);
            std::ptr::null_mut()
        }
    }
}

unsafe extern "C" fn c_midi_send(port: *mut midi::Port, bytes: *const u8, size: u32) -> i32 {
    // SAFETY: a port this library made and the engine has not closed; the engine's message.
    let (port, bytes) = unsafe { (&*port, std::slice::from_raw_parts(bytes, size as usize)) };
    if midi::send(port, bytes) {
        0
    } else {
        -1
    }
}

unsafe extern "C" fn c_midi_close(port: *mut midi::Port) {
    if !port.is_null() {
        // SAFETY: a port this library made; closed once.
        drop(unsafe { Box::from_raw(port) });
    }
}

extern "C" fn c_midi_generation() -> u64 {
    midi::generation()
}

#[cfg(test)]
mod tests {
    use super::{address_of, canon, check_channels, pick};

    // A saved name in the old listing's form (a space before the semicolon) still names the new listing's device.
    #[test]
    fn an_old_name_with_a_space_matches() {
        let listed = [("nocodec,; Direct hardware PCM0, Subdevice 0, no codec", "hw:CARD=3,DEV=0")];
        assert_eq!(pick("nocodec, ; Direct hardware PCM0, Subdevice 0, no codec", &listed), Some(0));
    }

    // A genuinely different device is not picked by the folded name.
    #[test]
    fn a_different_device_does_not_match() {
        let listed = [
            ("nocodec,; Direct hardware PCM0, Subdevice 0, no codec", "hw:CARD=3,DEV=0"),
            ("built-in Audio", "hw:CARD=1,DEV=0"),
        ];
        assert_eq!(pick("something else entirely", &listed), None);
    }

    // A saved name carrying the card address it was listed with matches after a rename.
    #[test]
    fn a_card_address_wins_over_a_renamed_description() {
        let listed = [("Direct hardware PCM0, Subdevice 0, no codec", "hw:CARD=3,DEV=0")];
        assert_eq!(pick("nocodec, ; Direct hardware (hw:CARD=3,DEV=0)", &listed), Some(0));
    }

    #[test]
    fn addressing_is_read_and_normalized() {
        assert_eq!(address_of("Cool (hw:CARD=3,DEV=0)").as_deref(), Some("hw:CARD=3,DEV=0"));
        assert_eq!(address_of("hw:3,0").as_deref(), Some("hw:CARD=3,DEV=0"));
        assert_eq!(address_of("hw:0").as_deref(), Some("hw:CARD=0,DEV=0"));
        assert_eq!(address_of("just a description").as_deref(), None);
    }

    #[test]
    fn a_device_of_too_many_channels_is_refused() {
        assert_eq!(check_channels(256, "output"), Ok(()));
        assert_eq!(check_channels(65535, "output").unwrap_err(), "it opens 65535 output channels, more than the 256 this engine takes");
    }

    #[test]
    fn whitespace_and_punct_names_fold_equal() {
        assert_eq!(canon("nocodec, ; Direct hardware"), "nocodec,; Direct hardware");
        assert_eq!(canon("a  b"), "a b");
    }
}
