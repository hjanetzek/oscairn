// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/RawMidi.h`: the pure part of the raw MIDI input, snd-seq-midi's port name derivation.
//!
//! The Linux device enumeration and the reader thread (`rawMidiPorts`, `openRawMidi`, `RawMidiReader`) live in
//! `RawMidi_linux.cpp` and are outside this slice.

/// A raw MIDI input's address and name (`RawMidi.h`'s `RawMidiPort`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawMidiPort {
    pub identifier: String,
    pub name: String,
}

/// snd-seq-midi's name for port `subdevice` of a raw MIDI device of `ports` (the larger of its input and output
/// subdevice counts), from the subdevice's and the device's names (`RawMidi_linux.cpp`'s `sequencerPortName`,
/// declared in `RawMidi.h`).
pub fn sequencer_port_name(subdevice_name: &str, device_name: &str, ports: u32, card: i32, device: i32, subdevice: u32) -> String {
    if !subdevice_name.is_empty() {
        return subdevice_name.to_string();
    }
    let suffix = if ports > 1 { format!("-{subdevice}") } else { String::new() };
    if !device_name.is_empty() {
        return format!("{device_name}{suffix}");
    }
    format!("MIDI {card}-{device}{suffix}")
}
