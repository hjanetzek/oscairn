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
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;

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

/// Whether `identifier` is one of a JACK backend's own MIDI ports, and which: its index among `PortMidi`'s.
pub fn own_midi_port(identifier: &str) -> Option<usize> {
    (identifier == MIDI_IN || identifier == MIDI_OUT).then_some(0)
}

#[derive(Clone)]
pub struct JackBackend {
    pub name: String,
    pub connect: bool,
    /// The system's MIDI ports beside the client's own (`--jack-system-midi on`): off, a host that owns the devices
    /// (zynthian, through its router) does not hear each note twice.
    pub system_midi: bool,
    /// The client's MIDI ports, shared with the engine's callback.
    pub ports: Arc<PortMidi>,
}

impl std::fmt::Debug for JackBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JackBackend").field("name", &self.name).field("connect", &self.connect).field("system_midi", &self.system_midi).finish()
    }
}

impl JackBackend {
    /// Whether a server answers: a client opened and closed at once, never starting a server.
    pub fn available(&self) -> bool {
        Client::new(&format!("{}-probe", self.name), ClientOptions::NO_START_SERVER).is_ok()
    }

    /// The one device either way, whether or not a server is there now (`open` says).
    pub fn list(&self, _input: bool) -> Vec<String> {
        vec![DEVICE.to_owned()]
    }

    /// The client's own MIDI ports of a direction, as the engine lists MIDI ports; they are there while a stream is
    /// open, so a message to them before goes nowhere.
    pub fn midi_ports(&self, input: bool) -> Vec<MidiPortInfo> {
        let (identifier, port) = if input { (MIDI_IN, MIDI_IN_PORT) } else { (MIDI_OUT, MIDI_OUT_PORT) };
        vec![MidiPortInfo { identifier: identifier.to_owned(), name: format!("{}:{port}", self.name) }]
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
        let outputs = (0..request.output_channels)
            .map(|i| client.register_port(&register("out", i), AudioOut::default()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("the JACK output ports: {e}"))?;
        let midi_in = client.register_port(MIDI_IN_PORT, MidiIn::default()).map_err(|e| format!("the JACK MIDI input port: {e}"))?;
        let midi_out = client.register_port(MIDI_OUT_PORT, MidiOut::default()).map_err(|e| format!("the JACK MIDI output port: {e}"))?;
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
        let mut process = Process::new(inputs, outputs, frames, sink, stats.clone());
        process.midi = Some((midi_in, midi_out, self.ports.clone()));
        Ok(JackStream { state: Some(State::Ready(client, process)), info, stats, connect: self.connect, name: self.name.clone() })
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
    Ready(Client, Process),
    Running(#[allow(dead_code)] jack::AsyncClient<Notifications, Process>),
}

/// An open client. Dropping it deactivates and closes it, which waits for its process callback to end.
pub struct JackStream {
    state: Option<State>,
    info: StreamInfo,
    stats: Arc<Stats>,
    connect: bool,
    name: String,
}

impl JackStream {
    pub fn info(&self) -> StreamInfo {
        self.info.clone()
    }

    /// The client activates and the callbacks begin; its ports are connected to the server's physical ones when asked.
    /// Empty on success, like `CpalStream::start`.
    pub fn start(&mut self) -> String {
        let Some(State::Ready(client, process)) = self.state.take() else { return String::new() }; // running already
        let client = match client.activate_async(Notifications { stats: self.stats.clone() }, process) {
            Ok(client) => client,
            Err(e) => return format!("the JACK client did not activate: {e}"),
        };
        if self.connect {
            connect_physical(client.as_client(), &self.name, self.info.output_channels, self.info.input_channels);
        }
        self.state = Some(State::Running(client));
        String::new()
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
}

impl NotificationHandler for Notifications {
    unsafe fn shutdown(&mut self, _status: ClientStatus, _reason: &str) {
        self.stats.lost.store(true, Release);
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
}

impl Process {
    fn new(ins: Vec<Port<AudioIn>>, outs: Vec<Port<AudioOut>>, frames: Frames, sink: Arc<dyn AudioSink>, stats: Arc<Stats>) -> Self {
        let block = (frames as usize).max(1);
        let made = |n: usize| (0..n).map(|_| Vec::with_capacity(block)).collect();
        Process { inputs: made(ins.len()), outputs: made(outs.len()), ins, outs, block, sink, stats, midi: None }
    }
}

impl ProcessHandler for Process {
    fn process(&mut self, _: &Client, scope: &ProcessScope) -> Control {
        self.stats.callbacks.fetch_add(1, Relaxed);
        let total = scope.n_frames() as usize;
        let Process { ins, outs, inputs, outputs, block, sink, midi, .. } = self;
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
