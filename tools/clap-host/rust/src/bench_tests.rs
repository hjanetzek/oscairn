// SPDX-License-Identifier: AGPL-3.0-or-later
//! The benchmark on the CLAP host's fixtures, whose folder KICK_CLAP_FIXTURES names (CTest sets it; without it, the tests
//! that load one say so and pass), and what it relies on in the host: its counters, and no allocation while rendering.
use super::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::PathBuf;
use std::time::Duration;

thread_local!(static FORBIDDEN: Cell<bool> = const { Cell::new(false) });
/// The system's allocator, ending the process when a thread allocates where it must not.
struct Guard;
fn check_allocation() {
    if FORBIDDEN.replace(false) {
        let _ = std::io::stderr().write_all(b"Heap allocation during rendering\n");
        std::process::abort();
    }
}
// SAFETY: the system's allocator, called as it was.
unsafe impl GlobalAlloc for Guard {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        check_allocation();
        // SAFETY: the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller's.
        unsafe { System.dealloc(block, layout) }
    }
}
#[global_allocator]
static GUARD: Guard = Guard;
fn without_allocating<T>(f: impl FnOnce() -> T) -> T {
    FORBIDDEN.set(true);
    let result = f();
    FORBIDDEN.set(false);
    result
}

fn fixture(kind: &str) -> Option<String> {
    let Some(folder) = std::env::var_os("KICK_CLAP_FIXTURES").map(PathBuf::from) else {
        eprintln!("skipped: KICK_CLAP_FIXTURES is not set");
        return None;
    };
    Some(folder.join(format!("kick-clap-fixture-{kind}.clap")).to_string_lossy().into_owned())
}
fn load(path: &str, id: &str) -> Instance {
    Instance::load(path, id, 48000.0, 16, false, 0).map_err(|e| e.message).unwrap()
}
fn process(host: &Instance) -> bool {
    let (mut left, mut right) = ([1f32; 16], [1f32; 16]);
    let channels = [left.as_mut_ptr(), right.as_mut_ptr()];
    // SAFETY: the calling thread is the only one processing this instance; two channels of 16 samples.
    without_allocating(|| unsafe { host.process(std::ptr::null(), 0, channels.as_ptr(), 2, 16, std::ptr::null(), 0, std::ptr::null()) })
}
fn parsed(arguments: &[&str]) -> Result<Options, String> {
    parse(&arguments.iter().map(|a| a.to_string()).collect::<Vec<_>>())
}

#[test]
fn timing_counts_misses_and_bounds_quantiles() {
    let mut t = Timing::new();
    for us in [500.0, 1000.0, 1200.0] {
        t.record(us, 48, 48000.0);
    }
    assert_eq!((t.calls, t.frames, t.deadline_misses), (3, 144, 1), "a block taking exactly its time is not a miss");
    assert_eq!((t.maximum_us, t.maximum_load), (1200.0, 1.2));
    assert!(t.load_upper_bound(0.5) >= 1.0);
    t.record(11000.0, 48, 48000.0);
    assert_eq!(t.load_upper_bound(1.0), f64::INFINITY, "the overflow bin has no upper bound");
    assert_eq!(number(t.load_upper_bound(1.0)), "null");
}

#[test]
fn json_text_and_numbers() {
    assert_eq!(quote("a\"\\\n\té"), "\"a\\\"\\\\\\u000a\\u0009é\"");
    for (n, text) in
        [(0.1, "0.1"), (48000.0, "48000"), (1.0 / 3.0, "0.333333333333"), (1e-5, "1e-05"), (1234567890123.0, "1.23456789012e+12"), (f64::NAN, "null")]
    {
        assert_eq!(number(n), text);
    }
}

#[test]
fn options_are_checked() {
    let with = |more: &[&str]| parsed(&[&["--plugin", "x", "--id", "x"], more].concat()).err();
    let o = parsed(&["--plugin", "p", "--id", "i", "--frames", "64", "--seconds", ".5", "--parameter", "7"]).ok().unwrap();
    assert_eq!((o.path.as_str(), o.id.as_str(), o.frames, o.seconds, o.parameter), ("p", "i", 64, 0.5, Some(7)));
    for (arguments, why) in [
        (&["--seconds", "nan"][..], "Invalid --seconds"),
        (&["--seconds", "inf"], "Invalid --seconds"),
        (&["--seconds", "1x"], "Invalid --seconds"),
        (&["--seconds", ""], "Invalid --seconds"),
        (&["--frames", "15"], "Invalid --frames"),
        (&["--frames", "32769"], "Invalid --frames"),
        (&["--instances", "-1"], "Invalid --instances"),
        (&["--notes", "2.5"], "Expected integer --notes"),
        (&["--parameter", "4294967295"], "Invalid --parameter"),
        (&["--rate"], "Missing value for --rate"),
        (&["--bad", "1"], "Unknown option --bad"),
        (&["--audible"], "Device options require --audio"),
        (&["--driver", "ALSA"], "Device options require --audio"),
    ] {
        assert_eq!(with(arguments).as_deref(), Some(why), "{arguments:?}");
    }
    assert_eq!(parsed(&[]).err().as_deref(), Some("Provide --plugin and --id"));
    assert!(with(&["--audio"]).is_none() && parsed(&["--help"]).is_ok_and(|o| o.help));
}

fn stress(path: String) -> Options {
    Options {
        path,
        id: "org.kick.test.synth".into(),
        instances: 3,
        notes: 4,
        parameter: Some(7),
        seconds: 0.1,
        warmup: 0.02,
        snapshot_ms: 10,
        ..Options::default()
    }
}

#[test]
fn a_block_of_the_workload_allocates_nothing() {
    let Some(path) = fixture("normal") else { return };
    let mut w = Workload::new(stress(path));
    assert!(w.load(), "{}", w.message);
    w.control(0.0);
    w.begin_measurement();
    without_allocating(|| w.render(128));
    assert_eq!(w.measured.calls, 1);
}

#[test]
fn the_measurement_is_exactly_as_long_as_asked_without_the_warmup() {
    let Some(path) = fixture("normal") else { return };
    let mut w = Workload::new(stress(path));
    assert!(w.load(), "{}", w.message);
    w.run();
    assert_eq!((w.measured.frames, w.measured.calls, w.failed), (4800, 38, false), "37 whole blocks and a part of one: {}", w.message);
    let report = w.report();
    assert!(report.contains("\"completed\":true") && report.contains("\"device\":null"), "{report}");
}

#[test]
fn the_host_counts_missed_deadlines_and_idle_blocks_apart() {
    let Some(path) = fixture("slow") else { return };
    let slow = load(&path, "org.kick.test.synth");
    assert!(process(&slow));
    let s = slow.statistics();
    assert_eq!((s.deadline_misses, s.control_silences), (1, 0));
    let Some(path) = fixture("normal") else { return };
    let asleep = load(&path, "org.kick.test.sleep");
    assert!(process(&asleep) && process(&asleep));
    let s = asleep.statistics();
    assert_eq!((s.idle_blocks, s.blocks), (1, 1));
}

#[test]
fn audio_keeps_processing_while_a_state_is_saved() {
    extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    let Some(path) = fixture("held_state") else { return };
    let held = load(&path, "org.kick.test.synth");
    let file = CString::new(path).unwrap();
    // SAFETY: the fixture, loaded by the host already; RTLD_NOW (2). It stays loaded.
    let library = unsafe { dlopen(file.as_ptr(), 2) };
    let symbol = |name: &CStr| {
        // SAFETY: a library's handle and a NUL-terminated name.
        let found = unsafe { dlsym(library, name.as_ptr()) };
        assert!(!library.is_null() && !found.is_null(), "{name:?}");
        found
    };
    // SAFETY: Fixture.cpp's bool fixture_saving_state() and void fixture_release_state().
    let saving: extern "C" fn() -> bool = unsafe { std::mem::transmute(symbol(c"fixture_saving_state")) };
    // SAFETY: as above.
    let release: extern "C" fn() = unsafe { std::mem::transmute(symbol(c"fixture_release_state")) };
    let folder = std::env::temp_dir().join(format!("kick-clap-benchmark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let saved = std::thread::scope(|s| {
        s.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !saving() && Instant::now() < deadline {
                std::thread::yield_now();
            }
            let reached = saving();
            let played = (0..10).all(|_| process(&held));
            release(); // before the checks, so a failure does not leave the save waiting
            assert!(reached && played, "the save reached its barrier: {reached}, every block played during it: {played}");
        });
        held.save_state(&folder.to_string_lossy())
    });
    let _ = std::fs::remove_dir_all(&folder);
    assert!(saved.is_ok(), "{}", saved.err().map_or(String::new(), |e| e.message));
    let s = held.statistics();
    assert_eq!((s.control_silences, s.process_errors, s.deadline_misses), (0, 0, 0));
}
