// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/MidiStream.h`: a MIDI 1.0 byte stream cut into whole messages.

/// The largest SysEx kept whole, in bytes, F0 to F7 included (`MidiStream.h`'s `maxSysEx`).
pub const MAX_SYSEX: usize = 1024;

/// A MIDI 1.0 byte stream, as a raw MIDI device gives it, cut into whole messages as the ALSA sequencer would
/// deliver them (`MidiStream.h`'s `MidiStream`). A message may arrive across any number of reads.
///
/// - Running status: data bytes after a channel message repeat its status. A system common message or SysEx
///   cancels it.
/// - Real-time bytes (F8 to FF) are messages of their own at once, even inside another.
/// - Data bytes with no status to belong to are skipped; a message cut short by another status is dropped.
/// - SysEx is kept whole, F0 to F7, up to `MAX_SYSEX` bytes; a longer one, or one cut short by another
///   status, is dropped whole. The engine passes SysEx over either way.
///
/// No allocation; one stream per device, used by one thread.
pub struct MidiStream {
    running: u8,
    sysex: bool,
    overflow: bool,
    have: usize,
    need: usize,
    buffer: [u8; MAX_SYSEX],
}

impl Default for MidiStream {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiStream {
    pub fn new() -> Self {
        MidiStream { running: 0, sysex: false, overflow: false, have: 0, need: 0, buffer: [0; MAX_SYSEX] }
    }

    /// Calls `message` for each message `data` completes (`MidiStream.h`'s `feed`).
    pub fn feed<F: FnMut(&[u8])>(&mut self, data: &[u8], mut message: F) {
        for &b in data {
            if b >= 0xF8 {
                message(&[b]);
                continue;
            }
            if self.sysex {
                if b < 0x80 {
                    if self.have < MAX_SYSEX {
                        self.buffer[self.have] = b;
                        self.have += 1;
                    } else {
                        self.overflow = true;
                    }
                    continue;
                }
                if b == 0xF7 && !self.overflow && self.have < MAX_SYSEX {
                    self.buffer[self.have] = b;
                    self.have += 1;
                    message(&self.buffer[..self.have]);
                }
                self.sysex = false;
                self.have = 0;
                if b == 0xF7 {
                    continue;
                }
            }
            if b >= 0x80 {
                self.have = 0;
                if b == 0xF7 {
                    self.running = 0;
                    continue; // an end with no start
                }
                if b == 0xF0 {
                    self.running = 0;
                    self.sysex = true;
                    self.overflow = false;
                    self.buffer[0] = b;
                    self.have = 1;
                    continue;
                }
                if b > 0xF0 {
                    self.running = 0;
                } else {
                    self.running = b;
                }
                self.need = Self::length(b);
                if self.need == 0 {
                    continue; // F4, F5: undefined
                }
                self.buffer[0] = b;
                self.have = 1;
                if self.have == self.need {
                    message(&self.buffer[..self.have]);
                    self.have = 0;
                }
                continue;
            }
            if self.have == 0 {
                if self.running == 0 {
                    continue; // nothing to belong to
                }
                self.buffer[0] = self.running;
                self.have = 1;
                self.need = Self::length(self.running);
            }
            self.buffer[self.have] = b;
            self.have += 1;
            if self.have == self.need {
                message(&self.buffer[..self.have]);
                self.have = 0;
            }
        }
    }

    /// A message's size by its status byte, status included; 0 for an undefined one (`MidiStream.h`'s `length`).
    fn length(status: u8) -> usize {
        if status < 0xF0 {
            return if (status & 0xE0) == 0xC0 { 2 } else { 3 }; // program change and channel pressure: one data byte
        }
        match status {
            0xF1 | 0xF3 => 2,
            0xF2 => 3,
            0xF6 => 1,
            _ => 0,
        }
    }
}
