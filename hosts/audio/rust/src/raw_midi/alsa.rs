// SPDX-License-Identifier: AGPL-3.0-or-later
//! `RawMidi_linux.cpp`'s calls of ALSA: whether it has a sequencer, the cards' raw MIDI inputs, and one opened.

use super::{sequencer_port_name, RawMidiPort, RawMidiSource};
use alsa_sys::*;
use std::ffi::{c_char, c_int, CStr, CString};
use std::os::fd::{AsRawFd, RawFd};
use std::ptr::null_mut;

// SND_RAWMIDI_NONBLOCK and SND_CTL_NONBLOCK, which alsa-sys leaves out.
const RAWMIDI_NONBLOCK: c_int = 2;
const CTL_NONBLOCK: c_int = 1;

/// Whether the ALSA sequencer opens (/dev/snd/seq). Where it does, midir's inputs are used.
pub fn alsa_sequencer() -> bool {
    let mut seq = null_mut();
    // SAFETY: a handle for ALSA to fill in, closed once if it did.
    unsafe {
        let open = snd_seq_open(&mut seq, c"default".as_ptr(), SND_SEQ_OPEN_INPUT as c_int, SND_SEQ_NONBLOCK as c_int) >= 0;
        if open {
            snd_seq_close(seq);
        }
        open
    }
}

struct Info(*mut snd_rawmidi_info_t);
impl Drop for Info {
    fn drop(&mut self) {
        // SAFETY: what snd_rawmidi_info_malloc gave, freed once.
        unsafe { snd_rawmidi_info_free(self.0) };
    }
}
impl Info {
    /// The subdevice's of a device of the card, if it has it.
    fn select(&mut self, ctl: &Card, device: c_int, stream: snd_rawmidi_stream_t, subdevice: u32) -> bool {
        // SAFETY: a live info and a live card.
        unsafe {
            snd_rawmidi_info_set_device(self.0, device as u32);
            snd_rawmidi_info_set_stream(self.0, stream);
            snd_rawmidi_info_set_subdevice(self.0, subdevice);
            snd_ctl_rawmidi_info(ctl.0, self.0) >= 0
        }
    }
    fn subdevices(&self) -> u32 {
        // SAFETY: a live info.
        unsafe { snd_rawmidi_info_get_subdevices_count(self.0) }
    }
    fn text(&self, of: unsafe extern "C" fn(*const snd_rawmidi_info_t) -> *const c_char) -> String {
        // SAFETY: a live info, whose string lives as long; copied here.
        let text = unsafe { of(self.0) };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: ALSA's string, NUL-ended.
        unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
    }
}

struct Card(*mut snd_ctl_t);
impl Card {
    fn open(card: c_int) -> Option<Self> {
        let name = CString::new(format!("hw:{card}")).ok()?;
        let mut ctl = null_mut();
        // SAFETY: a handle for ALSA to fill in and a NUL-ended name.
        (unsafe { snd_ctl_open(&mut ctl, name.as_ptr(), CTL_NONBLOCK) } >= 0).then_some(Card(ctl))
    }
}
impl Drop for Card {
    fn drop(&mut self) {
        // SAFETY: what snd_ctl_open gave, closed once.
        unsafe { snd_ctl_close(self.0) };
    }
}

/// Every card's raw MIDI inputs, in card, device and subdevice order.
pub fn raw_midi_ports() -> Vec<RawMidiPort> {
    let mut ports = Vec::new();
    let mut info = null_mut();
    // SAFETY: an info for ALSA to make.
    if unsafe { snd_rawmidi_info_malloc(&mut info) } < 0 {
        return ports;
    }
    let mut info = Info(info);
    let mut card = -1;
    // SAFETY: a number ALSA moves to the next card's, -1 after the last.
    while unsafe { snd_card_next(&mut card) } >= 0 && card >= 0 {
        let Some(ctl) = Card::open(card) else { continue };
        let mut device = -1;
        // SAFETY: a live card, and a number ALSA moves to its next device's.
        while unsafe { snd_ctl_rawmidi_next_device(ctl.0, &mut device) } >= 0 && device >= 0 {
            let mut count = |stream| if info.select(&ctl, device, stream, 0) { info.subdevices() } else { 0 };
            let (outputs, inputs) = (count(SND_RAWMIDI_STREAM_OUTPUT), count(SND_RAWMIDI_STREAM_INPUT));
            let named = inputs.max(outputs).min(32); // snd-seq-midi's ports per device, at most 256 / 8
            for sub in 0..inputs.min(named) {
                // snd-seq-midi names a port that has an output after the output's subdevice.
                if !info.select(&ctl, device, if sub < outputs { SND_RAWMIDI_STREAM_OUTPUT } else { SND_RAWMIDI_STREAM_INPUT }, sub) {
                    continue;
                }
                let (own, whole) = (info.text(snd_rawmidi_info_get_subdevice_name), info.text(snd_rawmidi_info_get_name));
                ports.push(RawMidiPort { identifier: format!("hw:{card},{device},{sub}"), name: sequencer_port_name(&own, &whole, named, card, device, sub) });
            }
        }
    }
    ports
}

struct Input {
    midi: *mut snd_rawmidi_t,
    fd: RawFd,
}
// SAFETY: an ALSA handle is any one thread's at a time, and the reader that owns this uses it on its own.
unsafe impl Send for Input {}
impl AsRawFd for Input {
    fn as_raw_fd(&self) -> RawFd {
        self.fd // a hw device: its descriptor is read as ALSA reads it
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: what snd_rawmidi_open gave, closed once.
        unsafe { snd_rawmidi_close(self.midi) };
    }
}

/// A raw MIDI input opened by its identifier, non-blocking; none if it does not open.
pub fn open_raw_midi(identifier: &str) -> Option<RawMidiSource> {
    let name = CString::new(identifier).ok()?;
    let mut midi = null_mut();
    // SAFETY: a handle for ALSA to fill in, no output, and a NUL-ended name.
    if unsafe { snd_rawmidi_open(&mut midi, null_mut(), name.as_ptr(), RAWMIDI_NONBLOCK) } < 0 {
        return None;
    }
    let mut input = Input { midi, fd: -1 };
    let mut poll = libc::pollfd { fd: -1, events: 0, revents: 0 };
    // SAFETY: a live handle and room for the one descriptor.
    if unsafe { snd_rawmidi_poll_descriptors(midi, &mut poll, 1) } != 1 {
        return None;
    }
    input.fd = poll.fd;
    Some(Box::new(input))
}
