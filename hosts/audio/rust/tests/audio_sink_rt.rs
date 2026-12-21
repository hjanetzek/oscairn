// SPDX-License-Identifier: AGPL-3.0-or-later
// AudioSink::process and the null stream's render path must not allocate (AudioBackend.h:52-56).

use oscairn_audio_host::null_backend::{AudioSink, Device, NullBackend, StreamRequest};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

struct Counting;
thread_local! { static COUNTING: Cell<bool> = const { Cell::new(false) }; }
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: forwards to the system allocator, counting allocations on the rendering thread.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.fetch_add(1, Relaxed);
        }
        // SAFETY: as the system allocator's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: as the system allocator's.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.fetch_add(1, Relaxed);
        }
        // SAFETY: as the system allocator's.
        unsafe { System.realloc(pointer, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

struct Sink;

impl AudioSink for Sink {
    fn process(&self, _inputs: &[Vec<f32>], outputs: &mut [Vec<f32>], frames: u32) {
        for output in outputs {
            for value in output.iter_mut().take(frames as usize) {
                *value = 0.25;
            }
        }
    }
}

#[test]
fn null_stream_render_allocates_nothing() {
    let backend = NullBackend::new(
        vec![Device { name: "RT".to_string(), rates: vec![48000.0], sizes: vec![128], channels: 2 }],
        Vec::new(),
        false,
    );
    let mut stream = backend.open(&StreamRequest::default(), Arc::new(Sink)).expect("open RT stream");
    assert_eq!(stream.start(), "");
    let mut playing = backend.playing().expect("started RT stream");
    for _ in 0..10 {
        std::hint::black_box(playing.render());
    }

    ALLOCATIONS.store(0, Relaxed);
    COUNTING.with(|counting| counting.set(true));
    for _ in 0..1000 {
        std::hint::black_box(playing.render());
    }
    COUNTING.with(|counting| counting.set(false));

    assert!(playing.stats().callbacks >= 1010, "the render path did not run");
    assert_eq!(ALLOCATIONS.load(Relaxed), 0, "the render path allocated");
}
