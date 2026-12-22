// SPDX-License-Identifier: AGPL-3.0-or-later
//
// oscairn-panel-dump: prints every message from a non-MIDI device panel (`PanelReader`), as the
// panel holder passes them on (it never opens the device itself), one line each: its four bytes,
// the kind, ID and value the map's layout reads from them, and the control the map gives that kind
// and ID, or "-" for none; then, on Ctrl-C or after --seconds, a table with a row per kind and ID:
// how often it came and its lowest and highest value. Move each control in turn and fill in the
// map's entries from the table (docs/fantom-0.md).
//   oscairn-panel-dump MAP [--socket NAME] [--seconds N]

use oscairn_fantom_link::{connect_panel_holder, kind_name, PanelEvent, PanelMap, PanelReader, PANEL_HOLDER_SOCKET};
use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString};
use std::io::Write;
use std::os::raw::{c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIGINT: c_int = 2;
const SIGPIPE: c_int = 13;
const SIGTERM: c_int = 15;

extern "C" {
    fn signal(signum: c_int, handler: usize) -> usize;
    fn atof(text: *const c_char) -> f64;
}

static STOPPING: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: c_int) {
    STOPPING.store(true, Ordering::SeqCst);
}

struct Seen {
    name: &'static str,
    count: u64,
    low: i64,
    high: i64,
    control: String,
}

struct Options<'a> {
    map: &'a OsStr,
    socket: &'a str,
    seconds: f64,
}

/// None: not a usage of this program.
fn options(arguments: &[OsString]) -> Option<Options<'_>> {
    let (map, rest) = arguments.split_first()?;
    let mut options = Options { map, socket: PANEL_HOLDER_SOCKET, seconds: 0.0 };
    for pair in rest.chunks(2) {
        let [option, value] = pair else { return None };
        match option.to_str()? {
            "--socket" => options.socket = value.to_str()?,
            // SAFETY: a NUL-terminated string that outlives the call.
            "--seconds" => options.seconds = unsafe { atof(CString::new(value.as_bytes()).ok()?.as_ptr()) },
            _ => return None,
        }
    }
    Some(options)
}

fn name(control: &str) -> &str {
    if control.is_empty() {
        "-"
    } else {
        control
    }
}

fn fail(status: i32, line: &str) -> ! {
    let _ = writeln!(std::io::stderr(), "{line}");
    std::process::exit(status);
}

fn main() {
    // SAFETY: 0 is SIG_DFL, which the Rust runtime changed: `| head` ends this program, as it does any other.
    unsafe { signal(SIGPIPE, 0) };
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(options) = options(&arguments) else {
        fail(2, "usage: oscairn-panel-dump MAP [--socket NAME] [--seconds N]");
    };
    let map = PanelMap::load(options.map.as_ref()).unwrap_or_else(|e| fail(2, &format!("oscairn-panel-dump: {e}")));
    // The device is the holder's alone: a second open can crash the kernel, and a reader that
    // opened and closed it would leave the panel unheld after. The connection made here is the
    // reader's, so the holder has one reader from the dump, not a probe and then a reader.
    let Ok(attached) = connect_panel_holder(options.socket) else {
        fail(
            1,
            &format!("oscairn-panel-dump: no panel holder at {}; start oscairn-panel-holder first (docs/fantom-0.md, \"The panel holder\")", options.socket),
        );
    };
    let handler = stop as extern "C" fn(c_int) as usize;
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        signal(SIGINT, handler);
        signal(SIGTERM, handler);
    }

    let seen = Arc::new(Mutex::new(BTreeMap::<(i32, u32), Seen>::new()));
    let table = Arc::clone(&seen);
    let sink = move |e: PanelEvent| {
        let [a, b, c, d] = e.raw;
        let kind = kind_name(e.kind);
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{a:02x} {b:02x} {c:02x} {d:02x}  {kind:<9} id {:<5} value {:<6} {}", e.id, e.value, name(&e.control));
        let _ = out.flush();
        let mut table = table.lock().unwrap_or_else(|p| p.into_inner());
        let s = table.entry((e.kind as i32, e.id)).or_insert(Seen { name: kind, count: 0, low: e.value, high: e.value, control: String::new() });
        s.count += 1;
        s.low = s.low.min(e.value);
        s.high = s.high.max(e.value);
        s.control = e.control;
    };
    let log = |line: &str| {
        // Unknown ones are on stdout already.
        if !line.starts_with("unknown message") && !line.starts_with("attached") {
            let _ = writeln!(std::io::stderr(), "oscairn-panel-dump: {line}");
        }
    };
    let reader = PanelReader::from_socket(options.socket, map, sink, log, Some(attached));
    let start = Instant::now();
    while !STOPPING.load(Ordering::SeqCst) && (options.seconds <= 0.0 || start.elapsed().as_secs_f64() < options.seconds) {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(reader); // the reader stops here

    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "\nkind       id     count   low     high    control");
    for ((_, id), s) in seen.lock().unwrap_or_else(|p| p.into_inner()).iter() {
        let _ = writeln!(out, "{:<9}  {id:<5}  {:<6}  {:<6}  {:<6}  {}", s.name, s.count, s.low, s.high, name(&s.control));
    }
}
