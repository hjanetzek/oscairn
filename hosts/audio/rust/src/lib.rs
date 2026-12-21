// SPDX-License-Identifier: AGPL-3.0-or-later
//! The engine shell's pure audio, MIDI and FIFO utilities, ported from `hosts/audio/` in #23 stage 7:
//!
//! - `buffer_sizes`: `BufferSizes.h`'s `commonBufferSizes`;
//! - `channel_map`: `ChannelMap.h`'s `ChannelMap` and the `AudioConfiguration` channel rules it uses;
//! - `fifo`: `Fifo.h`'s lock-free single-producer single-consumer slot ring;
//! - `midi_block`: `MidiBlock.h`'s physical MIDI block, with `midiToClap`'s conversion;
//! - `midi_stream`: `MidiStream.h`'s raw MIDI byte stream splitter;
//! - `midi_monitor`: the C++ monitor's event display and allocating summary table;
//! - `raw_midi`: `RawMidi.h`'s sequencer port name derivation.
//!
//! The real-time audio, MIDI stream and FIFO paths allocate nothing, take no locks and do not panic on hostile input.
//! `midi_monitor` is presentation/summary logic: its formatting and table allocate, and its CLI mutex is on MIDI input threads.
//! The C++ headers stay in the engine and are the reference: `tests/` runs the same inputs through both and compares
//! every output.

pub mod buffer_sizes;
pub mod channel_map;
pub mod fifo;
pub mod midi_block;
pub mod midi_monitor;
pub mod midi_stream;
pub mod raw_midi;
