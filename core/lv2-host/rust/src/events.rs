// SPDX-License-Identifier: AGPL-3.0-or-later
//! The LV2 host's event and atom conversions (`Host.cpp:218-388`): MIDI and CLAP events to Atom
//! sequences, transport to `time:Position`, and the plugin's output sequences back to CLAP events.

use crate::clap::*;
use crate::host::Host;
use crate::lilv::*;
use crate::patch::Forge;
use crate::ports::{Kind, Port};
use std::sync::atomic::Ordering;

/// `Lv2Host::midiSize` (`Host.cpp:218-224`).
pub(crate) fn midi_size(status: u8) -> u32 {
    if status < 0x80 {
        return 0;
    }
    if status < 0xf0 {
        return if status & 0xe0 == 0xc0 { 2 } else { 3 };
    }
    match status {
        0xf1 | 0xf3 => 2,
        0xf2 => 3,
        0xf6 | 0xf8 | 0xfa | 0xfb | 0xfc | 0xfe | 0xff => 1,
        _ => 0,
    }
}

/// What `append` did to the host's counters.
pub(crate) enum Append {
    Ok,
    Drop,
    Panic,
}

/// `Lv2Host::append` (`Host.cpp:225-236`).
pub(crate) fn append(port: &mut Port, midi_urid: u32, time: u32, type_: u32, data: &[u8], size: u32) -> Append {
    let sequence = port.sequence();
    let padded = (16u64 + size as u64 + 7) & !7u64;
    let atom_bytes = port.atom_bytes() as u64;
    let current = unsafe { (*sequence).atom.size };
    if size as u64 > atom_bytes || 8 + current as u64 + padded > atom_bytes {
        return if type_ == midi_urid { Append::Panic } else { Append::Drop };
    }
    let base = sequence as *mut u8;
    let event = unsafe { base.add(8 + current as usize) };
    unsafe {
        *(event as *mut i64) = time as i64;
        let body = event.add(8) as *mut LV2_Atom;
        (*body).size = size;
        (*body).type_ = type_;
        let payload = event.add(16);
        if size > 0 {
            std::ptr::copy_nonoverlapping(data.as_ptr(), payload, size as usize);
        }
        let zero = padded as usize - 16 - size as usize;
        if zero > 0 {
            std::ptr::write_bytes(payload.add(size as usize), 0, zero);
        }
        (*sequence).atom.size = current + padded as u32;
    }
    Append::Ok
}

impl Host {
    pub(crate) fn note_append(&mut self, outcome: Append) {
        match outcome {
            Append::Ok => {}
            Append::Drop => {
                self.drops.fetch_add(1, Ordering::Relaxed);
            }
            Append::Panic => {
                self.drops.fetch_add(1, Ordering::Relaxed);
                self.input_panic = true;
            }
        }
    }

    /// `Lv2Host::sendMidi` (`Host.cpp:237-242`).
    pub(crate) fn send_midi(&mut self, port_index: i32, time: u32, status: u8, a: u8, b: u8) {
        let bytes = [status, a, b];
        let size = midi_size(status);
        let midi = self.midi;
        let count = self.ports.len();
        for i in 0..count {
            let matches = {
                let p = &self.ports[i];
                p.kind == Kind::Atom && p.input && p.midi && (port_index == -1 || port_index as u32 == p.midi_index)
            };
            if matches {
                let outcome = append(&mut self.ports[i], midi, time, midi, &bytes, size);
                self.note_append(outcome);
            }
        }
    }

    /// `Lv2Host::musical` (`Host.cpp:243-279`).
    pub(crate) fn musical(&mut self, event: &Event, start: u32) {
        let header = *event.header();
        let time = header.time.wrapping_sub(start);
        if header.type_ == CLAP_EVENT_MIDI {
            let e: clap_event_midi_t = event.get();
            let length = midi_size(e.data[0]);
            if length == 0
                || (length > 1 && e.data[1] > 127)
                || (length > 2 && e.data[2] > 127)
                || e.port_index as u32 >= self.note_inputs
            {
                self.drops.fetch_add(1, Ordering::Relaxed);
                return;
            }
            self.send_midi(e.port_index as i32, time, e.data[0], e.data[1], e.data[2]);
            return;
        }
        let (port, channel, key, value, pressure, on): (i32, i32, i32, f64, bool, bool);
        if header.type_ == CLAP_EVENT_NOTE_EXPRESSION {
            let e: clap_event_note_expression_t = event.get();
            if e.expression_id != CLAP_NOTE_EXPRESSION_PRESSURE || e.note_id != -1 {
                self.drops.fetch_add(1, Ordering::Relaxed);
                return;
            }
            port = e.port_index as i32;
            channel = e.channel as i32;
            key = e.key as i32;
            value = e.value;
            pressure = true;
            on = false;
        } else {
            let e: clap_event_note_t = event.get();
            if e.note_id != -1 {
                self.drops.fetch_add(1, Ordering::Relaxed);
                return;
            }
            port = e.port_index as i32;
            channel = e.channel as i32;
            key = e.key as i32;
            value = e.velocity;
            pressure = false;
            on = header.type_ == CLAP_EVENT_NOTE_ON;
        }
        if port < -1
            || (port >= 0 && port as u32 >= self.note_inputs)
            || channel < -1
            || channel > 15
            || key < -1
            || key > 127
            || !value.is_finite()
            || value < 0.0
            || value > 1.0
            || (on && (key < 0 || channel < 0 || port < 0))
        {
            self.drops.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let v = (value * 127.0).round() as i64 as u8;
        let first = if channel < 0 { 0 } else { channel };
        let last = if channel < 0 { 15 } else { channel };
        for c in first..=last {
            if pressure {
                self.send_midi(
                    port,
                    time,
                    ((if key < 0 { 0xd0 } else { 0xa0 }) | c) as u8,
                    if key < 0 { v } else { key as u8 },
                    if key < 0 { 0 } else { v },
                );
            } else if key < 0 {
                self.send_midi(port, time, (0xb0 | c) as u8, 123, 0);
            } else {
                self.send_midi(port, time, ((if on { 0x90 } else { 0x80 }) | c) as u8, key as u8, v);
            }
        }
    }

    /// `Lv2Host::valid` (`Host.cpp:280-293`).
    pub(crate) fn valid(&self, event: &Event, frames: u32) -> bool {
        let h = event.header();
        if h.space_id != CLAP_CORE_EVENT_SPACE_ID || h.time >= frames {
            return false;
        }
        let expected = match h.type_ {
            CLAP_EVENT_NOTE_ON | CLAP_EVENT_NOTE_OFF | 2 => std::mem::size_of::<clap_event_note_t>(),
            CLAP_EVENT_NOTE_EXPRESSION => std::mem::size_of::<clap_event_note_expression_t>(),
            CLAP_EVENT_MIDI => std::mem::size_of::<clap_event_midi_t>(),
            CLAP_EVENT_PARAM_VALUE => std::mem::size_of::<clap_event_param_value_t>(),
            CLAP_EVENT_PARAM_GESTURE_BEGIN | CLAP_EVENT_PARAM_GESTURE_END => std::mem::size_of::<clap_event_param_gesture_t>(),
            _ => return false,
        };
        h.size as usize == expected
    }

    /// `Lv2Host::transport` (`Host.cpp:294-336`).
    pub(crate) fn transport(&mut self, index: usize, t: *const clap_event_transport_t, start: u32) {
        if t.is_null() {
            return;
        }
        let t = unsafe { &*t };
        let mut buffer = [0u64; 64];
        let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), 512) };
        let (speed, bpm, beat_unit, beats_per_bar, frame, beat, bar, bar_beat, position, rate) =
            (self.speed, self.bpm, self.beat_unit, self.beats_per_bar, self.frame, self.beat, self.bar, self.bar_beat, self.position, self.rate);
        {
            let mut forge = Forge::new(bytes, &self.forge_uris);
            forge.object(0, position);
            let playing = t.flags & CLAP_TRANSPORT_IS_PLAYING != 0;
            let meter = t.flags & CLAP_TRANSPORT_HAS_TIME_SIGNATURE != 0 && t.tsig_num != 0 && t.tsig_denom != 0;
            let beat_scale = if meter { t.tsig_denom as f64 / 4.0 } else { 1.0 };
            let has_tempo = t.flags & CLAP_TRANSPORT_HAS_TEMPO != 0 && t.tempo.is_finite() && t.tempo > 0.0 && t.tempo_inc.is_finite();
            let elapsed = if playing { start as f64 } else { 0.0 };
            forge.key(speed);
            forge.float(if playing { 1.0 } else { 0.0 });
            if has_tempo {
                forge.key(bpm);
                forge.float(((t.tempo + elapsed * t.tempo_inc) * beat_scale) as f32);
            }
            if meter {
                forge.key(beat_unit);
                forge.int(t.tsig_denom as i32);
                forge.key(beats_per_bar);
                forge.float(t.tsig_num as f32);
            }
            if t.flags & CLAP_TRANSPORT_HAS_SECONDS_TIMELINE != 0 {
                forge.key(frame);
                forge.long((t.song_pos_seconds as f64 / CLAP_SECTIME_FACTOR as f64 * rate).round() as i64 + if playing { start as i64 } else { 0 });
            }
            if t.flags & CLAP_TRANSPORT_HAS_BEATS_TIMELINE != 0 && (elapsed != 0.0 || has_tempo) {
                let quarter = t.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64
                    + if has_tempo { (elapsed * t.tempo + elapsed * (elapsed - 1.0) * 0.5 * t.tempo_inc) / rate / 60.0 } else { 0.0 };
                let beat_value = quarter * beat_scale;
                forge.key(beat);
                forge.double(beat_value);
                if meter {
                    let relative = (quarter - t.bar_start as f64 / CLAP_BEATTIME_FACTOR as f64) * beat_scale;
                    let bars = (relative / t.tsig_num as f64).floor() as i64;
                    forge.key(bar);
                    forge.long(t.bar_number as i64 + bars);
                    forge.key(bar_beat);
                    forge.float((relative - bars as f64 * t.tsig_num as f64) as f32);
                }
            }
            forge.pop();
        }
        let type_ = u32::from_ne_bytes(bytes[4..8].try_into().unwrap());
        let size = u32::from_ne_bytes(bytes[0..4].try_into().unwrap());
        let midi = self.midi;
        let outcome = append(&mut self.ports[index], midi, 0, type_, &bytes[8..8 + size as usize], size);
        self.note_append(outcome);
    }

    /// `Lv2Host::collect` (`Host.cpp:337-388`).
    pub(crate) fn collect(&mut self, index: usize, start: u32, frames: u32) {
        let (seq, atom_bytes, midi, patch, midi_index) = {
            let p = &self.ports[index];
            (p.sequence_const() as *const u8, p.atom_bytes() as usize, p.midi, p.patch, p.midi_index)
        };
        let (atom_size, atom_type, unit) = unsafe {
            let a = &*(seq as *const LV2_Atom);
            let body = &*(seq.add(8) as *const LV2_Atom_Sequence_Body);
            (a.size, a.type_, body.unit)
        };
        if atom_type == self.chunk {
            return;
        }
        if atom_type != self.sequence || atom_size < 8 || atom_size as usize > atom_bytes - 8 || (unit != 0 && unit != self.frame_time) {
            self.errors.fetch_add(1, Ordering::Relaxed);
            self.output_panic |= midi;
            return;
        }
        let mut offset = 16usize;
        let end = 8 + atom_size as usize;
        while offset < end {
            if end - offset < 16 {
                self.errors.fetch_add(1, Ordering::Relaxed);
                self.output_panic |= midi;
                break;
            }
            let (time_frames, body_size, body_type) = unsafe {
                let e = &*(seq.add(offset) as *const LV2_Atom_Event);
                (e.frames, e.body.size, e.body.type_)
            };
            let size = (16u64 + body_size as u64 + 7) & !7u64;
            if size > (end - offset) as u64 {
                self.errors.fetch_add(1, Ordering::Relaxed);
                self.output_panic |= midi;
                break;
            }
            if patch && (body_type == self.atom_object || body_type == self.atom_blank) {
                let slice = unsafe { std::slice::from_raw_parts(seq.add(offset + 16), 8 + body_size as usize) };
                let collected = self.patch.as_ref().map_or(true, |p| p.collect(slice));
                if !collected {
                    self.drops.fetch_add(1, Ordering::Relaxed);
                }
            }
            if midi && body_type == self.midi {
                let bytes = unsafe { std::slice::from_raw_parts(seq.add(offset + 16), body_size as usize) };
                if time_frames < 0
                    || time_frames >= frames as i64
                    || body_size < 1
                    || body_size > 3
                    || midi_size(bytes[0]) != body_size
                    || (body_size > 1 && bytes[1] > 127)
                    || (body_size > 2 && bytes[2] > 127)
                {
                    self.drops.fetch_add(1, Ordering::Relaxed);
                    self.output_panic = true;
                } else if self.emitted_count as usize == self.emitted.len() {
                    self.drops.fetch_add(1, Ordering::Relaxed);
                    self.output_panic = true;
                } else {
                    let time = start + time_frames as u32;
                    let kind = bytes[0] & 0xf0;
                    let at = self.emitted_count as usize;
                    if kind == 0x80 || kind == 0x90 {
                        self.emitted[at] = Event::note(
                            kind == 0x90 && bytes[2] != 0,
                            bytes[1] as i32,
                            bytes[2] as f64 / 127.0,
                            time,
                            (bytes[0] & 15) as i32,
                            midi_index as i32,
                            -1,
                        );
                    } else if kind == 0xa0 || kind == 0xd0 {
                        let pressure = clap_event_note_expression_t {
                            header: clap_event_header_t {
                                size: std::mem::size_of::<clap_event_note_expression_t>() as u32,
                                time,
                                space_id: CLAP_CORE_EVENT_SPACE_ID,
                                type_: CLAP_EVENT_NOTE_EXPRESSION,
                                flags: 0,
                            },
                            expression_id: CLAP_NOTE_EXPRESSION_PRESSURE,
                            note_id: -1,
                            port_index: midi_index as i16,
                            channel: (bytes[0] & 15) as i16,
                            key: if kind == 0xa0 { bytes[1] as i16 } else { -1 },
                            _pad: 0,
                            value: (if kind == 0xa0 { bytes[2] } else { bytes[1] }) as f64 / 127.0,
                        };
                        self.emitted[at] = Event::from(&pressure);
                    } else {
                        self.emitted[at] = Event::midi(
                            bytes[0],
                            if body_size > 1 { bytes[1] } else { 0 },
                            if body_size > 2 { bytes[2] } else { 0 },
                            time,
                            midi_index as u16,
                        );
                    }
                    self.emitted_count += 1;
                }
            }
            offset += size as usize;
        }
    }
}
