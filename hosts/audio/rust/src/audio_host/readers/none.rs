// SPDX-License-Identifier: AGPL-3.0-or-later
//! A build with no device's readers: what asks for one is refused (`NoDeviceReaders.cpp`).

use super::Moves;
use crate::channel_map::AudioConfiguration;
use crate::null_backend::MidiPortInfo;
use oscairn_control::Session;

pub struct Readers;

pub fn check(config: &AudioConfiguration) -> Result<(), String> {
    for (asked, refusal) in [
        (&config.panel_device, "this build reads no panel (OSCAIRN_ROLAND_FANTOM0 is off)"),
        (&config.input_keys, "this build reads no input keys (OSCAIRN_ROLAND_FANTOM0 on Linux)"),
        (&config.keyboard_device, "this build reads no keyboard (OSCAIRN_ROLAND_FANTOM0 is off)"),
    ] {
        if !asked.is_empty() {
            return Err(refusal.into());
        }
    }
    Ok(())
}

pub fn keyboard_inputs(_: &AudioConfiguration) -> Vec<MidiPortInfo> {
    Vec::new()
}

impl Readers {
    pub fn open(_: &AudioConfiguration, _: &Moves, _: &mut Session, _: impl FnMut(usize, &[u8]) + Send + 'static) -> Result<Self, String> {
        Ok(Readers)
    }
    pub fn close(&mut self, _: &mut Session) {}
}
