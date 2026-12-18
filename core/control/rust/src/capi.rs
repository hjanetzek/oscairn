// SPDX-License-Identifier: AGPL-3.0-or-later
//! The C seam the C++ engine host (hosts/engine, built with OSCAIRN_CONTROL=rust) drives the Rust `Session` and
//! `LocalServer` through: include/oscairn/control_rust.h. Only what the host calls; Rust components call each other
//! directly (RFC 0049). Deleted when the host itself is Rust.
//! Threads: every call but `oscairn_session_audio_process` is the control thread's; that one is the audio thread's.
//! Safety, for every function: handles are this seam's, live, each freed once; strings are NUL-ended; buffers hold `size`.
#![allow(unsafe_code)] // C pointers and strings across the seam
#![allow(clippy::missing_safety_doc)] // the module's, above

use crate::session::{ChainPlace, InputKind, PartInput, SessionAudio};
use crate::{LocalServer, Session};
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};

/// `message` into the caller's buffer of `size` bytes, cut to fit and NUL-ended; none if `error` is null.
fn report(error: *mut c_char, size: usize, message: &str) {
    if error.is_null() || size == 0 {
        return;
    }
    let n = message.len().min(size - 1);
    // SAFETY: the caller gives `size` writable bytes at `error`.
    unsafe {
        std::ptr::copy_nonoverlapping(message.as_ptr(), error.cast::<u8>(), n);
        *error.add(n) = 0;
    }
}

/// A C string as UTF-8; none if null or not UTF-8.
fn text<'a>(s: *const c_char) -> Option<&'a str> {
    // SAFETY: the caller gives a NUL-ended string, alive for the call.
    (!s.is_null()).then(|| unsafe { CStr::from_ptr(s) }).and_then(|s| s.to_str().ok())
}

/// A session of `rate` Hz and blocks of up to `frames`, its plugins' helpers set (`worker`, `scan`; empty or null: the
/// environment's), and the startup Performance from `plugins` (AudioEngine's): a Synth part, the synth into the delay, and a
/// Sequencer part whose step sequencer plays the synth, with undo starting there. Null with `error` set if it fails.
#[no_mangle]
pub unsafe extern "C" fn oscairn_session_new(
    rate: f64,
    frames: u32,
    plugins: *const c_char,
    worker: *const c_char,
    scan: *const c_char,
    error: *mut c_char,
    size: usize,
) -> *mut Session {
    let start = || -> Result<Session, String> {
        let plugins = text(plugins).ok_or("no plugin folder")?;
        let mut session = Session::new(rate, frames)?;
        let mut policy = session.placement_policy().clone();
        if let Some(w) = text(worker).filter(|w| !w.is_empty()) {
            policy.worker = w.to_owned();
        }
        if let Some(s) = text(scan).filter(|s| !s.is_empty()) {
            policy.scan = s.to_owned();
        }
        session.set_placement_policy(policy);
        session.set_bundled_plugins(vec![PathBuf::from(plugins)]);
        let file = |name: &str| Path::new(plugins).join(name).to_string_lossy().into_owned();
        let seq = session.add("sequencer", &file("oscairn-step-sequencer.clap"), "")?;
        let synth = session.add("synth", &file("oscairn-basic-synth.clap"), "")?;
        let delay = session.add("delay", &file("oscairn-delay.clap"), "")?;
        let synth_part = session.add_part("Synth", PartInput::default(), None)?;
        session.insert_into_part(synth_part, 0, synth, ChainPlace::default())?;
        session.insert_into_part(synth_part, 1, delay, ChainPlace::default())?;
        let groovebox = session.add_part("Sequencer", PartInput { kind: InputKind::None, ..PartInput::default() }, None)?;
        session.insert_into_part(groovebox, 0, seq, ChainPlace::default())?;
        session.connect_notes(seq, synth)?;
        session.commit()?;
        session.clear_history();
        Ok(session)
    };
    match start() {
        Ok(session) => Box::into_raw(Box::new(session)),
        Err(e) => {
            report(error, size, &e);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn oscairn_session_free(session: *mut Session) {
    if !session.is_null() {
        // SAFETY: made by oscairn_session_new, freed once.
        drop(unsafe { Box::from_raw(session) });
    }
}

/// The session's audio side, for the audio thread; once (null after).
#[no_mangle]
pub unsafe extern "C" fn oscairn_session_take_audio(session: *mut Session) -> *mut SessionAudio {
    // SAFETY: a live session, on the control thread.
    match unsafe { session.as_mut() }.and_then(Session::take_audio) {
        Some(audio) => Box::into_raw(Box::new(audio)),
        None => std::ptr::null_mut(),
    }
}

/// After the audio thread's last process().
#[no_mangle]
pub unsafe extern "C" fn oscairn_session_audio_free(audio: *mut SessionAudio) {
    if !audio.is_null() {
        // SAFETY: made by oscairn_session_take_audio, freed once.
        drop(unsafe { Box::from_raw(audio) });
    }
}

/// One block into `channels` outputs of `frames` frames (the graph's first two). False: invalid arguments, outputs
/// silenced. Allocates nothing, takes no lock.
#[no_mangle]
pub unsafe extern "C" fn oscairn_session_audio_process(audio: *mut SessionAudio, outputs: *const *mut f32, channels: u32, frames: u32) -> bool {
    // SAFETY: a live audio side, on the audio thread alone.
    let Some(audio) = (unsafe { audio.as_mut() }) else { return false };
    if outputs.is_null() {
        return false;
    }
    // SAFETY: `channels` pointers at `outputs`, each to `frames` floats.
    let outputs = unsafe { std::slice::from_raw_parts(outputs, channels as usize) };
    audio.process(outputs, frames)
}

/// The control tick (Session::service). False with `error` set: what failed this tick; the next starts again.
#[no_mangle]
pub unsafe extern "C" fn oscairn_session_service(session: *mut Session, error: *mut c_char, size: usize) -> bool {
    // SAFETY: a live session, on the control thread.
    let Some(session) = (unsafe { session.as_mut() }) else { return false };
    session.service().map_err(|e| report(error, size, &e)).is_ok()
}

/// The transport's play state (Control::setPlaying).
#[no_mangle]
pub unsafe extern "C" fn oscairn_session_set_playing(session: *mut Session, playing: bool) {
    // SAFETY: a live session, on the control thread.
    if let Some(session) = unsafe { session.as_mut() } {
        session.set_playing(playing);
    }
}

#[no_mangle]
pub extern "C" fn oscairn_server_new() -> *mut LocalServer {
    Box::into_raw(Box::new(LocalServer::new()))
}

#[no_mangle]
pub unsafe extern "C" fn oscairn_server_free(server: *mut LocalServer) {
    if !server.is_null() {
        // SAFETY: made by oscairn_server_new, freed once.
        drop(unsafe { Box::from_raw(server) });
    }
}

/// Listens at `path`, whose folder must be this user's and private. False with `error` set if not.
#[no_mangle]
pub unsafe extern "C" fn oscairn_server_listen(server: *mut LocalServer, path: *const c_char, error: *mut c_char, size: usize) -> bool {
    // SAFETY: a live server, on the control thread.
    let (Some(server), Some(path)) = (unsafe { server.as_mut() }, text(path)) else {
        report(error, size, "no server or path");
        return false;
    };
    server.listen(Path::new(path)).map_err(|e| report(error, size, &e.to_string())).is_ok()
}

/// A connection made elsewhere (one end of a socket pair), the server's from now on, closed by it; false (and closed) if refused.
#[cfg(unix)]
#[no_mangle]
pub unsafe extern "C" fn oscairn_server_adopt(server: *mut LocalServer, socket: i32) -> bool {
    use std::os::fd::FromRawFd;
    // SAFETY: the caller hands over an open socket it no longer uses.
    let stream = unsafe { crate::local_transport::UnixStream::from_raw_fd(socket) };
    // SAFETY: a live server, on the control thread.
    unsafe { server.as_mut() }.is_some_and(|s| s.adopt(stream))
}

/// `wake(context)` from the server's own thread when a request comes (LocalServer::watch). False if it cannot watch.
#[no_mangle]
pub unsafe extern "C" fn oscairn_server_watch(server: *mut LocalServer, wake: extern "C" fn(*mut c_void), context: *mut c_void) -> bool {
    struct Context(*mut c_void);
    // SAFETY: the caller's context is safe to use from the server's thread (it says so by passing it).
    unsafe impl Send for Context {}
    unsafe impl Sync for Context {}
    let context = Context(context);
    // SAFETY: a live server, on the control thread.
    let Some(server) = (unsafe { server.as_mut() }) else { return false };
    server
        .watch(move || {
            let c = &context;
            wake(c.0)
        })
        .is_ok()
}

/// The requests answered and what changed sent (LocalServer::poll); `now` in steady nanoseconds.
#[no_mangle]
pub unsafe extern "C" fn oscairn_server_poll(server: *mut LocalServer, session: *mut Session, now: u64) {
    // SAFETY: both live, on the control thread.
    if let (Some(server), Some(session)) = unsafe { (server.as_mut(), session.as_mut()) } {
        server.poll(session, now);
    }
}

/// A managed engine may stop: its UIs attached and all released it.
#[no_mangle]
pub unsafe extern "C" fn oscairn_server_released(server: *const LocalServer) -> bool {
    // SAFETY: a live server.
    unsafe { server.as_ref() }.is_some_and(LocalServer::released)
}
