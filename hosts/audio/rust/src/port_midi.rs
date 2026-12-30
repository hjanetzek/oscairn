// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC jack (draft) step 2: the MIDI of a backend's own ports (JACK's), each message at its frame. The backend's process
//! callback and the engine's run on one thread, one after the other: what an input port took goes into the block the
//! engine plays next, and what the engine sends to these ports comes back to the backend after it, at its frame, without
//! the sender thread. Notes and controllers also go to the control thread, for the controller mappings and surfaces.
//! Lock-free: each ring has one producer and one consumer.

use crate::fifo::Fifo;
use std::sync::atomic::Ordering::*;
use std::sync::atomic::{AtomicU64, AtomicU8};

/// Messages of `W` words from one thread to another, in order (`Fifo` with its slots).
pub(crate) struct Ring<const W: usize> {
    fifo: Fifo,
    slots: Box<[[AtomicU64; W]]>,
}
impl<const W: usize> Ring<W> {
    pub(crate) fn new(slots: u16) -> Self {
        Ring { fifo: Fifo::new(i32::from(slots)), slots: (0..slots).map(|_| std::array::from_fn(|_| AtomicU64::new(0))).collect() }
    }
    /// The one producer's. False: full.
    pub fn push(&self, words: [u64; W]) -> bool {
        let room = self.fifo.write(1); // the slot is the reader's once this drops
        let Some(slot) = self.slots.get(room.start_index1 as usize).filter(|_| room.count == 1) else { return false };
        slot.iter().zip(words).for_each(|(to, word)| to.store(word, Relaxed));
        true
    }
    /// The one consumer's: what was there when it began, so a producer that never stops cannot hold it.
    pub fn drain(&self, mut each: impl FnMut([u64; W])) {
        for _ in 0..self.fifo.get_num_ready() {
            let ready = self.fifo.read(1);
            if let Some(slot) = self.slots.get(ready.start_index1 as usize).filter(|_| ready.count == 1) {
                each(std::array::from_fn(|i| slot[i].load(Relaxed)));
            }
        }
    }
}

/// Up to three MIDI bytes, their count and a number beside them, in a word.
pub(crate) fn pack(bytes: &[u8], number: u8) -> u64 {
    let byte = |i: usize| bytes.get(i).copied().unwrap_or(0);
    u64::from_le_bytes([byte(0), byte(1), byte(2), bytes.len().min(3) as u8, number, 0, 0, 0])
}
pub(crate) fn unpack(word: u64) -> ([u8; 3], usize, u8) {
    let [a, b, c, size, number, ..] = word.to_le_bytes();
    ([a, b, c], usize::from(size.min(3)), number)
}

/// The most MIDI ports a backend has of its own, a direction: the client's own, 64 part slots' inputs and 32 other
/// clients' MIDI outputs taken each by a port of its own (RFC jack, draft).
pub const PORTS: usize = 1 + 64 + 32;

/// A backend's own MIDI ports, shared by its process callback, the engine's and the control thread.
pub struct PortMidi {
    /// Into the block the engine plays next: the frame in it, the message and its source.
    input: Ring<2>,
    /// To the control thread: notes and controllers, with their sources.
    controls: Ring<1>,
    /// Out of the block played: the frame in it, the output bits, the message.
    output: Ring<3>,
    /// Each input port's source number, 0 while it is not open (its messages go nowhere).
    sources: [AtomicU8; PORTS],
    /// Each output port's bit among the engine's MIDI outputs, 0 while it is not open.
    bits: [AtomicU64; PORTS],
    /// RFC jack (draft), modulation from the host: the backend's time of the block about to play, for the TPI reader.
    #[cfg(unix)]
    pub clock: crate::tpi::CycleClock,
}

impl Default for PortMidi {
    fn default() -> Self {
        PortMidi {
            input: Ring::new(512),
            controls: Ring::new(1024),
            output: Ring::new(1024),
            sources: std::array::from_fn(|_| AtomicU8::new(0)),
            bits: std::array::from_fn(|_| AtomicU64::new(0)),
            #[cfg(unix)]
            clock: crate::tpi::CycleClock::default(),
        }
    }
}

impl PortMidi {
    /// The control thread's: input `port` opened as `source`, or closed (0).
    pub fn set_source(&self, port: usize, source: u8) {
        if let Some(s) = self.sources.get(port) {
            s.store(source, Release);
        }
    }

    /// Whether input `port` is open: its messages go somewhere.
    pub fn is_open(&self, port: usize) -> bool {
        self.sources.get(port).is_some_and(|s| s.load(Acquire) != 0)
    }

    /// The control thread's: output `port` opened as output number `number` (its bit), or closed (None).
    pub fn set_output(&self, port: usize, number: Option<u8>) {
        if let Some(b) = self.bits.get(port) {
            b.store(number.filter(|&n| n < 64).map_or(0, |n| 1 << n), Release);
        }
    }

    /// The output bits that are these ports'.
    pub fn mask(&self) -> u64 {
        self.bits.iter().fold(0, |m, b| m | b.load(Acquire))
    }

    /// Output `port`'s bit, 0 while it is not open.
    pub fn bit(&self, port: usize) -> u64 {
        self.bits.get(port).map_or(0, |b| b.load(Acquire))
    }

    /// The backend's process callback: a message input `port` took, at `frame` of the block the engine plays next. A
    /// port not open, a message of more than three bytes (SysEx) or a full ring: dropped, false.
    pub fn received(&self, port: usize, frame: u32, bytes: &[u8]) -> bool {
        let source = self.sources.get(port).map_or(0, |s| s.load(Acquire));
        if source == 0 || bytes.is_empty() || bytes.len() > 3 {
            return false;
        }
        let taken = self.input.push([u64::from(frame), pack(bytes, source)]);
        if matches!(bytes[0] & 0xF0, 0x80 | 0x90 | 0xB0 | 0xD0 | 0xE0) {
            let _ = self.controls.push([pack(bytes, source)]); // the mappings miss one when the control thread lags
        }
        taken
    }

    /// The engine's callback: the messages for the block it plays, in order: their frames, bytes and sources.
    pub fn take_block(&self, mut each: impl FnMut(u32, &[u8], u8)) {
        self.input.drain(|[frame, message]| {
            let (bytes, size, source) = unpack(message);
            each(frame as u32, &bytes[..size], source);
        });
    }

    /// The control thread's: the notes and controllers taken, for the controller mappings and surfaces.
    pub fn take_controls(&self, mut each: impl FnMut(u8, &[u8])) {
        self.controls.drain(|[message]| {
            let (bytes, size, source) = unpack(message);
            each(source, &bytes[..size]);
        });
    }

    /// The engine's callback: a message to the outputs `ports` (bits) of these ports, at `frame` of its block. False: full.
    pub fn send(&self, frame: u32, ports: u64, bytes: &[u8]) -> bool {
        self.output.push([u64::from(frame), ports, pack(bytes, 0)])
    }

    /// The backend's process callback, after the engine's: what it sent, in order: frames, output bits, bytes.
    pub fn take_sent(&self, mut each: impl FnMut(u32, u64, &[u8])) {
        self.output.drain(|[frame, ports, message]| {
            let (bytes, size, _) = unpack(message);
            each(frame as u32, ports, &bytes[..size]);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_ports_messages_reach_the_block_and_its_notes_the_control_thread() {
        let p = PortMidi::default();
        assert!(!p.received(0, 5, &[0x90, 60, 100]), "a port not open takes nothing");
        p.set_source(0, 9);
        assert!(p.received(0, 5, &[0x90, 60, 100]));
        assert!(p.received(0, 7, &[0xF8]), "a clock to the block, not to the mappings");
        assert!(!p.received(0, 8, &[0xF0, 1, 2, 0xF7]), "SysEx is not carried");
        let mut block = Vec::new();
        p.take_block(|frame, bytes, source| block.push((frame, bytes.to_vec(), source)));
        assert_eq!(block, [(5, vec![0x90, 60, 100], 9), (7, vec![0xF8], 9)]);
        let mut controls = Vec::new();
        p.take_controls(|source, bytes| controls.push((source, bytes.to_vec())));
        assert_eq!(controls, [(9, vec![0x90, 60, 100])]);
        p.set_source(0, 0);
        assert!(!p.received(0, 5, &[0x90, 60, 100]), "closed again");
    }

    #[test]
    fn what_the_engine_sends_comes_back_in_order_with_its_bits() {
        let p = PortMidi::default();
        p.set_output(0, Some(3));
        p.set_output(1, Some(5));
        assert_eq!((p.mask(), p.bit(0), p.bit(1)), (1 << 3 | 1 << 5, 1 << 3, 1 << 5));
        assert!(p.send(10, 1 << 3, &[0x80, 60, 0]) && p.send(2, 1 << 5, &[0xB0, 7, 100]));
        let mut sent = Vec::new();
        p.take_sent(|frame, bits, bytes| sent.push((frame, bits, bytes.to_vec())));
        assert_eq!(sent, [(10, 1 << 3, vec![0x80, 60, 0]), (2, 1 << 5, vec![0xB0, 7, 100])]);
        p.set_output(0, None);
        assert_eq!(p.mask(), 1 << 5);
    }
}
