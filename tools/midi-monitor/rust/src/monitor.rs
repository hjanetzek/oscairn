// SPDX-License-Identifier: AGPL-3.0-or-later

use oscairn_audio_host::midi_monitor::{describe, line, Summary};
use oscairn_audio_host::midi_stream::MidiStream;
use std::io::{self, Write};
use std::sync::Mutex;

/// The CLI's message framer. SysEx is reassembled separately from the
/// engine's fixed-size `MidiStream`, whose limit is for real-time audio.
#[derive(Default)]
pub struct MonitorStream {
    stream: MidiStream,
    sysex: Vec<u8>,
}

impl MonitorStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed<F: FnMut(&[u8])>(&mut self, data: &[u8], mut message: F) {
        for &byte in data {
            if !self.sysex.is_empty() {
                if byte >= 0xF8 {
                    // Real-time bytes are standalone messages, even inside SysEx.
                    message(&[byte]);
                    continue;
                }
                if byte == 0xF7 {
                    self.sysex.push(byte);
                    message(&self.sysex);
                    self.sysex.clear();
                    // SysEx cancels running status; do not reuse the old framer state.
                    self.stream = MidiStream::new();
                    continue;
                }
                if byte >= 0x80 {
                    // A new non-realtime status abandons an unterminated SysEx.
                    self.sysex.clear();
                    self.stream = MidiStream::new();
                    if byte == 0xF0 {
                        self.sysex.push(byte);
                    } else {
                        self.stream.feed(&[byte], &mut message);
                    }
                    continue;
                }
                self.sysex.push(byte);
                continue;
            }
            if byte == 0xF0 {
                self.stream = MidiStream::new();
                self.sysex.push(byte);
                continue;
            }
            self.stream.feed(&[byte], &mut message);
        }
    }
}

/// Serializes the monitor's output and summary across midir's input threads.
/// This is a MIDI device thread, not the engine's real-time audio callback.
#[derive(Default)]
pub struct Monitor {
    summary: Mutex<Summary>,
}

impl Monitor {
    pub fn received(&self, port: &str, bytes: &[u8]) {
        let Some(event) = describe(port, bytes) else {
            return;
        };
        let mut summary = self
            .summary
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{}", line(&event));
        let _ = stdout.flush();
        summary.add(&event);
    }

    pub fn table(&self) -> String {
        self.summary
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .table()
    }
}

#[cfg(test)]
mod tests {
    use super::MonitorStream;
    use oscairn_audio_host::midi_stream::MAX_SYSEX;

    #[test]
    fn callback_path_preserves_long_sysex_across_reads() {
        let mut stream = MonitorStream::new();
        // MidiStream.h's fixed real-time limit is not a CLI display limit.
        let mut bytes = vec![0xF0];
        bytes.resize(MAX_SYSEX + 1, 1);
        bytes.push(0xF7);
        let split = MAX_SYSEX / 2;
        let mut messages = Vec::new();
        stream.feed(&bytes[..split], |message| messages.push(message.to_vec()));
        stream.feed(&bytes[split..], |message| messages.push(message.to_vec()));
        assert_eq!(messages.len(), 1, "the long SysEx was dropped");
        assert_eq!(messages[0].len(), MAX_SYSEX + 2);
        assert_eq!(messages[0].last(), Some(&0xF7));

        stream.feed(&[0xB0, 1, 2], |message| messages.push(message.to_vec()));
        assert_eq!(messages.len(), 2, "the stream did not recover after SysEx");
        assert_eq!(messages[1].as_slice(), &[0xB0, 1, 2]);
    }
}
