// SPDX-License-Identifier: AGPL-3.0-or-later

use oscairn_audio_host::midi_monitor::{describe, line, Summary};
use std::io::{self, Write};
use std::sync::Mutex;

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
