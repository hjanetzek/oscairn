// SPDX-License-Identifier: AGPL-3.0-or-later
// AudioEngine's callback allocates nothing: notes, clock out, MIDI clock in, more messages than a block takes, and a stream's
// first callback included. In a file of its own for its allocator.
#![cfg(feature = "host")]

use oscairn_audio_host::audio_host::{AudioEngine, Backend};
use oscairn_audio_host::channel_map::AudioConfiguration;
use oscairn_audio_host::null_backend::{Device, MidiPortInfo, NullBackend};
use oscairn_control::session::AudioSetting;
use oscairn_control::{JsonRpc, Session};
use oscairn_engine_core::graph::Port;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

struct Counting;
thread_local! { static COUNTING: Cell<bool> = const { Cell::new(false) }; }
static CALLS: AtomicU64 = AtomicU64::new(0);
fn count() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        CALLS.fetch_add(1, Relaxed);
    }
}
// SAFETY: forwards to the system allocator, counting what the rendering thread asks and gives back.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: as the system allocator's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count();
        // SAFETY: as the system allocator's.
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: as the system allocator's.
        unsafe { System.realloc(pointer, layout, size) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn render(backend: &NullBackend, blocks: u32) {
    let mut stream = backend.playing().expect("a stream plays");
    COUNTING.with(|c| c.set(true));
    for _ in 0..blocks {
        std::hint::black_box(stream.render());
    }
    COUNTING.with(|c| c.set(false));
}

#[test]
fn the_callback_allocates_nothing() -> Result<(), String> {
    let home = std::env::temp_dir().join(format!("oscairn-audio-host-rt-{}", std::process::id()));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::env::set_var("OSCAIRN_DATA_HOME", &home);
    std::env::set_var("OSCAIRN_CONFIG_HOME", &home);
    let port = |id: &str| MidiPortInfo { identifier: id.into(), name: id.into() };
    let studio = Device { name: "Studio".into(), rates: vec![48000.0, 96000.0], sizes: vec![1300], channels: 4 }; // more than a block
    let backend = NullBackend::new(vec![studio], Vec::new(), false);
    backend.set_midi(vec![port("in")], vec![port("out")]);
    let mut config = AudioConfiguration::default();
    config.set_option("--buffer-frames", "1300").map_err(|e| e.message())?;
    let mut engine = AudioEngine::new(config, None, Some(Backend::Null(backend.clone())), |rate, frames, _| {
        let mut session = Session::with_layout(rate, frames, Vec::new(), vec![Port { id: 0, channels: 2 }])?;
        session.add_part("Keys", Default::default(), None)?;
        session.commit()?;
        Ok(session)
    })?;
    let play = br#"{"jsonrpc":"2.0","id":1,"method":"transport.set","params":{"playing":true,"clockOutputs":[{"kind":"all"}]}}"#;
    let reply = engine.with_session(|s| JsonRpc::new().dispatch(s, play)).unwrap_or_default();
    assert!(!reply.contains("\"error\""), "{reply}");

    for stream in 0..2 {
        for block in 0..200u32 {
            let notes = if block % 50 == 49 { 2000 } else { 4 }; // at times more than the queue holds
            for note in 0..notes {
                backend.feed("in", &[if note % 2 == 0 { 0x90 } else { 0x80 }, (note % 128) as u8, 90]);
            }
            backend.feed("in", &[0xF8]);
            backend.feed("in", &[0xD0, 30]);
            render(&backend, 2);
            engine.service();
        }
        if stream == 0 {
            let rate = AudioSetting { sample_rate: Some(96000.0), ..AudioSetting::default() };
            engine.with_session(|s| s.set_audio(&rate)).map_err(|e| e.to_string())?;
        }
    }
    assert!(!backend.sent().is_empty() && engine.with_session(|s| s.session_status()).midi_event_drops > 0, "the paths meant were taken");
    assert_eq!(CALLS.load(Relaxed), 0, "allocations and frees in the callback");
    drop(engine);
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}
