// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC jack (draft) step 1: the JACK backend against a running JACK server, read through a second client of the test's
//! own. Run where a server of its own plays (a VM's `jackd -d dummy`): `OSCAIRN_TEST_JACK=1`; without it, skipped, so no
//! test connects ports in a desktop's PipeWire graph.
#![cfg(all(feature = "jack", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use jack::{AudioIn, AudioOut, Client, ClientOptions, Control, MidiIn, MidiOut, ProcessScope, RawMidi};
use oscairn_audio_host::jack_backend::{part_midi_identifier, own_midi_port, source_identifier, JackBackend, PartNames, SystemMidi, DEVICE, MIDI_IN, MIDI_OUT};
use oscairn_audio_host::null_backend::{AudioSink, StreamRequest};
use oscairn_audio_host::port_midi::PortMidi;
use std::sync::atomic::Ordering::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn server() -> bool {
    let wanted = std::env::var_os("OSCAIRN_TEST_JACK").is_some_and(|v| v == "1");
    if !wanted {
        eprintln!("skipped: OSCAIRN_TEST_JACK=1 runs these against a JACK server of the test's own");
    }
    wanted
}

/// The engine's side: each output channel plays its number as a level (out_1 0.25, out_2 0.5); the last sample of the
/// first input, the longest block and the blocks are kept.
#[derive(Default)]
struct Sink {
    heard: AtomicU32,
    longest: AtomicU32,
    blocks: AtomicU64,
}

impl AudioSink for Sink {
    fn process(&self, inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: u32) {
        self.blocks.fetch_add(1, Relaxed);
        self.longest.fetch_max(frames, Relaxed);
        for (c, output) in outputs.iter_mut().enumerate() {
            assert_eq!(output.len(), frames as usize, "a block's channels are exactly its frames");
            output.fill(0.25 * (c + 1) as f32);
        }
        if let Some(&v) = inputs.first().and_then(|i| i.last()) {
            self.heard.store(v.to_bits(), Relaxed);
        }
    }
}

fn level(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "{what}: not within 5 s");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_engines_channels_are_ports_of_one_client_that_another_client_hears() {
    if !server() {
        return;
    }
    let name = "oscairn-test";
    let backend = JackBackend { name: name.into(), connect: false, system_midi: SystemMidi::Off, midi_sources: false, sources: Arc::default(), ports: Arc::default(), part_pairs: 0, parts: Arc::default(), order_port: false };
    assert!(backend.available(), "a JACK server answers");
    assert_eq!(backend.list(false), [DEVICE]);
    let sink = Arc::new(Sink::default());
    let request = StreamRequest { output_channels: 2, input_channels: 1, ..Default::default() };
    let mut stream = backend.open(&request, sink.clone()).expect("the client");
    let info = stream.info();
    assert_eq!((info.output.as_str(), info.input.as_str(), info.output_channels, info.input_channels), (DEVICE, DEVICE, 2, 1));
    assert!(info.rate > 0.0 && info.frames > 0, "the server's rate and period: {info:?}");
    assert!(backend.open(&request, sink.clone()).is_err(), "one client of a name: a host connects it by that name");

    // The test's client: it hears the engine's two outputs and plays 0.75 into its input.
    let (probe, _) = Client::new("oscairn-test-probe", ClientOptions::NO_START_SERVER).unwrap();
    let ins = [probe.register_port("hear_1", AudioIn::default()).unwrap(), probe.register_port("hear_2", AudioIn::default()).unwrap()];
    let mut out = probe.register_port("play", AudioOut::default()).unwrap();
    let heard: Arc<[AtomicU32; 2]> = Arc::default();
    let h = heard.clone();
    let handler = jack::contrib::ClosureProcessHandler::new(move |_: &Client, scope: &ProcessScope| {
        for (port, level) in ins.iter().zip(h.iter()) {
            if let Some(&v) = port.as_slice(scope).last() {
                level.store(v.to_bits(), Relaxed);
            }
        }
        out.as_mut_slice(scope).fill(0.75);
        Control::Continue
    });
    let probe = probe.activate_async((), handler).unwrap();
    assert_eq!(stream.start(), "");
    let client = probe.as_client();
    for (from, to) in [
        (format!("{name}:out_1"), "oscairn-test-probe:hear_1".to_string()),
        (format!("{name}:out_2"), "oscairn-test-probe:hear_2".into()),
        ("oscairn-test-probe:play".into(), format!("{name}:in_1")),
    ] {
        client.connect_ports_by_name(&from, &to).unwrap_or_else(|e| panic!("{from} -> {to}: {e}"));
    }
    until("the engine's outputs heard, and its input", || level(&heard[0]) == 0.25 && level(&heard[1]) == 0.5 && level(&sink.heard) == 0.75);
    let stats = stream.stats();
    assert!(stats.callbacks > 0 && !stats.lost, "{stats:?}");

    // A longer period from the server is played in blocks of the one the stream opened at: the Session made for it never
    // sees a longer block.
    if client.set_buffer_size(info.frames * 2).is_ok() {
        let blocks = sink.blocks.load(Relaxed);
        until("blocks at the longer period", || sink.blocks.load(Relaxed) > blocks + 8);
        assert_eq!(sink.longest.load(Relaxed), info.frames, "no block longer than the stream's period");
        assert_eq!((level(&heard[0]), level(&sink.heard)), (0.25, 0.75), "and it still plays both ways");
        client.set_buffer_size(info.frames).unwrap();
    } else {
        eprintln!("this server keeps its period: the longer one is not checked");
    }

    drop(stream);
    assert!(client.port_by_name(&format!("{name}:out_1")).is_none(), "the client closed with its stream");
    assert!(backend.open(&request, sink).is_ok(), "and its name is free again");
}

/// The engine's side of MIDI (RFC jack step 2): the frame, key and source of the note on the block got, and a note off
/// sent back at frame 10 of that block to the output port's bit.
struct Echo {
    ports: Arc<PortMidi>,
    frame: AtomicU32,
    key: AtomicU32,
    source: AtomicU32,
}

impl AudioSink for Echo {
    fn process(&self, _inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], _frames: u32) {
        outputs.iter_mut().for_each(|o| o.fill(0.0));
        self.ports.take_block(|frame, bytes, source| {
            if bytes[0] & 0xF0 == 0x90 {
                self.frame.store(frame, Relaxed);
                self.key.store(u32::from(bytes[1]), Relaxed);
                self.source.store(u32::from(source), Relaxed);
                assert!(self.ports.send(10, self.ports.bit(0), &[0x80, bytes[1], 0]));
            }
        });
    }
}

#[test]
fn a_note_reaches_the_block_at_its_frame_and_one_sent_leaves_at_its_frame() {
    if !server() {
        return;
    }
    let name = "oscairn-midi";
    let ports = Arc::new(PortMidi::default());
    let backend = JackBackend { name: name.into(), connect: false, system_midi: SystemMidi::Off, midi_sources: false, sources: Arc::default(), ports: ports.clone(), part_pairs: 0, parts: Arc::default(), order_port: false };
    assert_eq!(backend.midi_ports(true)[0].identifier, MIDI_IN);
    assert_eq!((backend.midi_ports(false)[0].identifier.as_str(), backend.midi_ports(false)[0].name.as_str()), (MIDI_OUT, "oscairn-midi:midi_out"));
    let echo = Arc::new(Echo { ports: ports.clone(), frame: AtomicU32::new(u32::MAX), key: AtomicU32::default(), source: AtomicU32::default() });
    let mut stream = backend.open(&StreamRequest { output_channels: 2, ..Default::default() }, echo.clone()).expect("the client");
    let frames = stream.info().frames;
    assert!(frames > 100, "the note goes at frame 100 of a period: {frames}");
    // As the engine opens them: the input as source 7, the output as output number 2.
    ports.set_source(0, 7);
    ports.set_output(0, Some(2));
    assert_eq!(stream.start(), "");

    // The test's client: a note on at frame 100 of one period into the engine's input, what comes out of its output heard.
    let (probe, _) = Client::new("oscairn-midi-probe", ClientOptions::NO_START_SERVER).unwrap();
    let mut send = probe.register_port("send", MidiOut::default()).unwrap();
    let hear = probe.register_port("hear", MidiIn::default()).unwrap();
    let go = Arc::new(AtomicBool::new(false));
    let heard: Arc<[AtomicU32; 2]> = Arc::new([AtomicU32::new(u32::MAX), AtomicU32::default()]);
    let (g, h) = (go.clone(), heard.clone());
    let handler = jack::contrib::ClosureProcessHandler::new(move |_: &Client, scope: &ProcessScope| {
        if g.swap(false, Relaxed) {
            send.writer(scope).write(&RawMidi { time: 100, bytes: &[0x90, 60, 100] }).unwrap();
        }
        if let Some(m) = hear.iter(scope).next() {
            h[0].store(m.time, Relaxed);
            h[1].store(u32::from_le_bytes([m.bytes[0], m.bytes.get(1).copied().unwrap_or(0), 0, 0]), Relaxed);
        }
        Control::Continue
    });
    let probe = probe.activate_async((), handler).unwrap();
    let client = probe.as_client();
    client.connect_ports_by_name("oscairn-midi-probe:send", &format!("{name}:midi_in")).unwrap();
    client.connect_ports_by_name(&format!("{name}:midi_out"), "oscairn-midi-probe:hear").unwrap();
    std::thread::sleep(Duration::from_millis(100)); // the connections made before the note goes
    go.store(true, Relaxed);
    until("the note at the engine and the note off back", || heard[0].load(Relaxed) != u32::MAX);
    assert_eq!((echo.frame.load(Relaxed), echo.key.load(Relaxed), echo.source.load(Relaxed)), (100, 60, 7), "at its frame, from its source");
    assert_eq!((heard[0].load(Relaxed), heard[1].load(Relaxed)), (10, 0x80 | 60 << 8), "the note off at frame 10 of its period");

    ports.set_source(0, 0);
    echo.frame.store(u32::MAX, Relaxed);
    go.store(true, Relaxed);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(echo.frame.load(Relaxed), u32::MAX, "a port not open takes nothing");
    drop(stream);
}

/// Each output channel plays its number as a level (channel c: 0.25 * (c + 1)), and the source of the last note on.
struct Levels {
    ports: Arc<PortMidi>,
    source: AtomicU32,
}

impl AudioSink for Levels {
    fn process(&self, _inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], _frames: u32) {
        for (c, output) in outputs.iter_mut().enumerate() {
            output.fill(0.25 * (c + 1) as f32);
        }
        self.ports.take_block(|_, bytes, source| {
            if bytes[0] & 0xF0 == 0x90 {
                self.source.store(u32::from(source), Relaxed);
            }
        });
    }
}

#[test]
fn a_part_slots_ports_are_made_under_their_names_and_go_when_it_closes() {
    if !server() {
        return;
    }
    // Two device outputs and two part slots: the stream's six channels, slot 0's pair channels 2 and 3.
    let name = "oscairn-parts";
    let ports = Arc::new(PortMidi::default());
    let backend = JackBackend { name: name.into(), connect: false, system_midi: SystemMidi::Off, midi_sources: false, sources: Arc::default(), ports: ports.clone(), part_pairs: 2, parts: Arc::default(), order_port: true };
    let sink = Arc::new(Levels { ports: ports.clone(), source: AtomicU32::default() });
    let mut stream = backend.open(&StreamRequest { output_channels: 6, ..Default::default() }, sink.clone()).expect("the client");
    assert_eq!(stream.start(), "");
    let (probe, _) = Client::new("oscairn-parts-probe", ClientOptions::NO_START_SERVER).unwrap();
    assert!(probe.port_by_name(&format!("{name}:out_2")).is_some() && probe.port_by_name(&format!("{name}:out_3")).is_none(), "the device's two, not the slots'");
    assert!(probe.port_by_name(&format!("{name}:order")).is_some(), "the order port, for a TPI writer to run before the engine");
    assert!(backend.midi_ports(true).iter().all(|p| p.identifier == MIDI_IN), "no slot's MIDI input yet");
    let generation = backend.midi_generation();

    let names = PartNames { midi_in: "p1_in".into(), outputs: ["p1_out_1".into(), "p1_out_2".into()] };
    stream.open_part(0, &names).unwrap();
    assert!(probe.port_by_name(&format!("{name}:p1_out_1")).is_some() && probe.port_by_name(&format!("{name}:p1_in")).is_some(), "there when it returns");
    assert!(backend.midi_generation() != generation, "the MIDI ports are looked at again");
    let listed = backend.midi_ports(true);
    let part = listed.iter().find(|p| p.identifier == part_midi_identifier(0)).expect("the slot's MIDI input listed");
    assert_eq!((part.name.as_str(), own_midi_port(&part.identifier)), ("oscairn-parts:p1_in", Some(1)));

    // The test's client hears the slot's pair and plays a note into its MIDI input.
    let ins = [probe.register_port("hear_1", AudioIn::default()).unwrap(), probe.register_port("hear_2", AudioIn::default()).unwrap()];
    let mut send = probe.register_port("send", MidiOut::default()).unwrap();
    let heard: Arc<[AtomicU32; 2]> = Arc::default();
    let go = Arc::new(AtomicBool::new(false));
    let (h, g) = (heard.clone(), go.clone());
    let handler = jack::contrib::ClosureProcessHandler::new(move |_: &Client, scope: &ProcessScope| {
        for (port, level) in ins.iter().zip(h.iter()) {
            if let Some(&v) = port.as_slice(scope).last() {
                level.store(v.to_bits(), Relaxed);
            }
        }
        if g.swap(false, Relaxed) {
            send.writer(scope).write(&RawMidi { time: 0, bytes: &[0x90, 60, 100] }).unwrap();
        }
        Control::Continue
    });
    let probe = probe.activate_async((), handler).unwrap();
    let client = probe.as_client();
    for (from, to) in [(format!("{name}:p1_out_1"), "oscairn-parts-probe:hear_1".to_string()), (format!("{name}:p1_out_2"), "oscairn-parts-probe:hear_2".into()), ("oscairn-parts-probe:send".into(), format!("{name}:p1_in"))] {
        client.connect_ports_by_name(&from, &to).unwrap_or_else(|e| panic!("{from} -> {to}: {e}"));
    }
    until("the slot's pair heard", || level(&heard[0]) == 0.75 && level(&heard[1]) == 1.0);
    ports.set_source(1, 9); // as the engine opens the slot's input
    std::thread::sleep(Duration::from_millis(50));
    go.store(true, Relaxed);
    until("the note from the slot's input", || sink.source.load(Relaxed) == 9);

    stream.close_part(0);
    assert!(client.port_by_name(&format!("{name}:p1_out_1")).is_none() && client.port_by_name(&format!("{name}:p1_in")).is_none(), "gone when it returns");
    assert!(backend.midi_ports(true).iter().all(|p| p.identifier == MIDI_IN), "and its MIDI input unlisted");
    let other = PartNames { midi_in: String::new(), outputs: ["c2_l".into(), "c2_r".into()] };
    stream.open_part(1, &other).unwrap();
    assert!(client.port_by_name(&format!("{name}:c2_l")).is_some(), "another slot, other names");
    assert!(stream.open_part(2, &names).is_err(), "no third slot");
    drop(stream);
}

/// RFC jack (draft), `--jack-midi-sources on`: another client's MIDI output is an input of its own; opened, the client
/// makes a port of its own for it, connected from it, and the source's notes come under that input's number; closed or
/// gone, the port goes. The client's own ports are never listed as sources.
#[test]
fn another_clients_midi_output_is_an_input_of_its_own_while_it_is_open() {
    if !server() {
        return;
    }
    let name = "oscairn-sources";
    let ports = Arc::new(PortMidi::default());
    let backend = JackBackend {
        name: name.into(),
        connect: false,
        system_midi: SystemMidi::UnlessPhysical,
        midi_sources: true,
        sources: Arc::default(),
        ports: ports.clone(),
        part_pairs: 0,
        parts: Arc::default(),
        order_port: false,
    };
    let levels = Arc::new(Levels { ports: ports.clone(), source: AtomicU32::default() });
    let mut stream = backend.open(&StreamRequest { output_channels: 2, ..Default::default() }, levels.clone()).expect("the client");
    assert_eq!(stream.start(), "");
    // The test's client, a keyboard: a MIDI output that plays a note each time it is told to.
    let (probe, _) = Client::new("oscairn-keys", ClientOptions::NO_START_SERVER).unwrap();
    let mut send = probe.register_port("keys_out", MidiOut::default()).unwrap();
    let go = Arc::new(AtomicBool::new(false));
    let g = go.clone();
    let handler = jack::contrib::ClosureProcessHandler::new(move |_: &Client, scope: &ProcessScope| {
        if g.swap(false, Relaxed) {
            send.writer(scope).write(&RawMidi { time: 0, bytes: &[0x90, 64, 90] }).unwrap();
        }
        Control::Continue
    });
    let probe = probe.activate_async((), handler).unwrap();
    let listed = |backend: &JackBackend| backend.midi_ports(true).into_iter().find(|p| p.name == "oscairn-keys:keys_out");
    let mut source = None;
    until("the keyboard's output listed as a source", || {
        stream.sync_sources();
        source = listed(&backend);
        source.is_some()
    });
    let source = source.unwrap();
    assert!(source.identifier.starts_with("jack:from:"), "{source:?}");
    assert!(backend.midi_ports(true).iter().all(|p| !p.name.starts_with(&format!("{name}:")) || !p.identifier.starts_with("jack:from:")), "its own ports are not sources");
    assert!(backend.system_midi(), "a dummy server lists no physical MIDI outputs: the system's ports stay");
    let port = own_midi_port(&source.identifier).expect("one of the client's own");
    let k: usize = source.identifier.trim_start_matches("jack:from:").parse().unwrap();
    assert_eq!(source.identifier, source_identifier(k));
    let mine = format!("{name}:from_{}", k + 1);
    let connected = || probe.as_client().port_by_name("oscairn-keys:keys_out").is_some_and(|p| p.is_connected_to(&mine).unwrap_or(false));

    ports.set_source(port, 11); // as the engine opens an input
    until("its port made and connected from the keyboard", || {
        stream.sync_sources();
        connected()
    });
    go.store(true, Relaxed);
    until("the keyboard's note at the engine, under the input's number", || levels.source.load(Relaxed) == 11);

    ports.set_source(port, 0); // closed
    until("its port gone once the input is closed", || {
        stream.sync_sources();
        probe.as_client().port_by_name(&mine).is_none()
    });
    ports.set_source(port, 11);
    until("made again when it opens again", || {
        stream.sync_sources();
        connected()
    });
    drop(probe); // the keyboard goes
    until("a source gone is listed no more, its port gone", || {
        stream.sync_sources();
        listed(&backend).is_none() && Client::new("oscairn-look", ClientOptions::NO_START_SERVER).is_ok_and(|(c, _)| c.port_by_name(&mine).is_none())
    });
    drop(stream);
}
