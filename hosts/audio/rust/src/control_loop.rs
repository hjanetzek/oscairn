// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/ControlLoop.h`: a main-thread wake/tick loop.
//!
//! Wakes coalesce into one callback. The loop waits until the next tick or a wake, runs wake work
//! before tick work, and skips ahead after a stall instead of bursting missed ticks.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A sleep-until-wake or next-tick control loop (`ControlLoop.h`'s `ControlLoop`).
#[derive(Default)]
pub struct ControlLoop {
    woken: Mutex<bool>,
    condition: Condvar,
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl ControlLoop {
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests wake work from any non-audio thread. Multiple requests before the loop runs coalesce.
    pub fn wake(&self) {
        *lock_unpoison(&self.woken) = true;
        self.condition.notify_one();
    }

    /// Runs until `done` returns true. `on_wake` runs once for any number of pending wakes; `on_tick`
    /// runs at most once per iteration, with the same stall recovery as the C++ header.
    pub fn run<D, W, T>(&self, mut done: D, tick: Duration, mut on_wake: W, mut on_tick: T)
    where
        D: FnMut() -> bool,
        W: FnMut(),
        T: FnMut(),
    {
        let mut next = Instant::now().checked_add(tick).unwrap_or_else(Instant::now);
        while !done() {
            let woken = {
                let mut woken = lock_unpoison(&self.woken);
                while !*woken {
                    let now = Instant::now();
                    let Some(remaining) = next.checked_duration_since(now) else {
                        break;
                    };
                    if remaining.is_zero() {
                        break;
                    }
                    let (guard, _) = self.condition.wait_timeout(woken, remaining).unwrap_or_else(|poisoned| poisoned.into_inner());
                    woken = guard;
                }
                std::mem::take(&mut *woken)
            };
            if woken {
                on_wake();
            }
            let now = Instant::now();
            if now >= next {
                on_tick();
                next = next.checked_add(tick).unwrap_or_else(Instant::now);
                let now = Instant::now();
                let behind = now.checked_duration_since(next).unwrap_or(Duration::ZERO);
                let threshold = tick.checked_mul(4).unwrap_or(Duration::MAX);
                if behind > threshold {
                    next = now.checked_add(tick).unwrap_or_else(Instant::now);
                }
            }
        }
    }
}
