// SPDX-License-Identifier: AGPL-3.0-or-later
//! Subnormal numbers flushed to zero on the thread that renders a block (#852): some processors compute them many times
//! slower, so a tail would cost more as it goes quiet, and plugins assume the host sets it. On every architecture that has
//! it, so a tail ends in the same zeros on each. Taken by the graph's block and by a worker's.

use std::arch::asm;
use std::marker::PhantomData;

/// AArch64's FPCR.FZ; x86-64's MXCSR flush-to-zero and denormals-are-zero.
#[cfg(target_arch = "aarch64")]
const FLUSH: u64 = 1 << 24;
#[cfg(target_arch = "x86_64")]
const FLUSH: u32 = 1 << 15 | 1 << 6;

/// Flushes until dropped, on this thread; then its setting is as it was, for a DAW whose thread this is.
pub struct Flush {
    #[cfg(target_arch = "aarch64")]
    before: u64,
    #[cfg(target_arch = "x86_64")]
    before: u32,
    _this_thread: PhantomData<*const ()>,
}

impl Flush {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Flush {
        let before = read();
        write(before | FLUSH);
        Flush { before, _this_thread: PhantomData }
    }
}
impl Drop for Flush {
    fn drop(&mut self) {
        write(self.before);
    }
}

// No `nomem`: memory is not read or written across these, so the block's arithmetic stays between them.
#[cfg(target_arch = "aarch64")]
fn read() -> u64 {
    let v;
    // SAFETY: reads this thread's floating-point control register.
    unsafe { asm!("mrs {}, fpcr", out(reg) v, options(nostack, preserves_flags)) };
    v
}
#[cfg(target_arch = "aarch64")]
fn write(v: u64) {
    // SAFETY: what read() gave, but for the flush bit: rounding and traps are as they were.
    unsafe { asm!("msr fpcr, {}", in(reg) v, options(nostack, preserves_flags)) };
}
#[cfg(target_arch = "x86_64")]
fn read() -> u32 {
    let mut v = 0u32;
    // SAFETY: stores this thread's MXCSR in v.
    unsafe { asm!("stmxcsr [{}]", in(reg) &raw mut v, options(nostack, preserves_flags)) };
    v
}
#[cfg(target_arch = "x86_64")]
fn write(v: u32) {
    // SAFETY: what read() gave, but for the flush bits: rounding and traps are as they were.
    unsafe { asm!("ldmxcsr [{}]", in(reg) &raw const v, options(nostack)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;

    /// The guard sets the flush bit and puts it back.
    #[test]
    fn sets_and_restores() {
        let before = read();
        assert_eq!(before & FLUSH, 0, "the test thread starts without flush");
        {
            let _g = Flush::new();
            assert_ne!(read() & FLUSH, 0, "the guard sets the flush bit");
        }
        assert_eq!(read() & FLUSH, 0, "the guard restores the previous setting");
    }

    /// Under the guard, a subnormal multiply yields zero; without it, it stays subnormal.
    #[test]
    fn subnormals_become_zero_under_flush() {
        let tiny = || black_box(f32::MIN_POSITIVE) * black_box(0.5);
        assert!(tiny() > 0.0, "without flush, the product is subnormal");
        {
            let _g = Flush::new();
            assert_eq!(tiny(), 0.0, "with flush, it is zero");
        }
        assert!(tiny() > 0.0, "restored: subnormal again");
    }

    /// Measure the cost of subnormal tails: one-pole, biquad, comb and gain, with and without FTZ (#852).
    /// Run with `cargo test -p oscairn-engine-core flush::tests::subnormal_tail_cost -- --nocapture`.
    #[test]
    fn subnormal_tail_cost() {
        const SAMPLES: usize = 48000 * 5;
        const RUNS: usize = 7;

        fn one_pole(n: usize) -> f32 {
            let mut y = black_box(f32::MIN_POSITIVE);
            for _ in 0..n {
                y = black_box(y) * black_box(0.9999f32);
            }
            y
        }

        fn biquad_f32(n: usize) -> f32 {
            let (b0, a1, a2) = (0.0001f32, -1.98, 0.9801);
            let (mut w1, mut w2) = (f32::MIN_POSITIVE, f32::MIN_POSITIVE * 0.5);
            let mut out = 0f32;
            for _ in 0..n {
                let w0 = black_box(0.0f32) - black_box(a1) * black_box(w1) - black_box(a2) * black_box(w2);
                out = black_box(b0) * (w0 + 2.0 * black_box(w1) + black_box(w2));
                w2 = w1;
                w1 = w0;
            }
            out
        }

        fn biquad_f64(n: usize) -> f64 {
            let (b0, a1, a2) = (0.0001f64, -1.98, 0.9801);
            let (mut w1, mut w2) = (f64::MIN_POSITIVE, f64::MIN_POSITIVE * 0.5);
            let mut out = 0f64;
            for _ in 0..n {
                let w0 = black_box(0.0f64) - black_box(a1) * black_box(w1) - black_box(a2) * black_box(w2);
                out = black_box(b0) * (w0 + 2.0 * black_box(w1) + black_box(w2));
                w2 = w1;
                w1 = w0;
            }
            out
        }

        fn comb(n: usize) -> f32 {
            const DELAY: usize = 1024;
            let mut buf = [0f32; DELAY];
            buf[0] = f32::MIN_POSITIVE;
            let (mut read, mut write_pos) = (0usize, 1usize);
            let feedback = 0.95f32;
            for _ in 0..n {
                let delayed = black_box(buf[read % DELAY]);
                buf[write_pos % DELAY] = delayed * black_box(feedback);
                read += 1;
                write_pos += 1;
            }
            buf[read % DELAY]
        }

        fn gain_tail(n: usize) -> f32 {
            let mut y = black_box(f32::MIN_POSITIVE);
            for _ in 0..n {
                y = black_box(y) * black_box(0.99f32);
            }
            y
        }

        type Workload = (&'static str, fn(usize) -> f64);
        let workloads: &[Workload] = &[
            ("one-pole f32", |n| one_pole(n) as f64),
            ("biquad f32", |n| biquad_f32(n) as f64),
            ("biquad f64", biquad_f64),
            ("comb f32", |n| comb(n) as f64),
            ("gain f32", |n| gain_tail(n) as f64),
        ];

        let time = |f: fn(usize) -> f64| -> f64 {
            let mut best = f64::MAX;
            for _ in 0..RUNS {
                let start = std::time::Instant::now();
                black_box(f(SAMPLES));
                let ns = start.elapsed().as_nanos() as f64;
                best = best.min(ns / SAMPLES as f64);
            }
            best
        };

        println!();
        println!("Subnormal tail cost: {SAMPLES} samples, best of {RUNS} runs");
        #[cfg(target_arch = "aarch64")]
        println!("Architecture: aarch64 (FPCR.FZ)");
        #[cfg(target_arch = "x86_64")]
        println!("Architecture: x86_64 (MXCSR FTZ+DAZ)");
        println!("{:<14} {:>10} {:>10} {:>7}", "workload", "normal ns", "FTZ ns", "ratio");
        println!("{}", "-".repeat(45));

        for &(name, f) in workloads {
            let normal = time(f);
            let ftz = {
                let _g = Flush::new();
                time(f)
            };
            let ratio = normal / ftz;
            println!("{:<14} {:>10.2} {:>10.2} {:>7.2}x", name, normal, ftz, ratio);
        }
    }
}
