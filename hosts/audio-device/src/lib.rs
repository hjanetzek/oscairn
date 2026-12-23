// SPDX-License-Identifier: AGPL-3.0-or-later
//! The engine's audio devices on cpal: a Rust API (hosts/audio/rust's `cpal_backend` uses it directly) and, over it, the C table of
//! `include/oscairn_audio_device.h`.

pub mod core;
mod host;
pub mod midi;

pub use host::{api, c_callback, describe, generation, list, open, pick_channels, pick_frames, Caps, Info, Request, StatsOut, Stream};

use std::ffi::c_char;

/// The table the engine loads this library for.
#[no_mangle]
pub extern "C" fn oscairn_audio_device_api() -> *const host::Api {
    api()
}

/// Copies `text` into a C buffer, cut to fit, always ended.
pub(crate) fn put(text: &str, buffer: *mut c_char, size: u64) {
    if buffer.is_null() || size == 0 {
        return;
    }
    let n = text.len().min(size as usize - 1);
    // SAFETY: the caller's buffer holds `size` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), buffer.cast::<u8>(), n);
        *buffer.add(n) = 0;
    }
}
