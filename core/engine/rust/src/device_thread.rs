// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a Rust host of the engine sets for its audio device's thread and for the workers it starts (hosts/audio/rust).

#[cfg(any(target_os = "linux", windows))]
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

    /// The calling thread at the engine's priority and on its cores (Linux), in MMCSS's Pro Audio task (Windows, where cpal's
    /// WASAPI thread is not raised without its `realtime` feature); on macOS the device's thread is real-time already.
    /// Allocates nothing. The first error's number.
    pub fn join(self) -> Result<(), i32> {
        #[cfg(windows)]
        if !sys::make_realtime(0.0, -1) {
            return Err(sys::last_error());
        }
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn the_engine_s_audio_thread_joins_mmcss_once() {
        std::thread::spawn(|| {
            assert!(sys::realtime_task().is_null());
            EngineAudio::new().join().expect("the thread joins Pro Audio");
            let task = sys::realtime_task();
            assert!(!task.is_null(), "the audio thread is in an MMCSS task");
            EngineAudio::new().join().expect("a second stream on the same thread");
            assert_eq!(sys::realtime_task(), task, "joined once");
            // SAFETY: the thread's own task, which Windows lets go only if it is registered.
            assert!(unsafe { sys::AvRevertMmThreadCharacteristics(task) } != 0, "Windows has the thread in the task");
        })
        .join()
        .unwrap();
    }
}
