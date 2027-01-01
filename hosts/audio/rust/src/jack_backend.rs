// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC jack (draft) step 1: the engine as one JACK client (`--audio jack`). Its audio ports are the stream's channels,
//! `in_1`... and `out_1`..., and one process callback plays both, with no ring between an input and an output stream.
//! The rate and period are the server's. libjack is loaded at run time (the `jack` crate's `dynamic_loading`): without
//! it, or without a server, `open` fails and the host plays on the system's devices. Step 2: a MIDI input port
//! `midi_in` and output port `midi_out`, each message at its frame in the process callback (`PortMidi`); the system's
//! MIDI ports beside them only when asked for (`--jack-system-midi on`).

use crate::null_backend::{AudioSink, MidiPortInfo, StreamInfo, StreamRequest, StreamStats};
use crate::port_midi::PortMidi;
use jack::{
    AudioIn, AudioOut, Client, ClientOptions, ClientStatus, Control, Frames, MidiIn, MidiOut, NotificationHandler, Port, PortFlags, PortSpec, ProcessHandler,
    ProcessScope, RawMidi,
};
use std::sync::atomic::Ordering::*;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The one device a JACK server is: its name in the device lists and the stream's info.
pub const DEVICE: &str = "JACK";

/// The most channels a direction registers, as a device's stream opens (`oscairn_audio_device::core::MAX_CHANNELS`).
const MAX_CHANNELS: u32 = 256;

/// The JACK server, as the engine's devices: one client of `name`, its ports connected to the server's physical ones when
/// `connect` (else left for a patchbay or a host that owns the graph, as zynthian's zynautoconnect does).
/// The MIDI ports' identifiers among the engine's MIDI ports (`midi_ports`), and their JACK names in the client.
pub const MIDI_IN: &str = "jack:midi_in";
pub const MIDI_OUT: &str = "jack:midi_out";
const MIDI_IN_PORT: &str = "midi_in";
const MIDI_OUT_PORT: &str = "midi_out";
/// The order port's name in the client (`JackBackend::order_port`).
pub const ORDER_PORT: &str = "order";

/// A part slot's MIDI input among the engine's MIDI ports.
pub fn part_midi_identifier(slot: usize) -> String {
    format!("jack:part:{slot}")
}

/// The most other clients' MIDI outputs the client takes, each by an input port of its own (`--jack-midi-sources on`).
pub const SOURCES: usize = 32;
/// The sources' first index among `PortMidi`'s ports: after the client's own and the 64 part slots'.
const SOURCE_BASE: usize = 65;

/// A JACK MIDI source among the engine's MIDI ports: the number the client keeps for it while it is there.
pub fn source_identifier(k: usize) -> String {
    format!("jack:from:{k}")
}

/// Whether `identifier` is one of a JACK backend's own MIDI ports, and which: its index among `PortMidi`'s (0 the
/// client's `midi_in`/`midi_out`, `1 + slot` a part slot's input, `65 + k` source `k`'s input).
pub fn own_midi_port(identifier: &str) -> Option<usize> {
    if identifier == MIDI_IN || identifier == MIDI_OUT {
        return Some(0);
    }
    if let Some(k) = identifier.strip_prefix("jack:from:") {
        let k: usize = k.parse().ok()?;
        return (k < SOURCES).then_some(SOURCE_BASE + k);
    }
    let slot: usize = identifier.strip_prefix("jack:part:")?.parse().ok()?;
    (1 + slot < SOURCE_BASE).then_some(1 + slot)
}

/// The system's MIDI ports beside a JACK client's own (`--jack-system-midi`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemMidi {
    /// None: a host that owns the devices (zynthian, through its router) does not hear each note twice.
    #[default]
    Off,
    On,
    /// RFC jack (draft), JACK chosen for the engine (no `--audio`): the system's ports unless the server lists physical
    /// MIDI outputs (PipeWire's bridge, a2jmidid), whose devices are then the JACK sources; a plain jackd lists none.
    UnlessPhysical,
}

/// The other clients' MIDI outputs (RFC jack, draft: `--jack-midi-sources on`), each kept at its number while it is
/// there, so an input stays the same device; the control thread's, and the notification thread's `changed`.
#[derive(Default)]
pub struct SourceRegistry {
    listed: Mutex<(Vec<Option<String>>, bool)>, // by number: the source port's full name; any physical
    generation: AtomicU64,
    /// The server's graph changed (a port or a client came or went): listed again at the next `sync_sources`.
    changed: AtomicBool,
}

impl SourceRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, (Vec<Option<String>>, bool)> {
        self.listed.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// The sources now: a source still there keeps its number, a new one takes the lowest free; past `SOURCES`, left out.
    /// True when anything changed.
    fn update(&self, now: &[String], physical: bool) -> bool {
        let mut guard = self.lock();
        let (listed, any_physical) = &mut *guard;
        listed.resize(SOURCES, None);
        let mut changed = std::mem::replace(any_physical, physical) != physical;
        for slot in listed.iter_mut() {
            if slot.as_ref().is_some_and(|name| !now.contains(name)) {
                *slot = None;
                changed = true;
            }
        }
        for name in now {
            if listed.iter().any(|n| n.as_ref() == Some(name)) {
                continue;
            }
            if let Some(free) = listed.iter_mut().find(|n| n.is_none()) {
                *free = Some(name.clone());
                changed = true;
            }
        }
        if changed {
            self.generation.fetch_add(1, Release);
        }
        changed
    }
    /// The sources listed, by number.
    pub fn listed(&self) -> Vec<(usize, String)> {
        self.lock().0.iter().enumerate().filter_map(|(k, n)| n.clone().map(|n| (k, n))).collect()
    }
    fn name(&self, k: usize) -> Option<String> {
        self.lock().0.get(k).cloned().flatten()
    }
    /// Whether the server lists physical MIDI outputs (a device's, through PipeWire's bridge or a2jmidid).
    pub fn physical(&self) -> bool {
        self.lock().1
    }
}

/// A part slot's JACK ports, by their names in the client (RFC jack, draft: zynthian names them); an empty name: that
/// port is not made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartNames {
    pub midi_in: String,
    pub outputs: [String; 2],
}

/// The part slots open, by name: the backend's, its streams' (a stream opened again registers them again) and the MIDI
/// list's. The control thread's alone, never the process callback's.
#[derive(Default)]
pub struct PartRegistry {
    names: Mutex<Vec<Option<PartNames>>>,
    /// Changes whenever a slot opens or closes: the MIDI ports are looked at again.
    generation: AtomicU64,
}

impl PartRegistry {
    fn names(&self) -> std::sync::MutexGuard<'_, Vec<Option<PartNames>>> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn set(&self, slot: usize, names: Option<PartNames>) {
        let mut all = self.names();
        if all.len() <= slot {
            all.resize(slot + 1, None);
        }
        all[slot] = names;
        self.generation.fetch_add(1, Release);
    }
    /// The slots open and their names.
    pub fn open(&self) -> Vec<(usize, PartNames)> {
        self.names().iter().enumerate().filter_map(|(k, n)| n.clone().map(|n| (k, n))).collect()
    }
}

#[derive(Clone)]
pub struct JackBackend {
    pub name: String,
    pub connect: bool,
    /// The system's MIDI ports beside the client's own (`--jack-system-midi`).
    pub system_midi: SystemMidi,
    /// RFC jack (draft): the other clients' MIDI outputs as inputs of their own (`--jack-midi-sources on`), each through
    /// an input port of the client connected to it while the engine has it open.
    pub midi_sources: bool,
    pub sources: Arc<SourceRegistry>,
    /// The client's MIDI ports, shared with the engine's callback.
    pub ports: Arc<PortMidi>,
    /// The part slots (`--jack-parts`): their pairs are the stream's last output channels; their ports are made when a
    /// part takes one (`JackStream::open_part`).
    pub part_pairs: u32,
    pub parts: Arc<PartRegistry>,
    /// Modulation from the host: an audio input never read, `order`, so a TPI writer (zynthian's zynmod) connected to it
    /// runs before the engine each cycle and its records are due in the cycle they are for.
    pub order_port: bool,
}

impl std::fmt::Debug for JackBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JackBackend")
            .field("name", &self.name)
            .field("connect", &self.connect)
            .field("system_midi", &self.system_midi)
            .field("midi_sources", &self.midi_sources)
            .field("part_pairs", &self.part_pairs)
            .finish()
    }
}

/// Whether a JACK server answers a client named after `name`: one opened and closed at once, never starting a server.
pub fn server_answers(name: &str) -> bool {
    Client::new(&format!("{name}-probe"), ClientOptions::NO_START_SERVER).is_ok()
}

impl JackBackend {
    /// Whether a server answers (`server_answers`).
    pub fn available(&self) -> bool {
        server_answers(&self.name)
    }

    /// The one device either way, whether or not a server is there now (`open` says).
    pub fn list(&self, _input: bool) -> Vec<String> {
        vec![DEVICE.to_owned()]
    }

    /// The client's own MIDI ports of a direction, as the engine lists MIDI ports; they are there while a stream is
    /// open, so a message to them before goes nowhere.
    pub fn midi_ports(&self, input: bool) -> Vec<MidiPortInfo> {
        let (identifier, port) = if input { (MIDI_IN, MIDI_IN_PORT) } else { (MIDI_OUT, MIDI_OUT_PORT) };
        let mut ports = vec![MidiPortInfo { identifier: identifier.to_owned(), name: format!("{}:{port}", self.name) }];
        if input {
            let parts = self.parts.open().into_iter().filter(|(_, n)| !n.midi_in.is_empty());
            ports.extend(parts.map(|(k, n)| MidiPortInfo { identifier: part_midi_identifier(k), name: self.part_midi_name(&n.midi_in) }));
            if self.midi_sources {
                ports.extend(self.sources.listed().into_iter().map(|(k, name)| MidiPortInfo { identifier: source_identifier(k), name }));
            }
        }
        ports
    }

    /// Whether the system's MIDI ports are listed beside the client's own now (`SystemMidi`).
    pub fn system_midi(&self) -> bool {
        match self.system_midi {
            SystemMidi::Off => false,
            SystemMidi::On => true,
            SystemMidi::UnlessPhysical => !self.sources.physical(),
        }
    }

    /// A part slot's MIDI input as the engine's MIDI endpoints name it: its full JACK name.
    pub fn part_midi_name(&self, midi_in: &str) -> String {
        format!("{}:{midi_in}", self.name)
    }

    /// Changes whenever the client's own MIDI ports come or go (a part slot opened or closed, a source came or went).
    pub fn midi_generation(&self) -> u64 {
        self.parts.generation.load(Acquire) + self.sources.generation.load(Acquire)
    }

    /// Changes whenever the devices come or go: never, the server being the one device; a server that goes away is a
    /// stream lost (`StreamStats::lost`).
    pub fn generation(&self) -> u64 {
        0
    }

    /// The client opened with the channels asked for, stopped; the device names asked for are the server, whatever they
    /// say. The rate and frames are the server's, not the request's.
    pub fn open(&self, request: &StreamRequest, sink: Arc<dyn AudioSink>) -> Result<JackStream, String> {
        if request.output_channels > MAX_CHANNELS || request.input_channels > MAX_CHANNELS {
            return Err(format!("a JACK client of this engine has at most {MAX_CHANNELS} ports a direction"));
        }
        // An exact name: a host that connects by name finds it, where JACK would make another `oscairn-01`.
        let (client, _) = Client::new(&self.name, ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME)
            .map_err(|e| format!("no JACK client {}: {e}", self.name))?;
        let register = |kind: &str, i: u32| format!("{kind}_{}", i + 1);
        let inputs = (0..request.input_channels)
            .map(|i| client.register_port(&register("in", i), AudioIn::default()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("the JACK input ports: {e}"))?;
        // The part slots' pairs are the last channels; their ports are made when a part takes a slot.
        let pairs = self.part_pairs.min(request.output_channels / 2);
        let main = request.output_channels - 2 * pairs;
        let outputs = (0..main)
            .map(|i| client.register_port(&register("out", i), AudioOut::default()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("the JACK output ports: {e}"))?;
        let midi_in = client.register_port(MIDI_IN_PORT, MidiIn::default()).map_err(|e| format!("the JACK MIDI input port: {e}"))?;
        let midi_out = client.register_port(MIDI_OUT_PORT, MidiOut::default()).map_err(|e| format!("the JACK MIDI output port: {e}"))?;
        let order = if self.order_port { Some(client.register_port(ORDER_PORT, AudioIn::default()).map_err(|e| format!("the JACK order port: {e}"))?) } else { None };
        let (rate, frames) = (client.sample_rate(), client.buffer_size());
        let info = StreamInfo {
            output: DEVICE.to_owned(),
            input: if request.input_channels > 0 { DEVICE.to_owned() } else { String::new() },
            output_channels: request.output_channels,
            input_channels: request.input_channels,
            rate: rate as f64,
            frames,
        };
        let stats = Arc::new(Stats::default());
        let exchanges: Arc<[Exchange]> = (0..pairs).map(|_| Exchange::default()).collect();
        let source_exchanges: Arc<[Exchange]> = (0..if self.midi_sources { SOURCES } else { 0 }).map(|_| Exchange::default()).collect();
        let mut process = Process::new(inputs, outputs, request.output_channels as usize, frames, sink, stats.clone());
        process.midi = Some((midi_in, midi_out, self.ports.clone()));
        process.order = order;
        process.parts = Parts { base: main as usize, exchanges: exchanges.clone(), held: (0..pairs).map(|_| None).collect() };
        process.sources = Parts { base: 0, exchanges: source_exchanges.clone(), held: (0..source_exchanges.len()).map(|_| None).collect() };
        self.sources.changed.store(true, Release); // listed at the first sync
        let name = self.name.clone();
        Ok(JackStream {
            state: Some(State::Ready(client, Box::new(process))),
            info,
            stats,
            connect: self.connect,
            name,
            parts: self.parts.clone(),
            exchanges,
            sources: self.sources.clone(),
            source_exchanges,
            connected: vec![None; SOURCES],
            listed_at: None,
            ports: self.ports.clone(),
        })
    }
}

#[derive(Default)]
struct Stats {
    callbacks: AtomicU64,
    xruns: AtomicU64,
    /// The server shut the client down, or went away.
    lost: AtomicBool,
}

enum State {
    Ready(Client, Box<Process>),
    Running(#[allow(dead_code)] jack::AsyncClient<Notifications, Process>),
}

/// An open client. Dropping it deactivates and closes it, which waits for its process callback to end.
pub struct JackStream {
    state: Option<State>,
    info: StreamInfo,
    stats: Arc<Stats>,
    connect: bool,
    name: String,
    parts: Arc<PartRegistry>,
    /// A part slot's ports to the process callback and back, one exchange a slot.
    exchanges: Arc<[Exchange]>,
    /// The JACK MIDI sources (`--jack-midi-sources on`; none without): the list, a source's port to the callback and
    /// back, and the source each port made is connected from.
    sources: Arc<SourceRegistry>,
    source_exchanges: Arc<[Exchange]>,
    connected: Vec<Option<String>>,
    /// When the sources were last listed.
    listed_at: Option<Instant>,
    ports: Arc<PortMidi>,
}

/// A part slot's ports, as the process callback holds them.
struct Slot {
    outs: [Option<Port<AudioOut>>; 2],
    midi: Option<Port<MidiIn>>,
}

/// A slot's ports between the control thread and the process callback, without a lock: `give` holds ports made for
/// the callback to take; `take_back` asks it to hand those it holds back through `back`, before they are unregistered.
struct Exchange {
    give: AtomicPtr<Slot>,
    take_back: AtomicBool,
    back: AtomicPtr<Slot>,
}

impl Default for Exchange {
    fn default() -> Self {
        Exchange { give: AtomicPtr::new(std::ptr::null_mut()), take_back: AtomicBool::new(false), back: AtomicPtr::new(std::ptr::null_mut()) }
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        for p in [self.give.swap(std::ptr::null_mut(), AcqRel), self.back.swap(std::ptr::null_mut(), AcqRel)] {
            if !p.is_null() {
                // SAFETY: a pointer in `give` or `back` is a Box::into_raw no one else holds once it is swapped out.
                drop(unsafe { Box::from_raw(p) });
            }
        }
    }
}

impl JackStream {
    pub fn info(&self) -> StreamInfo {
        self.info.clone()
    }

    /// The client activates and the callbacks begin; its ports are connected to the server's physical ones when asked.
    /// Empty on success, like `CpalStream::start`.
    pub fn start(&mut self) -> String {
        let Some(State::Ready(client, process)) = self.state.take() else { return String::new() }; // running already
        let client = match client.activate_async(Notifications { stats: self.stats.clone(), sources: self.sources.clone() }, *process) {
            Ok(client) => client,
            Err(e) => return format!("the JACK client did not activate: {e}"),
        };
        if self.connect {
            let main = self.info.output_channels - 2 * self.exchanges.len() as u32;
            connect_physical(client.as_client(), &self.name, main, self.info.input_channels);
        }
        self.state = Some(State::Running(client));
        // The part slots open before a stream that opened again (the server back): their ports made again.
        for (slot, names) in self.parts.open() {
            if let Err(e) = self.register_part(slot, &names) {
                eprintln!("oscairn: the JACK ports of part slot {} were not made again: {e}", slot + 1);
            }
        }
        String::new()
    }

    fn client(&self) -> Option<&Client> {
        match self.state.as_ref()? {
            State::Ready(client, _) => Some(client),
            State::Running(client) => Some(client.as_client()),
        }
    }

    /// RFC jack (draft): part slot `slot`'s ports made under `names`, there when this returns; a slot open is closed first.
    pub fn open_part(&mut self, slot: usize, names: &PartNames) -> Result<(), String> {
        if slot >= self.exchanges.len() {
            return Err(format!("this engine has {} part slots", self.exchanges.len()));
        }
        self.close_part(slot);
        self.register_part(slot, names)?;
        self.parts.set(slot, Some(names.clone()));
        Ok(())
    }

    fn register_part(&self, slot: usize, names: &PartNames) -> Result<(), String> {
        let client = self.client().ok_or("no JACK client")?;
        let audio = |name: &str| (!name.is_empty()).then(|| client.register_port(name, AudioOut::default()).map_err(|e| format!("the JACK port {name}: {e}"))).transpose();
        let made = (|| -> Result<Slot, String> {
            let outs = [audio(&names.outputs[0])?, audio(&names.outputs[1])?];
            let midi = (!names.midi_in.is_empty()).then(|| client.register_port(&names.midi_in, MidiIn::default())).transpose();
            Ok(Slot { outs, midi: midi.map_err(|e| format!("the JACK MIDI port {}: {e}", names.midi_in))? })
        })();
        let slot_ports = made?; // a port made before one that failed is unregistered as it drops with the client's ports
        let previous = self.exchanges[slot].give.swap(Box::into_raw(Box::new(slot_ports)), AcqRel);
        if !previous.is_null() {
            // SAFETY: as in Exchange's drop: no one else holds what was swapped out.
            self.unregister(unsafe { *Box::from_raw(previous) });
        }
        Ok(())
    }

    /// RFC jack (draft): part slot `slot`'s ports taken back from the process callback and unregistered.
    pub fn close_part(&mut self, slot: usize) {
        if slot >= self.exchanges.len() {
            return;
        }
        self.parts.set(slot, None);
        let exchanges = self.exchanges.clone();
        self.take_back(&exchanges[slot]);
    }

    /// The ports an exchange holds, taken back from the process callback (a few periods at most) and unregistered.
    fn take_back(&self, x: &Exchange) {
        let running = matches!(self.state, Some(State::Running(_))) && !self.stats.lost.load(Acquire);
        let mut taken = Vec::new();
        if running {
            x.take_back.store(true, Release);
            // A few periods at most: the callback hands back what it holds at its next cycle.
            let until = Instant::now() + Duration::from_millis(500);
            while x.take_back.load(Acquire) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(1));
            }
            x.take_back.store(false, Release);
        }
        for p in [x.back.swap(std::ptr::null_mut(), AcqRel), x.give.swap(std::ptr::null_mut(), AcqRel)] {
            if !p.is_null() {
                // SAFETY: as in Exchange's drop.
                taken.push(unsafe { *Box::from_raw(p) });
            }
        }
        for slot_ports in taken {
            self.unregister(slot_ports);
        }
    }

    /// RFC jack (draft), `--jack-midi-sources on`; the control thread's, at each service: the sources listed again
    /// where the server's graph changed, and a port of the client's own made and connected from each source the engine
    /// has open, unregistered once it is closed or gone. Nothing without sources, or before the client runs.
    pub fn sync_sources(&mut self) {
        if self.source_exchanges.is_empty() || !matches!(self.state, Some(State::Running(_))) || self.stats.lost.load(Acquire) {
            return;
        }
        // A notice of the graph's change can come before the port leaves the server's list, so the list is also looked
        // at again each second: a source gone is never left listed.
        let due = self.listed_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(1));
        if self.sources.changed.swap(false, AcqRel) || due {
            self.listed_at = Some(Instant::now());
            if let Some(client) = self.client() {
                let midi = MidiIn::default();
                let own = format!("{}:", self.name);
                let all = client.ports(None, Some(midi.jack_port_type()), PortFlags::IS_OUTPUT);
                let physical = !client.ports(None, Some(midi.jack_port_type()), PortFlags::IS_OUTPUT | PortFlags::IS_PHYSICAL).is_empty();
                let others: Vec<String> = all.into_iter().filter(|p| !p.starts_with(&own)).collect();
                self.sources.update(&others, physical);
            }
        }
        for k in 0..self.source_exchanges.len() {
            let wanted = self.sources.name(k).filter(|_| self.ports.is_open(SOURCE_BASE + k));
            if wanted == self.connected[k] {
                continue;
            }
            if self.connected[k].take().is_some() {
                let exchanges = self.source_exchanges.clone();
                self.take_back(&exchanges[k]);
            }
            if let Some(from) = wanted {
                match self.register_source(k, &from) {
                    Ok(()) => self.connected[k] = Some(from),
                    Err(e) => eprintln!("oscairn: the JACK MIDI source {from} was not taken: {e}"),
                }
            }
        }
    }

    /// Source `k`'s port, `from_<k+1>`, made, handed to the callback and connected from `from`.
    fn register_source(&self, k: usize, from: &str) -> Result<(), String> {
        let client = self.client().ok_or("no JACK client")?;
        let port = format!("from_{}", k + 1);
        let midi = client.register_port(&port, MidiIn::default()).map_err(|e| format!("the JACK MIDI port {port}: {e}"))?;
        let previous = self.source_exchanges[k].give.swap(Box::into_raw(Box::new(Slot { outs: [None, None], midi: Some(midi) })), AcqRel);
        if !previous.is_null() {
            // SAFETY: as in Exchange's drop: no one else holds what was swapped out.
            self.unregister(unsafe { *Box::from_raw(previous) });
        }
        client.connect_ports_by_name(from, &format!("{}:{port}", self.name)).map_err(|e| format!("connecting it: {e}"))
    }

    fn unregister(&self, slot: Slot) {
        let Some(client) = self.client() else { return };
        let Slot { outs: [a, b], midi } = slot;
        for port in [a, b].into_iter().flatten() {
            let _ = client.unregister_port(port);
        }
        if let Some(port) = midi {
            let _ = client.unregister_port(port);
        }
    }

    pub fn stats(&self) -> StreamStats {
        let s = &self.stats;
        // A period in and one out, until the ports' latencies are read (an open question of the RFC).
        let latency_ms = 2000.0 * f64::from(self.info.frames) / self.info.rate.max(1.0);
        StreamStats {
            callbacks: s.callbacks.load(Relaxed),
            xruns: i64::try_from(s.xruns.load(Relaxed)).unwrap_or(i64::MAX),
            errors: 0,
            latency_ms,
            lost: s.lost.load(Acquire),
        }
    }

    pub fn last_error(&self) -> String {
        if self.stats.lost.load(Acquire) {
            "the JACK server shut the client down".into()
        } else {
            String::new()
        }
    }
}

/// Output `i` to the server's `i`th physical playback port, its `i`th physical capture port to input `i`, as far as both
/// go; a connection refused is left out.
fn connect_physical(client: &Client, name: &str, outputs: u32, inputs: u32) {
    let audio = AudioIn::default();
    let playback = client.ports(None, Some(audio.jack_port_type()), PortFlags::IS_INPUT | PortFlags::IS_PHYSICAL);
    let capture = client.ports(None, Some(audio.jack_port_type()), PortFlags::IS_OUTPUT | PortFlags::IS_PHYSICAL);
    for (i, to) in playback.iter().take(outputs as usize).enumerate() {
        let _ = client.connect_ports_by_name(&format!("{name}:out_{}", i + 1), to);
    }
    for (i, from) in capture.iter().take(inputs as usize).enumerate() {
        let _ = client.connect_ports_by_name(from, &format!("{name}:in_{}", i + 1));
    }
}

struct Notifications {
    stats: Arc<Stats>,
    sources: Arc<SourceRegistry>,
}

impl NotificationHandler for Notifications {
    unsafe fn shutdown(&mut self, _status: ClientStatus, _reason: &str) {
        self.stats.lost.store(true, Release);
    }

    /// A port came or went: the sources are listed again at the control thread's next look (`sync_sources`).
    fn port_registration(&mut self, _: &Client, _port_id: jack::PortId, _is_registered: bool) {
        self.sources.changed.store(true, Release);
    }

    /// A client came or went, its ports with it.
    fn client_registration(&mut self, _: &Client, _name: &str, _is_registered: bool) {
        self.sources.changed.store(true, Release);
    }

    fn port_rename(&mut self, _: &Client, _port_id: jack::PortId, _old_name: &str, _new_name: &str) -> Control {
        self.sources.changed.store(true, Release);
        Control::Continue
    }

    fn xrun(&mut self, _: &Client) -> Control {
        self.stats.xruns.fetch_add(1, Relaxed);
        Control::Continue
    }
}

/// The process callback: the port buffers into the planar blocks the engine's callback takes (`AudioSink::process`, as
/// cpal's `Core` hands it), cut into the period the stream opened at; a longer period from the server is played in
/// several, so the Session made at the first period never sees a longer block.
struct Process {
    ins: Vec<Port<AudioIn>>,
    outs: Vec<Port<AudioOut>>,
    /// A vector per channel, made in `buffer_size` (where JACK allows it) and only shortened to a block after.
    inputs: Vec<Vec<f32>>,
    outputs: Vec<Vec<f32>>,
    /// The longest block the engine takes: the period the stream opened at.
    block: usize,
    sink: Arc<dyn AudioSink>,
    stats: Arc<Stats>,
    /// The MIDI ports and what they share with the engine's callback.
    midi: Option<(Port<MidiIn>, Port<MidiOut>, Arc<PortMidi>)>,
    parts: Parts,
    /// The JACK MIDI sources' ports (their `base` unused), each source's messages under its index after the slots'.
    sources: Parts,
    /// The order port, held so it stays registered; never read.
    order: Option<Port<AudioIn>>,
}

/// The part slots, as the process callback holds them.
struct Parts {
    /// The output channel their pairs begin at.
    base: usize,
    exchanges: Arc<[Exchange]>,
    /// The ports each slot holds now.
    held: Vec<Option<Box<Slot>>>,
}

impl Process {
    fn new(ins: Vec<Port<AudioIn>>, outs: Vec<Port<AudioOut>>, channels: usize, frames: Frames, sink: Arc<dyn AudioSink>, stats: Arc<Stats>) -> Self {
        let block = (frames as usize).max(1);
        let made = |n: usize| (0..n).map(|_| Vec::with_capacity(block)).collect();
        let parts = Parts { base: outs.len(), exchanges: Arc::from(Vec::new()), held: Vec::new() };
        let sources = Parts { base: 0, exchanges: Arc::from(Vec::new()), held: Vec::new() };
        Process { inputs: made(ins.len()), outputs: made(channels.max(outs.len())), ins, outs, block, sink, stats, midi: None, parts, sources, order: None }
    }

    /// The slots' and the sources' ports the control thread made, taken, and those it wants back handed back: no
    /// allocation, no lock.
    fn exchange(&mut self) {
        Self::exchange_of(&mut self.parts);
        Self::exchange_of(&mut self.sources);
    }

    fn exchange_of(parts: &mut Parts) {
        let Parts { exchanges, held, .. } = parts;
        for (x, held) in exchanges.iter().zip(held.iter_mut()) {
            if x.take_back.load(Acquire) {
                if let Some(slot) = held.take() {
                    x.back.store(Box::into_raw(slot), Release);
                }
                x.take_back.store(false, Release);
                continue; // what `give` holds now is the control thread's to take back too
            }
            let given = x.give.swap(std::ptr::null_mut(), AcqRel);
            if !given.is_null() {
                // SAFETY: `give` holds a Box::into_raw of the control thread's, which it no longer holds once swapped out.
                let slot = unsafe { Box::from_raw(given) };
                if let Some(old) = held.replace(slot) {
                    x.back.store(Box::into_raw(old), Release); // open_part closes first, so none is expected
                }
            }
        }
    }
}

impl ProcessHandler for Process {
    fn process(&mut self, client: &Client, scope: &ProcessScope) -> Control {
        self.stats.callbacks.fetch_add(1, Relaxed);
        self.exchange();
        let total = scope.n_frames() as usize;
        let Process { ins, outs, inputs, outputs, block, sink, midi, parts, sources, .. } = self;
        let Parts { base: part_base, held, .. } = parts;
        // The cycle's start in JACK's frames and in CLOCK_MONOTONIC µs (JACK's own clock is MONOTONIC_RAW under jackd2:
        // its offset measured now, as tpi.h says).
        let (cycle_f0, cycle_t0, rate) = match scope.cycle_times() {
            Ok(t) => (t.current_frames, t.current_usecs as i64 + (crate::tpi::monotonic_us() - client.time() as i64), f64::from(client.sample_rate())),
            Err(_) => (scope.last_frame_time(), crate::tpi::monotonic_us(), f64::from(client.sample_rate())),
        };
        let (mut taken, mut writer, ports) = match midi {
            Some((midi_in, midi_out, ports)) => (Some(midi_in.iter(scope).peekable()), Some(midi_out.writer(scope)), Some(&**ports)),
            None => (None, None, None),
        };
        let (mut done, mut last) = (0, 0);
        while done < total {
            let n = (total - done).min(*block);
            // The messages of this block's frames, into the block the engine plays now.
            if let (Some(taken), Some(ports)) = (taken.as_mut(), ports) {
                while let Some(m) = taken.next_if(|m| (m.time as usize) < done + n) {
                    ports.received(0, (m.time as usize).saturating_sub(done) as u32, m.bytes);
                }
                // Each part slot's MIDI input, as its source (PortMidi's 1 + slot), and each JACK source's (65 + k).
                let slots = held.iter().enumerate().map(|(k, s)| (1 + k, s));
                for (index, slot) in slots.chain(sources.held.iter().enumerate().map(|(k, s)| (SOURCE_BASE + k, s))) {
                    for m in slot.iter().filter_map(|s| s.midi.as_ref()).flat_map(|p| p.iter(scope)) {
                        if (done..done + n).contains(&(m.time as usize)) {
                            ports.received(index, (m.time as usize - done) as u32, m.bytes);
                        }
                    }
                }
            }
            for (port, input) in ins.iter().zip(inputs.iter_mut()) {
                input.clear();
                input.extend_from_slice(port.as_slice(scope).get(done..done + n).unwrap_or_default());
                input.resize(n, 0.0); // within the capacity made: a port shorter than its period plays silence
            }
            for output in outputs.iter_mut() {
                output.clear();
                output.resize(n, 0.0);
            }
            // The block's time for the TPI reader: its first frame's frame time and CLOCK_MONOTONIC µs.
            if let Some(ports) = ports {
                ports.clock.set(cycle_f0.wrapping_add(done as u32), cycle_t0 + (done as f64 * 1e6 / rate) as i64);
            }
            sink.process(inputs, outputs, n as u32);
            // What it sent to the output port, at its frames; JACK takes a port's messages in time order.
            if let (Some(writer), Some(ports)) = (writer.as_mut(), ports) {
                let bit = ports.bit(0);
                ports.take_sent(|frame, bits, bytes| {
                    if bits & bit != 0 {
                        let time = (done + frame as usize).clamp(last, total.saturating_sub(1));
                        if writer.write(&RawMidi { time: time as Frames, bytes }).is_ok() {
                            last = time;
                        }
                    }
                });
            }
            for (port, output) in outs.iter_mut().zip(outputs.iter()) {
                if let Some(to) = port.as_mut_slice(scope).get_mut(done..done + n) {
                    to.copy_from_slice(output);
                }
            }
            // Each part slot's pair, from its channels after the device's own.
            for (k, slot) in held.iter_mut().enumerate() {
                let Some(slot) = slot else { continue };
                for (j, port) in slot.outs.iter_mut().enumerate() {
                    let (Some(port), Some(output)) = (port.as_mut(), outputs.get(*part_base + 2 * k + j)) else { continue };
                    if let Some(to) = port.as_mut_slice(scope).get_mut(done..done + n) {
                        to.copy_from_slice(output);
                    }
                }
            }
            done += n;
        }
        Control::Continue
    }

    /// At each change of the server's period: nothing to make, as a longer one is cut into blocks of the stream's and a
    /// shorter one fits them.
    fn buffer_size(&mut self, _: &Client, _size: Frames) -> Control {
        Control::Continue
    }
}
