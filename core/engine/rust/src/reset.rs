// SPDX-License-Identifier: AGPL-3.0-or-later
//! Factory reset (core/factory-reset/rust, RFC 0038) for the C++: the engine host does the one asked for at its start
//! (hosts/engine/main.cpp), and the C++ control layer asks for one (json_rpc.cpp, `system.reset`). Paths are UTF-8.
use oscairn_factory_reset::{apply, pending, request, Mode};
use std::ffi::{c_char, CStr};
use std::path::Path;

/// # Safety
/// `path` is a NUL-terminated string, alive for the call.
unsafe fn path<'a>(path: *const c_char) -> Option<&'a Path> {
    // SAFETY: the caller's contract.
    unsafe { CStr::from_ptr(path) }.to_str().ok().map(Path::new)
}

/// The reset waiting in `data`: 0 none, 1 settings, 2 everything.
/// # Safety
/// `data` is a NUL-terminated string, alive for the call.
#[no_mangle]
pub unsafe extern "C" fn rust_reset_pending(data: *const c_char) -> i32 {
    // SAFETY: the caller's contract.
    match unsafe { path(data) }.and_then(pending) {
        None => 0,
        Some(Mode::Settings) => 1,
        Some(Mode::Everything) => 2,
    }
}

/// Asks for a reset (as rust_reset_pending numbers them; 0 takes it back); whether it is written.
/// # Safety
/// `data` is a NUL-terminated string, alive for the call.
#[no_mangle]
pub unsafe extern "C" fn rust_reset_request(data: *const c_char, mode: i32) -> bool {
    let mode = match mode {
        1 => Some(Mode::Settings),
        2 => Some(Mode::Everything),
        _ => None,
    };
    // SAFETY: the caller's contract.
    unsafe { path(data) }.is_some_and(|data| request(data, mode).is_ok())
}

/// Does the reset asked for, if any, and logs it. Before anything in either folder is open.
/// # Safety
/// `data` and `config` are NUL-terminated strings, alive for the call.
#[no_mangle]
pub unsafe extern "C" fn rust_reset_apply(data: *const c_char, config: *const c_char) {
    // SAFETY: the caller's contract.
    let (Some(data), Some(config)) = (unsafe { path(data) }, unsafe { path(config) }) else { return };
    let Some((mode, left)) = apply(data, config) else { return };
    eprintln!("oscairn-engine: factory reset done ({})", mode.word());
    for why in left {
        eprintln!("oscairn-engine: factory reset: not removed: {why}");
    }
}
