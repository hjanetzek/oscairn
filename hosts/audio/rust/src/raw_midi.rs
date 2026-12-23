// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/RawMidi.h`: ALSA raw MIDI inputs, for a Linux kernel without the ALSA sequencer (a FANTOM-0's), where
//! midir, which reads only the sequencer, finds nothing: snd-seq-midi's port names, the devices (Linux), and the thread
//! that reads them.

#[cfg(all(feature = "host", target_os = "linux"))]
mod alsa;
#[cfg(all(feature = "host", unix))]
mod reader;
#[cfg(all(feature = "host", target_os = "linux"))]
pub use alsa::{alsa_sequencer, open_raw_midi, raw_midi_ports};
#[cfg(all(feature = "host", unix))]
pub use reader::{RawMidiReader, RawMidiSource};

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
