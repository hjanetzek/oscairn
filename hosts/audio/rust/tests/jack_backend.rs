// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC jack (draft) step 1: the JACK backend against a running JACK server, read through a second client of the test's
//! own. Run where a server of its own plays (a VM's `jackd -d dummy`): `OSCAIRN_TEST_JACK=1`; without it, skipped, so no
//! test connects ports in a desktop's PipeWire graph.
#![cfg(all(feature = "jack", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use jack::{AudioIn, AudioOut, Client, ClientOptions, Control, ProcessScope};
use oscairn_audio_host::jack_backend::{JackBackend, DEVICE};
use oscairn_audio_host::null_backend::{AudioSink, StreamRequest};
use std::sync::atomic::Ordering::*;
use std::sync::atomic::{AtomicU32, AtomicU64};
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
    let backend = JackBackend { name: name.into(), connect: false };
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
