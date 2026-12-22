// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a Rust host of the engine sets for its audio device's thread and for the workers it starts (hosts/audio/rust).

#[cfg(target_os = "linux")]
use crate::worker::sys;

/// realtime.h's priority::engineAudio: above the workers' and the graph's helpers'.
#[cfg(target_os = "linux")]
const ENGINE_AUDIO: i32 = 80;

/// The engine's audio thread in RFC 0035's priority table. Made off the audio thread (it reads the environment); `join` is
/// for the device's callback.
#[derive(Clone, Copy, Debug, Default)]
pub struct EngineAudio {
    #[cfg(target_os = "linux")]
    cores: Option<u64>,
}

impl EngineAudio {
    pub fn new() -> Self {
        EngineAudio {
            #[cfg(target_os = "linux")]
            cores: sys::audio_cores(sys::ENGINE_AUDIO),
        }
    }

    /// The calling thread at the engine's priority and on its cores (Linux; elsewhere the device's thread is real-time
    /// already). Allocates nothing. The first error's number.
    pub fn join(self) -> Result<(), i32> {
        #[cfg(target_os = "linux")]
        {
            let cores = self.cores.map_or(0, sys::keep_to_cores);
            let priority = sys::set_fifo(ENGINE_AUDIO);
            if let Some(&error) = [cores, priority].iter().find(|&&e| e != 0) {
                return Err(error);
            }
        }
        Ok(())
    }
}

/// setWorkerServiceInterval: each worker serviced at most this often, in milliseconds (0: every tick).
pub fn set_worker_service_interval(ms: i64) {
    crate::worker_host::SERVICE_INTERVAL.store(ms, std::sync::atomic::Ordering::Relaxed);
}
