// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/Fifo.h`: a first-in first-out ring of slots for one producer and one consumer.
//!
//! `write()` and `read()` give the slots as up to two runs, and take effect when the returned `Scope` is dropped.
//! The counters use release stores and acquire loads; the producer is the only writer of `written` and the
//! consumer the only writer of `read`, so the ring needs no locks and no `unsafe`.

use std::sync::atomic::{AtomicUsize, Ordering};

/// A first-in first-out of `slots` slots for one producer and one consumer (`Fifo.h`'s `Fifo`).
pub struct Fifo {
    size: i32,
    written: AtomicUsize,
    read: AtomicUsize,
}

/// A reservation of up to two runs of slots (`Fifo.h`'s `Fifo::Scope`). Dropping it commits the slots to the
/// producer's or consumer's counter, releasing the memory written through it.
pub struct Scope<'a> {
    pub start_index1: i32,
    pub block_size1: i32,
    pub start_index2: i32,
    pub block_size2: i32,
    pub count: i32,
    fifo: Option<&'a Fifo>,
    writing: bool,
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        let Some(fifo) = self.fifo else { return };
        let counter = if self.writing { &fifo.written } else { &fifo.read };
        // Fifo.h: a relaxed load of this side's own counter (only this side writes it), then a release store.
        // The release publishes the slots' contents to the other side, which reads the counter with Acquire.
        counter.store(counter.load(Ordering::Relaxed).wrapping_add(self.count as usize), Ordering::Release);
    }
}

impl Fifo {
    /// `slots` slots (`Fifo.h`'s constructor). A non-positive size gives an empty ring whose reservations are
    /// always empty, never a division by zero.
    pub fn new(slots: i32) -> Self {
        Fifo { size: slots, written: AtomicUsize::new(0), read: AtomicUsize::new(0) }
    }

    /// The slots ready to read (`Fifo.h`'s `getNumReady`), with acquire loads of both counters.
    pub fn get_num_ready(&self) -> i32 {
        let written = self.written.load(Ordering::Acquire);
        let read = self.read.load(Ordering::Acquire);
        written.wrapping_sub(read) as i32
    }

    /// Up to `n` slots to write, as many as there is room for (`Fifo.h`'s `write`).
    pub fn write(&self, n: i32) -> Scope<'_> {
        let from = self.written.load(Ordering::Relaxed);
        self.take(n, self.size - self.get_num_ready(), from, true)
    }

    /// Up to `n` slots to read, as many as are ready (`Fifo.h`'s `read`).
    pub fn read(&self, n: i32) -> Scope<'_> {
        let from = self.read.load(Ordering::Relaxed);
        self.take(n, self.get_num_ready(), from, false)
    }

    fn take(&self, want: i32, have: i32, from: usize, writing: bool) -> Scope<'_> {
        let empty = || Scope { start_index1: 0, block_size1: 0, start_index2: 0, block_size2: 0, count: 0, fifo: None, writing };
        if self.size <= 0 {
            return empty();
        }
        let n = if want < have { want } else { have };
        if n <= 0 {
            return empty();
        }
        let start = (from % self.size as usize) as i64;
        let block1 = if start + n as i64 <= self.size as i64 { n } else { self.size - start as i32 };
        Scope { start_index1: start as i32, block_size1: block1, start_index2: 0, block_size2: n - block1, count: n, fifo: Some(self), writing }
    }
}

#[cfg(test)]
mod tests {
    use super::Fifo;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[test]
    fn empty_full_and_wrap_around() {
        let fifo = Fifo::new(4);
        assert_eq!(fifo.get_num_ready(), 0);
        {
            let r = fifo.read(1);
            assert_eq!((r.start_index1, r.block_size1, r.start_index2, r.block_size2, r.count), (0, 0, 0, 0, 0));
        }
        {
            let w = fifo.write(3);
            assert_eq!((w.start_index1, w.block_size1, w.start_index2, w.block_size2, w.count), (0, 3, 0, 0, 3));
        }
        assert_eq!(fifo.get_num_ready(), 3);
        {
            // Asking for more than there is room for gives exactly the room.
            let w = fifo.write(5);
            assert_eq!((w.start_index1, w.block_size1, w.start_index2, w.block_size2, w.count), (3, 1, 0, 0, 1));
        }
        assert_eq!(fifo.get_num_ready(), 4);
        assert_eq!(fifo.write(1).count, 0, "full ring reserves nothing");
        {
            // Wrapping past the end: 2 at the end, 2 at the start.
            let r = fifo.read(3);
            assert_eq!((r.start_index1, r.block_size1, r.start_index2, r.block_size2, r.count), (0, 3, 0, 0, 3));
        }
        {
            let w = fifo.write(2);
            assert_eq!((w.start_index1, w.block_size1, w.start_index2, w.block_size2, w.count), (0, 2, 0, 0, 2));
        }
        // Now read from index 3: two at the end, then one at the start.
        {
            let r = fifo.read(3);
            assert_eq!((r.start_index1, r.block_size1, r.start_index2, r.block_size2, r.count), (3, 1, 0, 2, 3));
        }
        assert_eq!(fifo.get_num_ready(), 0);
    }

    #[test]
    fn hostile_sizes_and_counts_do_not_panic() {
        for slots in [-1, 0] {
            let fifo = Fifo::new(slots);
            assert_eq!(fifo.get_num_ready(), 0);
            assert_eq!(fifo.write(1).count, 0);
            assert_eq!(fifo.read(1).count, 0);
            assert_eq!(fifo.write(i32::MAX).count, 0);
            assert_eq!(fifo.write(i32::MIN).count, 0);
        }
        let fifo = Fifo::new(1);
        assert_eq!(fifo.write(0).count, 0);
        assert_eq!(fifo.write(-1).count, 0);
        assert_eq!(fifo.read(-1).count, 0);
        assert_eq!(fifo.write(i32::MAX).count, 1);
        assert_eq!(fifo.write(i32::MAX).count, 0);
        assert_eq!(fifo.read(i32::MAX).count, 1);
        assert_eq!(fifo.read(i32::MAX).count, 0);
    }

    #[test]
    fn moved_scope_commits_once() {
        let fifo = Fifo::new(4);
        let scope = fifo.write(2);
        let moved = scope;
        assert_eq!(fifo.get_num_ready(), 0, "not committed until dropped");
        drop(moved);
        assert_eq!(fifo.get_num_ready(), 2);
    }

    #[test]
    fn spsc_stress_preserves_order_and_data() {
        const SLOTS: usize = 64;
        const COUNT: u32 = 200_000;
        let fifo = Arc::new(Fifo::new(SLOTS as i32));
        let slots: Arc<Vec<AtomicU32>> = Arc::new((0..SLOTS).map(|_| AtomicU32::new(0)).collect());
        let producer_fifo = Arc::clone(&fifo);
        let producer_slots = Arc::clone(&slots);
        let producer = std::thread::spawn(move || {
            let mut next = 0u32;
            while next < COUNT {
                let scope = producer_fifo.write((COUNT - next).min(SLOTS as u32) as i32);
                let runs = [(scope.start_index1, scope.block_size1), (scope.start_index2, scope.block_size2)];
                for (start, len) in runs {
                    for i in 0..len {
                        let slot = (start + i) as usize;
                        // The slot data is written before the scope commits the count with a release store.
                        producer_slots[slot].store(next, Ordering::Relaxed);
                        next += 1;
                    }
                }
            }
        });
        let consumer_fifo = Arc::clone(&fifo);
        let consumer_slots = Arc::clone(&slots);
        let consumer = std::thread::spawn(move || {
            let mut expected = 0u32;
            while expected < COUNT {
                let scope = consumer_fifo.read(SLOTS as i32);
                let runs = [(scope.start_index1, scope.block_size1), (scope.start_index2, scope.block_size2)];
                for (start, len) in runs {
                    for i in 0..len {
                        let slot = (start + i) as usize;
                        // The scope's commit is after these reads: the producer cannot overwrite the slot yet.
                        assert_eq!(consumer_slots[slot].load(Ordering::Relaxed), expected);
                        expected += 1;
                    }
                }
            }
        });
        producer.join().expect("producer");
        consumer.join().expect("consumer");
        assert_eq!(fifo.get_num_ready(), 0);
    }
}
