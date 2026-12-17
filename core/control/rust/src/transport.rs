// SPDX-License-Identifier: AGPL-3.0-or-later
//! The platform clock (core/engine/src/transport.cpp): tempo, time signature and play position, from its own tempo or
//! following an external MIDI clock (its tempo from the pulse intervals, its position from the pulse count). Every plugin
//! in a graph gets the same transport for a block. Audio thread; nothing here allocates.

use clap_sys::events::*;
use clap_sys::fixedpoint::{CLAP_BEATTIME_FACTOR, CLAP_SECTIME_FACTOR};
use oscairn_engine_core::math;

const PULSES_PER_BEAT: f64 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ClockSource {
    #[default]
    Internal,
    MidiClock,
}

/// How a tempo ramp moves from the tempo now to its target: straight, exponential or an S-curve, in BPM.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TempoCurve {
    #[default]
    Linear,
    Exponential,
    SCurve,
}

/// A ramp in progress: from `from` to `to` over `total` (seconds, or beats when `beats`), `done` of it past.
#[derive(Clone, Copy, Default)]
struct Ramp {
    from: f64,
    to: f64,
    total: f64,
    done: f64,
    curve: TempoCurve,
    beats: bool,
}

pub struct Transport {
    rate: f64,
    tempo: f64,
    playing: bool,
    now: i64,      // samples since the transport was made
    position: i64, // the internal play position in samples
    // The internal beat position is anchor_beats at anchor_sample (the last tempo change), on at `tempo` from there.
    anchor_sample: i64,
    anchor_beats: f64,
    tsig_num: u16,
    tsig_den: u16,
    source: ClockSource,
    ramping: bool,
    ramp: Ramp,
    clock_running: bool,
    pulses: i64, // the last clock's pulse (24 a beat); -1 before the first
    last_pulse: i64,
    intervals: [i64; 24], // the last beat's pulse intervals
    interval_count: usize,
    interval_next: usize,
}

impl Transport {
    pub fn new(rate: f64, tempo: f64) -> Transport {
        Transport {
            rate,
            tempo,
            playing: true,
            now: 0,
            position: 0,
            anchor_sample: 0,
            anchor_beats: 0.0,
            tsig_num: 4,
            tsig_den: 4,
            source: ClockSource::Internal,
            ramping: false,
            ramp: Ramp::default(),
            clock_running: false,
            pulses: -1,
            last_pulse: 0,
            intervals: [0; 24],
            interval_count: 0,
            interval_next: 0,
        }
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    /// Transport::setSampleRate: scales sample positions to keep the beat position, resets clock intervals, and ends any ramp.
    pub fn set_sample_rate(&mut self, rate: f64) {
        if !rate.is_finite() || rate <= 0.0 || rate == self.rate {
            return;
        }
        let scale = rate / self.rate;
        self.position = (self.position as f64 * scale).round() as i64;
        self.anchor_sample = (self.anchor_sample as f64 * scale).round() as i64;
        self.rate = rate;
        self.interval_count = 0;
        self.interval_next = 0;
        self.ramping = false;
    }

    fn beats_now(&self) -> f64 {
        self.anchor_beats + (self.position - self.anchor_sample) as f64 / self.rate * self.tempo / 60.0
    }

    /// The internal tempo; a change keeps the beat position and applies from there, and ends any ramp.
    pub fn set_tempo(&mut self, bpm: f64) {
        self.ramping = false;
        if bpm == self.tempo {
            return;
        }
        self.anchor_beats = self.beats_now();
        self.anchor_sample = self.position;
        self.tempo = bpm;
    }
    /// A glide from the tempo now to `bpm` over `seconds`, along `curve`.
    pub fn ramp_tempo(&mut self, bpm: f64, seconds: f64, curve: TempoCurve) {
        self.start_ramp(Ramp { from: self.tempo, to: bpm, total: seconds, done: 0.0, curve, beats: false });
    }
    /// As ramp_tempo, over `beats` beats.
    pub fn ramp_tempo_beats(&mut self, bpm: f64, beats: f64, curve: TempoCurve) {
        self.start_ramp(Ramp { from: self.tempo, to: bpm, total: beats, done: 0.0, curve, beats: true });
    }
    fn start_ramp(&mut self, ramp: Ramp) {
        // Anchored here, so the beats already played keep their place.
        self.anchor_beats = self.beats_now();
        self.anchor_sample = self.position;
        self.ramp = ramp;
        self.ramping = ramp.total > 0.0 && ramp.from != ramp.to;
        if !self.ramping {
            self.set_tempo(ramp.to);
        }
    }
    /// A ramp cut short lands on its target.
    fn end_ramp(&mut self) {
        if self.ramping {
            self.tempo = self.ramp.to;
        }
        self.ramping = false;
    }
    fn ramp_value(&self, u: f64) -> f64 {
        let (from, to) = (self.ramp.from, self.ramp.to);
        match self.ramp.curve {
            TempoCurve::Exponential => from * math::pow(to / from, u),
            TempoCurve::SCurve => from + (to - from) * u * u * (3.0 - 2.0 * u),
            TempoCurve::Linear => from + (to - from) * u,
        }
    }
    fn ramp_slope(&self, u: f64) -> f64 {
        let d = self.ramp.to - self.ramp.from;
        match self.ramp.curve {
            TempoCurve::Exponential => self.ramp_value(u) * math::log(self.ramp.to / self.ramp.from),
            TempoCurve::SCurve => d * 6.0 * u * (1.0 - u),
            TempoCurve::Linear => d,
        }
    }
    fn tempo_inc(&self) -> f64 {
        if !self.ramping || self.source != ClockSource::Internal {
            return 0.0;
        }
        let u = self.ramp.done / self.ramp.total;
        let du = if self.ramp.beats { (self.tempo / 60.0 / self.rate) / self.ramp.total } else { (1.0 / self.rate) / self.ramp.total };
        self.ramp_slope(u) * du
    }
    fn step_ramp(&mut self, frames: u32) {
        if !self.ramping {
            return;
        }
        self.ramp.done += if self.ramp.beats { f64::from(frames) / self.rate * self.tempo / 60.0 } else { f64::from(frames) / self.rate };
        if self.ramp.done >= self.ramp.total {
            self.tempo = self.ramp.to;
            self.ramping = false;
            return;
        }
        self.tempo = self.ramp_value(self.ramp.done / self.ramp.total);
    }

    /// A new Performance: from the start again.
    pub fn rewind(&mut self) {
        self.position = 0;
        self.anchor_sample = 0;
        self.anchor_beats = 0.0;
        self.clock_running = false;
        self.pulses = -1;
        self.last_pulse = self.now;
        self.interval_count = 0;
        self.interval_next = 0;
        self.end_ramp();
    }
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }
    pub fn set_clock_source(&mut self, source: ClockSource) {
        self.source = source;
        self.clock_running = false;
        self.pulses = -1;
        self.interval_count = 0;
        self.interval_next = 0;
        self.end_ramp(); // a ramp only runs on the internal clock
    }

    pub fn tempo(&self) -> f64 {
        if self.source == ClockSource::MidiClock && self.interval_count > 0 {
            let sum: i64 = self.intervals.iter().take(self.interval_count).sum();
            let samples_per_pulse = sum as f64 / self.interval_count as f64;
            return 60.0 * self.rate / (samples_per_pulse * PULSES_PER_BEAT);
        }
        self.tempo
    }
    pub fn playing(&self) -> bool {
        if self.source == ClockSource::MidiClock {
            self.clock_running && self.pulses >= 0
        } else {
            self.playing
        }
    }

    /// An external MIDI clock message (clock, start, continue, stop, song position in sixteenths), stamped with its
    /// sample time on this timeline, fed in order once its time has passed.
    pub fn midi_clock(&mut self, status: u8, sample_time: i64, song_position: u16) {
        match status {
            0xFA => {
                self.clock_running = true;
                self.pulses = -1;
                self.interval_count = 0;
                self.interval_next = 0;
            }
            0xFB => self.clock_running = true,
            0xFC => self.clock_running = false,
            0xF2 => self.pulses = i64::from(song_position) * 6 - 1,
            0xF8 if self.clock_running => {
                if self.pulses >= 0 {
                    if sample_time <= self.last_pulse {
                        return;
                    }
                    if let Some(slot) = self.intervals.get_mut(self.interval_next) {
                        *slot = sample_time - self.last_pulse;
                    }
                    self.interval_next = (self.interval_next + 1) % self.intervals.len();
                    self.interval_count = (self.interval_count + 1).min(self.intervals.len());
                }
                self.pulses += 1;
                self.last_pulse = sample_time;
            }
            _ => {}
        }
    }

    /// The CLAP transport for a block starting now.
    pub fn current(&self) -> clap_event_transport {
        let bpm = self.tempo();
        let beats = if self.source == ClockSource::MidiClock {
            // The last pulse's position, moved on at the estimated tempo but never past the next expected pulse.
            let last = self.pulses.max(0) as f64 / PULSES_PER_BEAT;
            let elapsed = if self.playing() { (self.now - self.last_pulse) as f64 / self.rate * bpm / 60.0 } else { 0.0 };
            last + elapsed.clamp(0.0, 1.0 / PULSES_PER_BEAT)
        } else {
            self.anchor_beats + (self.position - self.anchor_sample) as f64 / self.rate * bpm / 60.0
        };
        let seconds = if self.source == ClockSource::Internal { self.position as f64 / self.rate } else { beats * 60.0 / bpm };
        let bar = (beats / f64::from(self.tsig_num)).floor() as i32;
        clap_event_transport {
            header: clap_event_header {
                size: std::mem::size_of::<clap_event_transport>() as u32,
                time: 0,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_TRANSPORT,
                flags: 0,
            },
            flags: CLAP_TRANSPORT_HAS_TEMPO
                | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
                | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
                | CLAP_TRANSPORT_HAS_TIME_SIGNATURE
                | if self.playing() { CLAP_TRANSPORT_IS_PLAYING } else { 0 },
            song_pos_beats: (beats * CLAP_BEATTIME_FACTOR as f64).round() as i64,
            song_pos_seconds: (seconds * CLAP_SECTIME_FACTOR as f64).round() as i64,
            tempo: bpm,
            tempo_inc: self.tempo_inc(),
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: i64::from(bar) * i64::from(self.tsig_num) * CLAP_BEATTIME_FACTOR,
            bar_number: bar,
            tsig_num: self.tsig_num,
            tsig_denom: self.tsig_den,
        }
    }

    /// Time moved on by one block.
    pub fn advance(&mut self, frames: u32) {
        self.now += i64::from(frames);
        if self.source != ClockSource::Internal {
            return;
        }
        if self.playing {
            if self.ramping {
                // The beats the block adds at the tempo it starts at; the anchor moves to the block's end.
                self.anchor_beats += f64::from(frames) / self.rate * self.tempo / 60.0;
                self.position += i64::from(frames);
                self.anchor_sample = self.position;
            } else {
                self.position += i64::from(frames);
            }
        }
        self.step_ramp(frames);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn beats_follow_tempo_and_ramps() {
        let mut t = Transport::new(48000.0, 120.0);
        t.advance(48000); // a second at 120: two beats
        assert_eq!(t.current().song_pos_beats, 2 * CLAP_BEATTIME_FACTOR);
        t.set_tempo(60.0);
        t.advance(48000); // and one more at 60
        assert_eq!(t.current().song_pos_beats, 3 * CLAP_BEATTIME_FACTOR);
        t.ramp_tempo(120.0, 1.0, TempoCurve::Linear);
        t.advance(24000);
        assert_eq!(t.tempo(), 90.0);
        t.set_clock_source(ClockSource::MidiClock); // a ramp cut short lands on its target
        t.set_clock_source(ClockSource::Internal);
        assert_eq!(t.tempo(), 120.0);
    }
}
