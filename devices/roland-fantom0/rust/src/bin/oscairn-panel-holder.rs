// SPDX-License-Identifier: AGPL-3.0-or-later
//
// oscairn-panel-holder: holds a FANTOM-0's panel device for as long as the system runs, and
// passes each of its messages to the readers attached to its socket: the engine, and
// oscairn-panel-dump (`hold_panel`; docs/fantom-0.md, "The panel holder"). One runs at a time;
// SIGTERM stops it. It leaves the session it was started in, so the shell that started it can go.
//   oscairn-panel-holder DEVICE [--socket NAME] [--take-over]
// --take-over: when a holder runs, take the open device, its socket and its readers from it, nothing
// closed in between; it keeps them, and this ends with 1, when it is too old to hand them over.

use oscairn_fantom_link::{hold_panel, PanelDevice, PANEL_HOLDER_SOCKET};
use std::ffi::c_void;
use std::io::Write;
use std::os::raw::{c_char, c_int};

extern "C" {
    fn setsid() -> c_int;
    #[cfg(target_os = "linux")]
    fn signal(signum: c_int, handler: usize) -> usize;
    fn time(out: *mut i64) -> i64;
    fn localtime(time: *const i64) -> *const c_void;
    fn strftime(out: *mut c_char, size: usize, format: *const c_char, tm: *const c_void) -> usize;
}

/// The local time as "2026-11-12 21:04:05" (the standard library knows no time zones).
fn now() -> String {
    let mut text = [0u8; 32];
    // SAFETY: one thread; localtime's static struct tm is only passed on, and strftime writes at most the buffer's size.
    let length = unsafe {
        let seconds = time(std::ptr::null_mut());
        let tm = localtime(&seconds);
        if tm.is_null() {
            0
        } else {
            strftime(text.as_mut_ptr().cast(), text.len(), c"%Y-%m-%d %H:%M:%S".as_ptr(), tm)
        }
    };
    String::from_utf8_lossy(&text[..length]).into_owned()
}

fn main() {
    // Roland's tickgen module keeps sending signal 42 to a stale pid; ignored first (docs/fantom-0.md, "Signal 42").
    #[cfg(target_os = "linux")]
    // SAFETY: 1 is SIG_IGN; no handler of ours runs.
    unsafe {
        signal(42, 1);
    }
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // A name that is not UTF-8 is refused, never opened under another spelling.
    let arguments: Vec<_> = arguments.iter().map(|a| a.to_str()).collect();
    let (take_over, arguments) = match &arguments[..] {
        [rest @ .., Some("--take-over")] => (true, rest),
        all => (false, all),
    };
    let (device, socket) = match arguments[..] {
        [Some(device)] => (device, PANEL_HOLDER_SOCKET),
        [Some(device), Some("--socket"), Some(socket)] => (device, socket),
        _ => {
            let _ = writeln!(std::io::stderr(), "usage: oscairn-panel-holder DEVICE [--socket NAME] [--take-over]");
            std::process::exit(2);
        }
    };
    // SAFETY: no arguments, nothing borrowed.
    unsafe { setsid() };
    let log = |line: &str| {
        let _ = writeln!(std::io::stderr(), "{} oscairn-panel-holder: {line}", now());
    };
    std::process::exit(hold_panel(device, socket, log, PanelDevice { take_over, ..PanelDevice::default() }));
}
