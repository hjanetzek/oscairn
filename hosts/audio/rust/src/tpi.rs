// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC jack (draft), parameter modulation from the host: the reader of a TPI area ("timed parameter input", zynthian's
//! `zynlibs/zyntpi/tpi.h` and clapjack's `src/tpi.h`, layout version 1), as jalv and clapjack read it in their process
//! callback. One shared memory area of the engine's, a header and four single-writer rings of 32-byte records (SET a
//! value at a time, RAMP to a value over a duration, MOD an offset around the value, RELEASE); the engine is the one
//! reader. The area comes from outside (a descriptor zynthian made): hostile. Its header is checked once and the rings'
//! places kept as read then; a writer can only make records wrong, never make this read outside the area.

use std::sync::atomic::Ordering::*;
use std::sync::atomic::{AtomicU32, AtomicU64};

pub const TPI_MAGIC: u32 = 0x3149_5054; // "TPI1"
pub const TPI_VERSION: u32 = 1;
pub const TPI_WRITERS: usize = 4;
const ALIGN: usize = 64;

pub const TPI_SET: u16 = 1;
pub const TPI_RAMP: u16 = 2;
pub const TPI_RELEASE: u16 = 3;
pub const TPI_MOD: u16 = 4;
pub const TPI_ASAP: u16 = 1;
pub const TPI_FRAMES: u16 = 2;
pub const TPI_LOG: u16 = 4;

/// One record, as tpi.h's `tpi_event`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TpiEvent {
    pub t_us: u64,
    pub t_frames: u32,
    pub kind: u16,
    pub flags: u16,
    pub target: u32,
    pub value: f32,
    pub dur_us: u32,
    pub tag: u32,
}

/// One ring's shared counters, as tpi.h's `tpi_ring`.
#[repr(C)]
pub struct TpiRing {
    pub claimed: AtomicU32,
    pub write_idx: AtomicU32,
    pub read_idx: AtomicU32,
    pub dropped: AtomicU32,
    pub late: AtomicU32,
    pub applied: AtomicU32,
    pub capacity: u32,
    pub offset: u32,
    reserved: [u8; ALIGN - 32],
}

/// The area's header, as tpi.h's `tpi_header`.
#[repr(C)]
pub struct TpiHeader {
    pub magic: u32,
    pub version: u32,
    pub header_size: u32,
    pub record_size: u32,
    pub total_size: u32,
    pub n_targets: AtomicU32,
    pub reader_alive: AtomicU32,
    pub reader_pid: AtomicU32,
    reserved: [u8; ALIGN - 32],
    pub rings: [TpiRing; TPI_WRITERS],
}

const _: () = assert!(std::mem::size_of::<TpiEvent>() == 32);
const _: () = assert!(std::mem::size_of::<TpiRing>() == ALIGN);
const _: () = assert!(std::mem::size_of::<TpiHeader>() == ALIGN * (1 + TPI_WRITERS));

/// A cycle, for mapping a record's time to its frame (tpi.h's `tpi_cycle`).
#[derive(Clone, Copy, Debug)]
pub struct Cycle {
    /// The frame time of the cycle's first frame (JACK's), for records stamped in frames.
    pub f0: u32,
    pub frames: u32,
    /// CLOCK_MONOTONIC µs of its first frame.
    pub t0_us: i64,
    pub rate: f64,
}

/// The frame of the cycle a record is due at, from its first frame (tpi.h's `tpi_cycle_frame`): negative is late (or
/// as soon as possible: 0), `frames` or more a later cycle.
pub fn cycle_frame(e: &TpiEvent, c: &Cycle) -> i64 {
    if e.flags & TPI_ASAP != 0 {
        return 0;
    }
    if e.flags & TPI_FRAMES != 0 {
        return i64::from(e.t_frames.wrapping_sub(c.f0) as i32);
    }
    let f = (e.t_us as i64).wrapping_sub(c.t0_us) as f64 * c.rate / 1e6;
    if !f.is_finite() || f.abs() > 4e18 {
        return if f > 0.0 { i64::MAX / 2 } else { i64::MIN / 2 };
    }
    f.round() as i64
}

/// A ring as checked when the area was attached: its counters and records, which the writers cannot move.
struct View {
    ring: *const TpiRing,
    records: *const TpiEvent,
    mask: u32,
}

/// A TPI area mapped, checked and read. Its memory stays mapped while this lives.
pub struct Area {
    base: *mut u8,
    size: usize,
    views: [View; TPI_WRITERS],
}

// SAFETY: the area is shared memory read through atomics and plain copies of records (whose contents may be anything:
// each field is checked where used); the pointers are into a mapping this owns until it drops.
unsafe impl Send for Area {}
// SAFETY: as above; only the one reader (the audio thread) calls `read`, the others only read counters.
unsafe impl Sync for Area {}

impl Area {
    /// The area of descriptor `fd` (its whole size), mapped and checked as tpi.h's `tpi_check` checks it; `targets`
    /// told to the writers (`n_targets`) and this process as the reader.
    #[cfg(unix)]
    pub fn attach(fd: i32, targets: u32) -> Result<Area, String> {
        // SAFETY: fstat writes into the zeroed struct given; fd is the caller's, checked by fstat's answer.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        if unsafe { libc::fstat(fd, &mut st) } != 0 {
            return Err(format!("the automation descriptor {fd}: {}", std::io::Error::last_os_error()));
        }
        let size = usize::try_from(st.st_size).map_err(|_| "the automation area's size")?;
        if size < std::mem::size_of::<TpiHeader>() || size > u32::MAX as usize {
            return Err(format!("the automation area is {size} bytes: not a TPI area"));
        }
        // SAFETY: a shared read-write mapping of the descriptor's size; checked for MAP_FAILED below.
        let base = unsafe { libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0) };
        if base == libc::MAP_FAILED {
            return Err(format!("the automation area does not map: {}", std::io::Error::last_os_error()));
        }
        let base = base.cast::<u8>();
        // SAFETY: the mapping is at least a header's size, page-aligned, so the header's alignment holds.
        let header = unsafe { &*base.cast::<TpiHeader>() };
        let fail = |why: &str| {
            // SAFETY: the mapping made above, not used after.
            unsafe { libc::munmap(base.cast(), size) };
            Err(format!("not a TPI area: {why}"))
        };
        if header.magic != TPI_MAGIC || header.version != TPI_VERSION {
            return fail("its magic or version");
        }
        if header.header_size as usize != std::mem::size_of::<TpiHeader>() || header.record_size as usize != std::mem::size_of::<TpiEvent>() || header.total_size as usize > size {
            return fail("its sizes");
        }
        let mut views: [View; TPI_WRITERS] = std::array::from_fn(|_| View { ring: std::ptr::null(), records: std::ptr::null(), mask: 0 });
        for (i, view) in views.iter_mut().enumerate() {
            let ring = &header.rings[i];
            let (capacity, offset) = (ring.capacity, ring.offset as usize);
            let end = offset as u64 + u64::from(capacity) * std::mem::size_of::<TpiEvent>() as u64;
            if capacity == 0 || !capacity.is_power_of_two() || offset % 8 != 0 || offset < std::mem::size_of::<TpiHeader>() || end > u64::from(header.total_size) {
                return fail("a ring outside the area");
            }
            // SAFETY: offset and offset + capacity records lie inside the mapping (checked just above).
            let records = unsafe { base.add(offset) }.cast::<TpiEvent>();
            *view = View { ring: std::ptr::from_ref(ring), records, mask: capacity - 1 };
        }
        header.n_targets.store(targets, Release);
        header.reader_pid.store(std::process::id(), Release);
        Ok(Area { base, size, views })
    }

    fn header(&self) -> &TpiHeader {
        // SAFETY: checked at attach, mapped while this lives.
        unsafe { &*self.base.cast::<TpiHeader>() }
    }

    fn ring(&self, i: usize) -> &TpiRing {
        // SAFETY: a pointer into the header checked at attach.
        unsafe { &*self.views[i].ring }
    }

    /// The oldest unread record of ring `i`, copied: none when empty, or when the write index is one no writer could
    /// have written.
    fn peek(&self, i: usize) -> Option<TpiEvent> {
        let ring = self.ring(i);
        let (r, w) = (ring.read_idx.load(Relaxed), ring.write_idx.load(Acquire));
        let v = &self.views[i];
        if w == r || w.wrapping_sub(r) > v.mask + 1 {
            return None;
        }
        // SAFETY: index masked to the ring's capacity, inside the mapping; a volatile copy, as the writer owns the
        // slot only before it moved write_idx past it (Acquire above).
        Some(unsafe { std::ptr::read_volatile(v.records.add((r & v.mask) as usize)) })
    }

    fn pop(&self, i: usize) {
        let ring = self.ring(i);
        ring.read_idx.store(ring.read_idx.load(Relaxed).wrapping_add(1), Release);
    }

    /// One cycle's reading, on the audio thread: the records due in it, merged across the rings by time (ties: the
    /// lower ring), each with its frame (a late one at 0, counted), at most `limit` (the rest wait for the next cycle);
    /// `reader_alive` counted up. Allocates nothing.
    pub fn read(&self, cycle: &Cycle, limit: usize, mut each: impl FnMut(&TpiEvent, u32)) {
        self.header().reader_alive.fetch_add(1, Relaxed);
        for _ in 0..limit {
            let mut best: Option<(usize, i64, TpiEvent)> = None;
            for i in 0..TPI_WRITERS {
                if let Some(e) = self.peek(i) {
                    let f = cycle_frame(&e, cycle);
                    if f < i64::from(cycle.frames) && best.as_ref().is_none_or(|(_, bf, _)| f < *bf) {
                        best = Some((i, f, e));
                    }
                }
            }
            let Some((i, f, e)) = best else { return };
            self.pop(i);
            let ring = self.ring(i);
            if f < 0 && e.flags & TPI_ASAP == 0 {
                ring.late.fetch_add(1, Relaxed);
            }
            ring.applied.fetch_add(1, Relaxed);
            each(&e, f.max(0) as u32);
        }
    }

    /// The rings' counters, for `session.status`: dropped (by writers), late and applied (here).
    pub fn counts(&self) -> (u64, u64, u64) {
        (0..TPI_WRITERS).fold((0, 0, 0), |(d, l, a), i| {
            let r = self.ring(i);
            (d + u64::from(r.dropped.load(Relaxed)), l + u64::from(r.late.load(Relaxed)), a + u64::from(r.applied.load(Relaxed)))
        })
    }
}

impl Drop for Area {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: the mapping attach made, not used after.
        unsafe {
            libc::munmap(self.base.cast(), self.size);
        }
    }
}

/// CLOCK_MONOTONIC now, µs: the TPI's clock (Python's `monotonic()` in zynthian).
#[cfg(unix)]
pub fn monotonic_us() -> i64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: writes the struct given; CLOCK_MONOTONIC always exists.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec * 1_000_000 + t.tv_nsec / 1000
}

/// The reader's frame-time source for records stamped in frames: the backend's frame time of a cycle's first frame
/// (JACK's), when it has one; with none, records stamped in frames are due as their microseconds say.
#[derive(Default)]
pub struct CycleClock {
    /// The frame time of the next block's first frame, and its CLOCK_MONOTONIC µs, as the backend set them; 0: none.
    f0: AtomicU64,
    t0_us: AtomicU64,
}

impl CycleClock {
    /// The backend's process callback, before the engine's block: its first frame's frame time and monotonic µs.
    pub fn set(&self, f0: u32, t0_us: i64) {
        self.f0.store(u64::from(f0) | 1 << 32, Relaxed);
        self.t0_us.store(t0_us as u64, Relaxed);
    }

    /// The cycle of a block of `frames` at `rate`: the backend's times, else now.
    #[cfg(unix)]
    pub fn cycle(&self, frames: u32, rate: f64) -> Cycle {
        let f = self.f0.swap(0, Relaxed);
        if f >> 32 != 0 {
            return Cycle { f0: f as u32, frames, t0_us: self.t0_us.load(Relaxed) as i64, rate };
        }
        Cycle { f0: 0, frames, t0_us: monotonic_us(), rate }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// An area made as zyntpi makes one (tpi.h's tpi_init), in a memfd.
    fn area(capacity: u32) -> (i32, *mut u8, usize) {
        let size = std::mem::size_of::<TpiHeader>() + TPI_WRITERS * capacity as usize * 32;
        // SAFETY: a new memfd, sized and mapped; the test owns both.
        unsafe {
            let fd = libc::memfd_create(c"tpi-test".as_ptr(), 0);
            assert!(fd >= 0 && libc::ftruncate(fd, size as i64) == 0);
            let base = libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0).cast::<u8>();
            let h = &mut *base.cast::<TpiHeader>();
            (h.magic, h.version, h.header_size, h.record_size, h.total_size) = (TPI_MAGIC, TPI_VERSION, 320, 32, size as u32);
            for i in 0..TPI_WRITERS {
                h.rings[i].capacity = capacity;
                h.rings[i].offset = (320 + i * capacity as usize * 32) as u32;
            }
            (fd, base, size)
        }
    }

    fn write(base: *mut u8, ring: usize, events: &[TpiEvent]) {
        // SAFETY: the test's own mapping, its ring's records.
        unsafe {
            let h = &*base.cast::<TpiHeader>();
            let r = &h.rings[ring];
            let records = base.add(r.offset as usize).cast::<TpiEvent>();
            let w = r.write_idx.load(Relaxed);
            for (k, e) in events.iter().enumerate() {
                *records.add(((w as usize) + k) & (r.capacity as usize - 1)) = *e;
            }
            r.write_idx.store(w + events.len() as u32, Release);
        }
    }

    #[test]
    fn records_due_in_a_cycle_come_in_time_order_across_rings_at_their_frames() {
        let (fd, base, _) = area(16);
        let a = Area::attach(fd, 4096).unwrap();
        let cycle = Cycle { f0: 1000, frames: 256, t0_us: 1_000_000, rate: 48000.0 };
        let ev = |t_us: u64, target: u32, kind: u16| TpiEvent { t_us, kind, target, value: 0.5, ..Default::default() };
        // Ring 0: at 1 ms (frame 48) and in the next cycle; ring 1: frame-stamped at frame 10; ring 2: as soon as possible.
        write(base, 0, &[ev(1_001_000, 1, TPI_RAMP), ev(1_010_000, 2, TPI_SET)]);
        write(base, 1, &[TpiEvent { t_frames: 1010, flags: TPI_FRAMES, target: 3, kind: TPI_MOD, ..Default::default() }]);
        write(base, 2, &[TpiEvent { flags: TPI_ASAP, target: 4, kind: TPI_SET, ..Default::default() }]);
        let mut got = Vec::new();
        a.read(&cycle, 64, |e, f| got.push((e.target, f)));
        assert_eq!(got, [(4, 0), (3, 10), (1, 48)], "the next cycle's waits");
        let mut later = Vec::new();
        a.read(&Cycle { t0_us: 1_008_000, ..cycle }, 64, |e, f| later.push((e.target, f)));
        assert_eq!(later, [(2, 96)]);
        // SAFETY: the test's header.
        let alive = unsafe { (*base.cast::<TpiHeader>()).reader_alive.load(Relaxed) };
        assert_eq!(alive, 2, "counted every cycle");
        assert_eq!(a.counts().2, 4);
    }

    #[test]
    fn a_late_record_plays_at_the_cycles_start_and_counts() {
        let (fd, base, _) = area(16);
        let a = Area::attach(fd, 1).unwrap();
        write(base, 0, &[TpiEvent { t_us: 900_000, kind: TPI_SET, ..Default::default() }]);
        let mut got = Vec::new();
        a.read(&Cycle { f0: 0, frames: 128, t0_us: 1_000_000, rate: 48000.0 }, 8, |_, f| got.push(f));
        assert_eq!((got.as_slice(), a.counts().1), (&[0][..], 1));
    }

    #[test]
    fn a_damaged_area_is_refused_and_a_wild_write_index_reads_nothing() {
        let (fd, base, _) = area(16);
        // SAFETY: the test's header.
        unsafe { (*base.cast::<TpiHeader>()).rings[2].offset = 1 << 30 };
        assert!(Area::attach(fd, 1).is_err(), "a ring outside the area");
        let (fd, base, _) = area(16);
        let a = Area::attach(fd, 1).unwrap();
        // SAFETY: the test's header: a write index no writer could have written.
        unsafe { (*base.cast::<TpiHeader>()).rings[0].write_idx.store(1000, Release) };
        let mut n = 0;
        a.read(&Cycle { f0: 0, frames: 128, t0_us: 0, rate: 48000.0 }, 8, |_, _| n += 1);
        assert_eq!(n, 0);
        // SAFETY: a fresh memfd of 8 bytes.
        let small = unsafe {
            let fd = libc::memfd_create(c"tpi-small".as_ptr(), 0);
            libc::ftruncate(fd, 8);
            fd
        };
        assert!(Area::attach(small, 1).is_err(), "too small for a header");
    }

    #[test]
    fn at_most_the_limit_a_cycle_the_rest_waits() {
        let (fd, base, _) = area(16);
        let a = Area::attach(fd, 1).unwrap();
        write(base, 2, &(0..5).map(|k| TpiEvent { flags: TPI_ASAP, target: k, kind: TPI_SET, ..Default::default() }).collect::<Vec<_>>());
        let cycle = Cycle { f0: 0, frames: 128, t0_us: 0, rate: 48000.0 };
        let mut first = Vec::new();
        a.read(&cycle, 3, |e, _| first.push(e.target));
        let mut rest = Vec::new();
        a.read(&cycle, 3, |e, _| rest.push(e.target));
        assert_eq!((first, rest), (vec![0, 1, 2], vec![3, 4]));
    }
}
