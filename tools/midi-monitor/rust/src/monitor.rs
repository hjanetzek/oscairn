// SPDX-License-Identifier: AGPL-3.0-or-later

use oscairn_audio_host::midi_monitor::{describe, line, Summary};
use oscairn_audio_host::midi_stream::MidiStream;
use std::io::{self, Write};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Device data is hostile: a SysEx longer than this is dropped, as `MidiStream` drops one past its limit.
pub const MAX_MONITOR_SYSEX: usize = 1 << 20;

/// The CLI's message framer. SysEx is reassembled separately from the
/// engine's fixed-size `MidiStream`, whose limit is for real-time audio.
#[derive(Default)]
pub struct MonitorStream {
    stream: MidiStream,
    sysex: Vec<u8>,
    overflow: bool,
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
                    if !self.overflow {
                        self.sysex.push(byte);
                        message(&self.sysex);
                    }
                    self.sysex.clear();
                    self.overflow = false;
                    // SysEx cancels running status; do not reuse the old framer state.
                    self.stream = MidiStream::new();
                    continue;
                }
                if byte >= 0x80 {
                    // A new non-realtime status abandons an unterminated SysEx.
                    self.sysex.clear();
                    self.overflow = false;
                    self.stream = MidiStream::new();
                    if byte == 0xF0 {
                        self.sysex.push(byte);
                    } else {
                        self.stream.feed(&[byte], &mut message);
                    }
                    continue;
                }
                // Keep one byte under the limit for the closing F7.
                if self.sysex.len() + 1 < MAX_MONITOR_SYSEX {
                    self.sysex.push(byte);
                } else {
                    self.overflow = true;
                }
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

#[derive(Default)]
struct State {
    summary: Summary,
    closing: bool,
    active: usize,
}

/// Serializes the monitor's output and summary across midir's input threads.
/// This is a MIDI device thread, not the engine's real-time audio callback.
#[derive(Default)]
pub struct Monitor {
    state: Mutex<State>,
    drained: Condvar,
}

struct CallbackGuard<'a> {
    monitor: &'a Monitor,
}

impl Drop for CallbackGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.monitor.lock_state();
        state.active -= 1;
        if state.active == 0 {
            self.monitor.drained.notify_all();
        }
    }
}

impl Monitor {
    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn enter(&self) -> Option<CallbackGuard<'_>> {
        let mut state = self.lock_state();
        if state.closing {
            return None;
        }
        state.active += 1;
        Some(CallbackGuard { monitor: self })
    }

    pub fn received(&self, port: &str, bytes: &[u8]) {
        let Some(_guard) = self.enter() else {
            return;
        };
        let Some(event) = describe(port, bytes) else {
            return;
        };
        let mut state = self.lock_state();
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{}", line(&event));
        let _ = stdout.flush();
        state.summary.add(&event);
    }

    pub fn table(&self) -> String {
        let mut state = self.lock_state();
        state.closing = true;
        while state.active != 0 {
            state = self
                .drained
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        state.summary.table()
    }
}

#[cfg(test)]
mod tests {
    use super::{Monitor, MonitorStream, MAX_MONITOR_SYSEX};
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

    #[test]
    fn sysex_past_the_limit_is_dropped_and_the_stream_recovers() {
        let mut stream = MonitorStream::new();
        let mut messages = Vec::new();
        let mut bytes = vec![0xF0];
        bytes.resize(MAX_MONITOR_SYSEX - 1, 1);
        bytes.push(0xF7);
        stream.feed(&bytes, |message| messages.push(message.len()));
        assert_eq!(messages, [MAX_MONITOR_SYSEX], "a SysEx at the limit is kept");
        bytes.insert(1, 1);
        stream.feed(&bytes, |message| messages.push(message.len()));
        assert_eq!(messages.len(), 1, "a SysEx past the limit was kept");
        stream.feed(&[0xB0, 1, 2], |message| messages.push(message.len()));
        assert_eq!(messages, [MAX_MONITOR_SYSEX, 3]);
    }

    #[test]
    fn table_waits_for_an_entered_callback() {
        let monitor = std::sync::Arc::new(Monitor::default());
        let callback_monitor = std::sync::Arc::clone(&monitor);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let callback = std::thread::spawn(move || {
            let _guard = callback_monitor
                .enter()
                .expect("callback entered after closing");
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();

        let table_monitor = std::sync::Arc::clone(&monitor);
        let (table_tx, table_rx) = std::sync::mpsc::channel();
        let table = std::thread::spawn(move || {
            let _ = table_tx.send(table_monitor.table());
        });
        let early = table_rx.recv_timeout(std::time::Duration::from_millis(50));
        let early_returned = early.is_ok();
        release_tx.send(()).unwrap();
        let shown = if early_returned {
            early
        } else {
            table_rx.recv_timeout(std::time::Duration::from_secs(1))
        };
        callback.join().unwrap();
        table.join().unwrap();
        assert!(
            !early_returned,
            "table returned before the callback finished"
        );
        assert!(
            shown.is_ok(),
            "table did not return after the callback finished"
        );

        assert!(
            monitor.lock_state().closing,
            "table did not enter closing state"
        );
        monitor.received("p", &[0xB0, 1, 2]);
        let after = monitor.table();
        assert!(
            !after.contains("cc"),
            "a post-close callback was accepted: {after}"
        );
    }
}
