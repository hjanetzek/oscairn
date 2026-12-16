// SPDX-License-Identifier: AGPL-3.0-or-later
//! The LFO's process call allocates nothing: a block of events and its output buffers are all prepared before the
//! audio thread runs, and the plugin only reads the host's events and writes the host's output list.
use oscairn_lfo::clap_entry;
use oscairn_plugin::clap_sys::process::CLAP_PROCESS_CONTINUE;
use oscairn_plugin::testing::Harness;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[allow(dead_code)]
mod common;
use common::{midi, note_on, param, OutputHost, RawEvent};

struct Counting;
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<u32> = const { Cell::new(0) };
}
// SAFETY: System's allocator with a thread-local count beside it, as the SDK's own allocation test does.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
        }
        // SAFETY: the caller's layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: the caller's pointer, from alloc.
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn processing_allocates_nothing() {
    let mut h = OutputHost::new(&clap_entry, 48000.0, 256);
    let events: Vec<RawEvent> = (0..64)
        .map(|i| match i % 4 {
            0 => param(i * 4, 1 + (i % 9), f64::from(i) / 64.0),
            1 => note_on(i * 4, 1, 60, 0.8),
            2 => midi(i * 4, [0x90, 61, 100]),
            _ => param(i * 4, 5, 1.0),
        })
        .collect();
    // A first block, as a host warms up: its allocations are not the audio thread's steady-state ones.
    assert!(h.process(256, &events, None) > 0);
    COUNTING.with(|c| c.set(true));
    let sent = h.process(256, &events, None);
    COUNTING.with(|c| c.set(false));
    assert!(
        sent > 0,
        "the LFO must send its output events through the registered space"
    );
    assert_eq!(ALLOCATIONS.with(Cell::get), 0);
}

#[test]
fn sdk_harness_process_allocates_nothing() {
    let mut h = Harness::new(&clap_entry, c"org.oscairn.lfo", 48000.0, 256).unwrap();
    let mut out = vec![vec![0.0f32; 256]; 2];
    let events: Vec<oscairn_plugin::testing::Send> = (0..64)
        .map(|i| match i % 4 {
            0 => oscairn_plugin::testing::Send::Param {
                time: i * 4,
                id: 1 + (i % 9),
                value: f64::from(i) / 64.0,
            },
            1 => oscairn_plugin::testing::Send::NoteOn {
                time: i * 4,
                id: 1,
                key: 60,
                velocity: 0.8,
            },
            2 => oscairn_plugin::testing::Send::Midi {
                time: i * 4,
                data: [0x90, 61, 100],
            },
            _ => oscairn_plugin::testing::Send::Param {
                time: i * 4,
                id: 5,
                value: 1.0,
            },
        })
        .collect();
    h.process(&mut [], &mut out, &events);
    COUNTING.with(|c| c.set(true));
    let (status, _) = h.process(&mut [], &mut out, &events);
    COUNTING.with(|c| c.set(false));
    assert_eq!(status, CLAP_PROCESS_CONTINUE);
    assert_eq!(ALLOCATIONS.with(Cell::get), 0);
}
