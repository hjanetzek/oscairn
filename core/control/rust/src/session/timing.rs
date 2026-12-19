// SPDX-License-Identifier: AGPL-3.0-or-later
//! `core/plugin-host/include/oscairn/timing.h`: lock-free histograms and block windows.
//! The audio thread is the only writer; control-thread reads and resets use atomics.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::*};
use std::sync::Arc;
use std::time::Instant;

pub const WARMUP_BLOCKS: u32 = 512; // timing.h:55-57
pub const BUCKETS: usize = 14; // timing.h:22

#[derive(Clone, Default)]
pub struct Histogram {
    pub counts: [u64; BUCKETS],
    pub max_ns: i64,
    pub max_at: i64,
    pub max_cpu_ns: i64,
}

impl Histogram {
    pub fn count(&self) -> u64 {
        self.counts.iter().sum()
    }

    fn bucket(ns: i64) -> usize {
        let value = if ns <= 0 { 0 } else { (ns as u64) / 16_000 };
        let width = if value == 0 { 0 } else { u64::BITS - value.leading_zeros() };
        (width as usize).min(BUCKETS - 1)
    }
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub steady: Histogram,
    pub startup: Histogram,
    pub seconds: f64,
}

#[derive(Default)]
pub struct Instance {
    pub plugin: String,
    pub memory: u64,
    pub in_use: bool,
    pub idle: f64,
    pub nodes: Vec<String>,
    pub parts: Vec<String>,
    pub worker: String,
}

#[derive(Clone, Default)]
pub struct CallbackMax {
    pub read: f64,
    pub publish: f64,
    pub after: f64,
}

#[derive(Clone, Default)]
pub struct Open {
    pub name: String,
    pub reused: u64,
    pub loaded: u64,
    pub kept: u64,
    pub total: f64,
    pub read: f64,
    pub load: f64,
    pub restore: f64,
    pub reset: f64,
    pub save: f64,
    pub beside: f64,
    pub publish: f64,
    pub callback_max: CallbackMax,
}

#[derive(Default)]
pub struct TimingReport {
    pub callback: Snapshot,
    pub lateness: Snapshot,
    pub instances: Vec<Instance>,
    pub open: Open,
}

struct Live {
    counts: [AtomicU64; BUCKETS],
    max_ns: AtomicI64,
    max_at: AtomicI64,
    max_cpu_ns: AtomicI64,
}

impl Live {
    fn new() -> Self {
        Self {
            counts: std::array::from_fn(|_| AtomicU64::new(0)),
            max_ns: AtomicI64::new(0),
            max_at: AtomicI64::new(0),
            max_cpu_ns: AtomicI64::new(0),
        }
    }

    fn add(&self, ns: i64, at: i64, cpu_ns: i64) {
        let at_bucket = Histogram::bucket(ns);
        let count = self.counts[at_bucket].load(Relaxed);
        self.counts[at_bucket].store(count + 1, Relaxed);
        if ns > self.max_ns.load(Relaxed) {
            self.max_ns.store(ns, Relaxed);
            self.max_at.store(at, Relaxed);
            self.max_cpu_ns.store(cpu_ns, Relaxed);
        }
    }

    fn clear(&self) {
        for count in &self.counts {
            count.store(0, Relaxed);
        }
        self.max_ns.store(0, Relaxed);
        self.max_at.store(0, Relaxed);
        self.max_cpu_ns.store(0, Relaxed);
    }

    fn read(&self) -> Histogram {
        Histogram {
            counts: self.counts.each_ref().map(|count| count.load(Relaxed)),
            max_ns: self.max_ns.load(Relaxed),
            max_at: self.max_at.load(Relaxed),
            max_cpu_ns: self.max_cpu_ns.load(Relaxed),
        }
    }
}

pub struct BlockTiming {
    steady: Live,
    startup: Live,
    resets: AtomicU32,
    reset_done: AtomicU32,
    warmups: AtomicU32,
    last: AtomicI64,
    warmup_seen: AtomicU32,
    warmup_left: AtomicU32,
    origin: AtomicI64,
    started: AtomicBool,
}

impl Default for BlockTiming {
    fn default() -> Self {
        Self {
            steady: Live::new(),
            startup: Live::new(),
            resets: AtomicU32::new(0),
            reset_done: AtomicU32::new(0),
            warmups: AtomicU32::new(0),
            last: AtomicI64::new(0),
            warmup_seen: AtomicU32::new(0),
            warmup_left: AtomicU32::new(WARMUP_BLOCKS),
            origin: AtomicI64::new(0),
            started: AtomicBool::new(false),
        }
    }
}

impl BlockTiming {
    pub fn record(&self, ns: i64, at: i64, cpu_ns: i64) {
        let resets = self.resets.load(Acquire);
        if resets != self.reset_done.load(Relaxed) {
            self.steady.clear();
            self.startup.clear();
            self.origin.store(at, Relaxed);
            self.started.store(true, Relaxed);
            self.reset_done.store(resets, Release);
        }
        let warmups = self.warmups.load(Relaxed);
        if warmups != self.warmup_seen.load(Relaxed) {
            self.warmup_seen.store(warmups, Relaxed);
            self.warmup_left.store(WARMUP_BLOCKS, Relaxed);
        }
        if !self.started.load(Relaxed) {
            self.origin.store(at, Relaxed);
            self.started.store(true, Relaxed);
        }
        let origin = self.origin.load(Relaxed);
        let left = self.warmup_left.load(Relaxed);
        if left != 0 {
            self.warmup_left.store(left - 1, Relaxed);
            self.startup.add(ns, at - origin, cpu_ns);
        } else {
            self.steady.add(ns, at - origin, cpu_ns);
        }
        self.last.store(at - origin, Relaxed);
    }

    pub fn read(&self) -> Snapshot {
        if self.resets.load(Acquire) != self.reset_done.load(Acquire) {
            return Snapshot::default();
        }
        Snapshot {
            steady: self.steady.read(),
            startup: self.startup.read(),
            seconds: self.last.load(Relaxed) as f64 / 1e9,
        }
    }

    pub fn reset(&self) {
        self.resets.fetch_add(1, Release);
    }

    pub fn warm_up(&self) {
        self.warmups.fetch_add(1, Relaxed);
    }
}

pub struct TimingShared {
    pub callback: BlockTiming,
    pub lateness: BlockTiming,
    last_start: AtomicI64,
    audio_started: AtomicBool,
    open_phase: AtomicU32,
    phase_max_ns: [AtomicI64; 3],
    after_blocks: AtomicU32,
}

impl Default for TimingShared {
    fn default() -> Self {
        Self {
            callback: BlockTiming::default(),
            lateness: BlockTiming::default(),
            last_start: AtomicI64::new(0),
            audio_started: AtomicBool::new(false),
            open_phase: AtomicU32::new(0),
            phase_max_ns: std::array::from_fn(|_| AtomicI64::new(0)),
            after_blocks: AtomicU32::new(0),
        }
    }
}

/// A load's callback-phase guard (session.cpp:682-695): a failed read stops at phase 1.
pub struct OpenPhase {
    shared: Arc<TimingShared>,
}

impl Drop for OpenPhase {
    fn drop(&mut self) {
        let _ = self.shared.open_phase.compare_exchange(1, 0, AcqRel, Relaxed);
    }
}

impl TimingShared {
    pub fn audio_started(&self) {
        self.audio_started.store(true, Release);
        self.callback.warm_up();
        self.lateness.warm_up();
    }

    /// Session::openPerformance's phase 1, resetting the three maxima (performance.cpp:1133-1138).
    pub fn begin_open(self: &Arc<Self>) -> OpenPhase {
        self.open_phase.store(1, Release);
        for most in &self.phase_max_ns {
            most.store(0, Relaxed);
        }
        OpenPhase { shared: self.clone() }
    }

    pub fn open_publishing(&self) {
        self.open_phase.store(2, Release);
    }

    pub fn open_published(&self) {
        self.open_phase.store(3, Release);
    }

    /// session.cpp:677-678: the last load's longest callback in each phase, in microseconds.
    pub fn open_callback_max(&self) -> CallbackMax {
        CallbackMax {
            read: self.phase_max_ns[0].load(Relaxed) as f64 / 1e3,
            publish: self.phase_max_ns[1].load(Relaxed) as f64 / 1e3,
            after: self.phase_max_ns[2].load(Relaxed) as f64 / 1e3,
        }
    }

    pub fn block_times(&self, start: i64, end: i64, period: i64) {
        let ns = end - start;
        self.callback.record(ns, start, 0);
        let phase = self.open_phase.load(Acquire);
        if (1..=3).contains(&phase) {
            let most = &self.phase_max_ns[(phase - 1) as usize];
            if ns > most.load(Relaxed) {
                most.store(ns, Relaxed);
            }
            if phase == 3 {
                if self.after_blocks.fetch_add(1, Relaxed) + 1 >= WARMUP_BLOCKS {
                    let _ = self.open_phase.compare_exchange(3, 0, AcqRel, Relaxed);
                }
            } else {
                self.after_blocks.store(0, Relaxed);
            }
        }
        if self.audio_started.swap(false, Acquire) {
            self.last_start.store(0, Relaxed);
        }
        let previous = self.last_start.load(Relaxed);
        if previous != 0 {
            self.lateness.record(start - (previous + period), start, 0);
        }
        self.last_start.store(start, Relaxed);
    }

    pub fn read(&self, reset: bool) -> (Snapshot, Snapshot) {
        let callback = self.callback.read();
        let lateness = self.lateness.read();
        if reset {
            self.callback.reset();
            self.lateness.reset();
        }
        (callback, lateness)
    }
}

pub fn now() -> i64 {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    i64::try_from(START.elapsed().as_nanos()).unwrap_or(i64::MAX) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_and_reset_match_the_cpp() {
        assert_eq!(Histogram::bucket(-5), 0);
        assert_eq!(Histogram::bucket(15_999), 0);
        assert_eq!(Histogram::bucket(16_000), 1);
        assert_eq!(Histogram::bucket(31_999), 1);
        assert_eq!(Histogram::bucket(32_000), 2);
        assert_eq!(Histogram::bucket(65_536_000), 13);
        let timing = BlockTiming::default();
        timing.record(300_000, 1_000, 0);
        assert_eq!(timing.read().startup.count(), 1);
        timing.reset();
        assert_eq!(timing.read().startup.count(), 0);
        timing.record(50_000, 2_000, 0);
        assert_eq!(timing.read().startup.count(), 1);
    }

    #[test]
    fn open_phase_tracks_callback_maxima() {
        let shared = Arc::new(TimingShared::default());
        {
            let _phase = shared.begin_open();
            shared.block_times(0, 100, 10);
            shared.open_publishing();
            shared.block_times(100, 220, 10);
            shared.open_published();
            shared.block_times(220, 320, 10);
        }
        let max = shared.open_callback_max();
        assert_eq!((max.read, max.publish, max.after), (100.0 / 1e3, 120.0 / 1e3, 100.0 / 1e3));
        for i in 0..WARMUP_BLOCKS {
            shared.block_times(320 + i as i64 * 100, 420 + i as i64 * 100, 100);
        }
        assert_eq!(shared.open_phase.load(Relaxed), 0, "the after phase ends after the C++ warm-up window");
    }

    // performance.cpp:1133-1138 resets only phaseMaxNs_; session.cpp:689 carries afterBlocks_ across opens.
    #[test]
    fn begin_open_keeps_the_after_block_window() {
        let shared = Arc::new(TimingShared::default());
        {
            let _phase = shared.begin_open();
            shared.open_publishing();
            shared.open_published();
            for i in 0..(WARMUP_BLOCKS - 1) {
                let at = i as i64 * 100;
                shared.block_times(at, at + 100, 100);
            }
        }
        assert_eq!(shared.after_blocks.load(Relaxed), WARMUP_BLOCKS - 1);
        assert_eq!(shared.open_phase.load(Relaxed), 3);
        {
            let _phase = shared.begin_open();
            shared.open_publishing();
            shared.open_published();
            shared.block_times(100_000, 100_100, 100);
        }
        assert_eq!(shared.open_phase.load(Relaxed), 0, "the stale afterBlocks_ count ends this window");
    }

}
