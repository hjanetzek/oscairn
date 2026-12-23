// SPDX-License-Identifier: AGPL-3.0-or-later
//! The staticlib the C++ engine host links with OSCAIRN_CONTROL=rust (hosts/engine/CMakeLists.txt): the Rust Session's C seam
//! (`oscairn_control::capi`, include/oscairn/control_rust.h), and what of the engine's shell is Rust already, through
//! hosts/engine/RustHost.h: web repositories, a profile's session setup, preinstalled packages and Mackie surfaces.
//! Deleted when the host itself is Rust, as the seam is.
//! Threads: every call is the control thread's but `oscairn_surfaces_midi`, any MIDI input thread's.
//! Safety, for every function: handles are this seam's or `capi`'s, live, each freed once; strings are NUL-ended.
#![allow(clippy::missing_safety_doc)] // the module's, above

use oscairn_audio_host::controller_surfaces::{ControllerSurfaces, Key, SurfaceInput};
use oscairn_audio_host::session_surfaces::OnSession;
use oscairn_audio_host::web_transport;
pub use oscairn_control::capi;
use oscairn_control::{repository, Session};
use oscairn_hosts_common::{profile::read_profile, session_setup::set_up_session};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// A C string as text; empty if null.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: the caller gives a NUL-ended string, alive for the call.
    unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
}

/// Whether it worked; if not, why into the caller's `size` bytes at `error`, cut to fit and NUL-ended.
unsafe fn answer(result: Result<(), String>, error: *mut c_char, size: usize) -> bool {
    let Err(why) = result else { return true };
    if !error.is_null() && size != 0 {
        let n = why.len().min(size - 1);
        // SAFETY: the caller gives `size` writable bytes at `error`.
        unsafe {
            std::ptr::copy_nonoverlapping(why.as_ptr(), error.cast::<u8>(), n);
            *error.add(n) = 0;
        }
    }
    false
}

/// useWebTransport: package repositories on the web (RFC 0031) for every Session of this process.
#[no_mangle]
pub extern "C" fn oscairn_host_use_web_transport() {
    repository::set_transport(web_transport::transport());
}

/// setUpSession: the budget, memory classes, always-available apps, repositories and capture bounds of `profile`, a name or a file.
#[no_mangle]
pub unsafe extern "C" fn oscairn_host_set_up_session(session: *mut Session, profile: *const c_char, error: *mut c_char, size: usize) -> bool {
    // SAFETY: a live session on its control thread, a string and a buffer (the module's).
    unsafe {
        let Some(session) = session.as_mut() else { return false };
        answer(read_profile(&text(profile)).map_err(|e| e.to_string()).and_then(|p| set_up_session(session, &p, 0)), error, size)
    }
}

/// Session::preinstall: the packages of the snapshot in `folder`, which `oscairn_session_service` then moves on.
#[no_mangle]
pub unsafe extern "C" fn oscairn_host_preinstall(session: *mut Session, folder: *const c_char, error: *mut c_char, size: usize) -> bool {
    // SAFETY: as above.
    unsafe {
        let Some(session) = session.as_mut() else { return false };
        answer(session.preinstall(Path::new(&text(folder))), error, size)
    }
}

/// The surfaces, the control thread's, and their input queue, the MIDI threads'.
pub struct Surfaces {
    surfaces: Mutex<ControllerSurfaces>, // taken on the control thread alone: a MIDI thread takes the queue's lock only
    input: SurfaceInput,
}

/// A Mackie port: the source number of its input (-1: it has none now), and whether it has a display.
#[repr(C)]
pub struct OscairnSurfacePort {
    pub device: *const c_char,
    pub port: u32,
    pub source: i32,
    pub display: bool,
}

#[no_mangle]
pub extern "C" fn oscairn_surfaces_new() -> *mut Surfaces {
    let surfaces = ControllerSurfaces::default();
    let input = surfaces.input();
    Box::into_raw(Box::new(Surfaces { surfaces: Mutex::new(surfaces), input }))
}
#[no_mangle]
pub unsafe extern "C" fn oscairn_surfaces_free(surfaces: *mut Surfaces) {
    if !surfaces.is_null() {
        // SAFETY: made by oscairn_surfaces_new, freed once.
        drop(unsafe { Box::from_raw(surfaces) });
    }
}

/// ControllerSurfaces::bind: the Mackie ports, and whether any output takes feedback. Their state starts again.
#[no_mangle]
pub unsafe extern "C" fn oscairn_surfaces_bind(surfaces: *const Surfaces, ports: *const OscairnSurfacePort, count: usize, feedback: bool) {
    // SAFETY: live surfaces, and `count` ports at `ports` or none.
    let (Some(s), ports) = (unsafe { surfaces.as_ref() }, if count == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(ports, count) } }) else { return };
    // SAFETY: each port's device is a string (the module's).
    let key = |p: &OscairnSurfacePort| Key::new(unsafe { text(p.device) }, p.port);
    let sources = ports.iter().filter_map(|p| Some((u8::try_from(p.source).ok()?, key(p)))).collect();
    let displays = ports.iter().map(|p| (key(p), p.display)).collect();
    s.surfaces.lock().unwrap_or_else(PoisonError::into_inner).bind(sources, displays, feedback);
}

/// ControllerSurfaces::midi: a message from the input numbered `source`; ignored unless it is a bound port's.
#[no_mangle]
pub unsafe extern "C" fn oscairn_surfaces_midi(surfaces: *const Surfaces, source: u8, bytes: *const u8, size: usize) {
    if bytes.is_null() || size == 0 {
        return;
    }
    // SAFETY: live surfaces, and `size` bytes at `bytes`.
    if let (Some(s), bytes) = unsafe { (surfaces.as_ref(), std::slice::from_raw_parts(bytes, size)) } {
        s.input.midi(source, bytes);
    }
}

/// ControllerSurfaces::service: the messages taken, played on the session, and what changed handed to `send`.
#[no_mangle]
pub unsafe extern "C" fn oscairn_surfaces_service(
    surfaces: *const Surfaces,
    session: *mut Session,
    send: extern "C" fn(*mut c_void, *const c_char, u32, *const u8, usize),
    context: *mut c_void,
) {
    // SAFETY: live surfaces and a live session, on the control thread.
    let (Some(s), Some(session)) = (unsafe { (surfaces.as_ref(), session.as_mut()) }) else { return };
    s.surfaces.lock().unwrap_or_else(PoisonError::into_inner).service(&mut OnSession(session), |to, bytes| {
        if let Ok(device) = CString::new(to.device.as_str()) {
            send(context, device.as_ptr(), to.port, bytes.as_ptr(), bytes.len());
        }
    });
}
