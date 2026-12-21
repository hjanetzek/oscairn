// SPDX-License-Identifier: AGPL-3.0-or-later
//! The pure MIDI monitor logic from `tools/midi-monitor/midi_monitor.cpp`.
//!
//! `describe` keeps the monitor's display representation, rather than the CLAP
//! representation in `midi_block`: it includes every controller message and
//! SysEx, and leaves real-time bytes out. `MidiStream` splits device input
//! before these functions are called.

use std::collections::{BTreeMap, BTreeSet};

/// One message as the monitor displays it. `number` is -1 when there is none;
/// `channel` is zero for SysEx and one-based for channel messages.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Event {
    pub port: String,
    pub channel: i32,
    pub event_type: &'static str,
    pub number: i32,
    pub value: i64,
}

impl Event {
    fn new(port: &str, channel: i32, event_type: &'static str, number: i32, value: i64) -> Self {
        Event { port: port.to_string(), channel, event_type, number, value }
    }
}

/// Describes one complete MIDI message, or returns `None` for real-time and
/// other messages the monitor does not show. Missing data bytes have the same
/// zero value as the C++ monitor's `one` and `two` locals.
/// The status cases and the 8192 pitch-bend center are `midi_monitor.cpp:39-46`.
pub fn describe(port: &str, bytes: &[u8]) -> Option<Event> {
    let status = *bytes.first()?;
    let kind = status & 0xF0;
    let one = bytes.get(1).copied().unwrap_or(0);
    let two = bytes.get(2).copied().unwrap_or(0);
    let channel = i32::from(status & 0x0F) + 1;
    match kind {
        0x90 if two != 0 => Some(Event::new(port, channel, "note-on", i32::from(one), i64::from(two))),
        0x80 | 0x90 => Some(Event::new(port, channel, "note-off", i32::from(one), i64::from(two))),
        0xB0 => Some(Event::new(port, channel, "cc", i32::from(one), i64::from(two))),
        0xE0 => {
            let bend = (i64::from(one) | (i64::from(two) << 7)) - 8192;
            Some(Event::new(port, channel, "pitch-bend", -1, bend))
        }
        0xA0 => Some(Event::new(port, channel, "poly-pressure", i32::from(one), i64::from(two))),
        0xD0 => Some(Event::new(port, channel, "pressure", -1, i64::from(one))),
        0xC0 => Some(Event::new(port, channel, "program", i32::from(one), 0)),
        0xF0 if status == 0xF0 => {
            let terminator = if bytes.last() == Some(&0xF7) { 2 } else { 1 };
            let length = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
            Some(Event::new(port, 0, "sysex", -1, length - terminator))
        }
        _ => None,
    }
}

/// `snprintf` field widths count bytes, not Unicode scalar values.
/// The display buffer below intentionally keeps UTF-8 valid at its 511-byte limit.
fn pad_bytes(text: &str, width: usize) -> String {
    let padding = width.saturating_sub(text.len());
    let mut out = String::with_capacity(text.len() + padding);
    out.push_str(text);
    for _ in 0..padding {
        out.push(' ');
    }
    out
}

/// The C++ `snprintf` buffer holds 511 bytes plus a terminator. C++ may split
/// a UTF-8 code point there; Rust truncates at a code-point boundary instead.
fn display_buffer(mut text: String) -> String {
    if text.len() < 512 {
        return text;
    }
    let mut end = 511;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

/// Formats one event with the C++ monitor's byte-width fields.
pub fn line(event: &Event) -> String {
    let number = if event.number < 0 { "-".to_string() } else { event.number.to_string() };
    let port = pad_bytes(&event.port, 28);
    display_buffer(format!("{} ch {:<2} {:<13} {:<4} {}", port, event.channel, event.event_type, number, event.value))
}

#[derive(Default)]
struct Stats {
    count: u64,
    low: i64,
    high: i64,
    values: BTreeSet<i64>,
}

/// A row per `(port, channel, type, number)`, ordered like the C++ `std::map`.
#[derive(Default)]
pub struct Summary {
    rows: BTreeMap<(String, i32, &'static str, i32), Stats>,
}

impl Summary {
    pub fn add(&mut self, event: &Event) {
        let key = (event.port.clone(), event.channel, event.event_type, event.number);
        let stats = self.rows.entry(key).or_default();
        if stats.count == 0 {
            stats.low = event.value;
            stats.high = event.value;
        }
        stats.count = stats.count.saturating_add(1);
        stats.low = stats.low.min(event.value);
        stats.high = stats.high.max(event.value);
        stats.values.insert(event.value);
    }

    pub fn table(&self) -> String {
        let mut out = String::from("port                         ch type          num  count  low  high values\n");
        for ((port, channel, event_type, number), stats) in &self.rows {
            let number = if *number < 0 { "-".to_string() } else { number.to_string() };
            let port = pad_bytes(port, 28);
            let row =
                display_buffer(format!("{} {:<2} {:<13} {:<4} {:<6} {:<4} {:<4}", port, channel, event_type, number, stats.count, stats.low, stats.high));
            out.push_str(&row);
            for (shown, value) in stats.values.iter().enumerate() {
                // `midi_monitor.cpp:79` shows 24 sorted values, then ` ...`.
                if shown == 24 {
                    out.push_str(" ...");
                    break;
                }
                out.push(' ');
                out.push_str(&value.to_string());
            }
            out.push('\n');
        }
        out
    }
}

/// Runs the C++ monitor's `--self-test` checks without opening a MIDI device.
pub fn self_test() -> Result<(), String> {
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: &str| {
        if !ok {
            failures.push(what.to_string());
        }
    };
    let cc = describe("SMK37 Elite", &[0xB0, 74, 65]);
    check(cc.as_ref().is_some_and(|event| line(event) == "SMK37 Elite                  ch 1  cc            74   65"), "a CC's line");
    let bend = describe("SMK37 Elite", &[0xE0, ((8192 + 100) & 0x7F) as u8, ((8192 + 100) >> 7) as u8]);
    check(bend.as_ref().is_some_and(|event| event.event_type == "pitch-bend" && event.value == 100 && event.number == -1), "pitch bend, centered on 0");
    let pad = describe("SMK37 Elite", &[0x99, 36, 100]);
    check(pad.as_ref().is_some_and(|event| event.event_type == "note-on" && event.channel == 10 && event.number == 36 && event.value == 100), "a pad's note");
    check(describe("SMK37 Elite", &[0xF8]).is_none(), "clock is left out");
    let off = describe("SMK37 Elite", &[0x90, 36, 0]);
    check(off.as_ref().is_some_and(|event| event.event_type == "note-off"), "a note on with no velocity is a note off");
    let mut summary = Summary::default();
    for value in [1, 1, 65, 69] {
        summary.add(&Event::new("SMK37 Elite", 1, "cc", 19, value));
    }
    check(summary.table().contains("SMK37 Elite                  1  cc            19   4      1    69   1 65 69"), "a control's row: count, low, high, values");
    if failures.is_empty() {
        Ok(())
    } else {
        // main prefixes the first item; the joined string supplies the rest,
        // matching the C++ self-test's one `FAIL:` line per failed check.
        Err(failures.join("\nFAIL: "))
    }
}

#[cfg(test)]
mod tests {
    use super::{describe, line, Summary};

    #[test]
    fn cpp_reference_messages() {
        let cc = describe("SMK37 Elite", &[0xB0, 74, 65]).expect("CC");
        assert_eq!(line(&cc), "SMK37 Elite                  ch 1  cc            74   65");
        let bend = describe("SMK37 Elite", &[0xE0, ((8192 + 100) & 0x7F) as u8, ((8192 + 100) >> 7) as u8]).expect("bend");
        assert_eq!((bend.event_type, bend.value, bend.number), ("pitch-bend", 100, -1));
        let pad = describe("SMK37 Elite", &[0x99, 36, 100]).expect("pad");
        assert_eq!((pad.event_type, pad.channel, pad.number, pad.value), ("note-on", 10, 36, 100));
        assert!(describe("SMK37 Elite", &[0xF8]).is_none());
        let off = describe("SMK37 Elite", &[0x90, 36, 0]).expect("release");
        assert_eq!(off.event_type, "note-off");
        let low_bend = describe("p", &[0xE0, 0, 0]).expect("low bend");
        assert_eq!(low_bend.value, -8192);
        let high_bend = describe("p", &[0xE0, 127, 127]).expect("high bend");
        assert_eq!(high_bend.value, 8191);
        let explicit_off = describe("p", &[0x80, 36, 127]).expect("explicit release");
        assert_eq!((explicit_off.event_type, explicit_off.value), ("note-off", 127));
    }

    #[test]
    fn summary_matches_the_cpp_row() {
        let mut summary = Summary::default();
        for value in [1, 1, 65, 69] {
            let event = describe("SMK37 Elite", &[0xB0, 19, value as u8]).expect("CC");
            summary.add(&event);
        }
        let table = summary.table();
        assert!(table.contains("SMK37 Elite                  1  cc            19   4      1    69   1 65 69"), "{table}");
    }

    #[test]
    fn empty_short_sysex_and_channel_edges() {
        assert!(describe("p", &[]).is_none());
        assert!(describe("p", &[0xF8, 0xFA, 0xFF]).is_none());
        let short = describe("p", &[0xC0]).expect("missing program data is zero");
        assert_eq!((short.event_type, short.number, short.value), ("program", 0, 0));
        let last_channel = describe("p", &[0x9F, 127, 127]).expect("last channel");
        assert_eq!((last_channel.channel, last_channel.number, last_channel.value), (16, 127, 127));
        let sysex = describe("p", &[0xF0, 1, 2, 0xF7]).expect("SysEx");
        assert_eq!((sysex.channel, sysex.value), (0, 2));
        let unterminated = describe("p", &[0xF0, 1]).expect("unterminated SysEx");
        assert_eq!(unterminated.value, 1);
        let poly = describe("p", &[0xA0, 36, 127]).expect("poly pressure");
        assert_eq!((poly.event_type, poly.number, poly.value), ("poly-pressure", 36, 127));
        let pressure = describe("p", &[0xD0, 127]).expect("channel pressure");
        assert_eq!((pressure.event_type, pressure.value), ("pressure", 127));
        let program = describe("p", &[0xC0, 127]).expect("program");
        assert_eq!((program.event_type, program.number), ("program", 127));
        let cc_zero = describe("p", &[0xB0, 0, 0]).expect("zero CC");
        assert_eq!((cc_zero.number, cc_zero.value), (0, 0));
    }

    #[test]
    fn summary_sorts_rows_and_limits_values() {
        let mut summary = Summary::default();
        for value in 0..30 {
            summary.add(&describe("p", &[0xB0, 1, value]).expect("CC"));
        }
        summary.add(&describe("a", &[0xB0, 2, 0]).expect("CC"));
        let table = summary.table();
        let rows: Vec<_> = table.lines().skip(1).collect();
        assert_eq!(rows.len(), 2, "{table}");
        assert!(rows[0].starts_with('a') && rows[1].starts_with('p'), "{table}");
        assert!(table.contains(" 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 ..."), "{table}");
        assert!(!rows[1].contains(" 24"), "values after the first 24 are elided");
    }
    #[test]
    fn non_ascii_port_names_use_byte_widths() {
        let event = describe("é", &[0xB0, 1, 2]).expect("CC");
        // C++ %-28s counts the two UTF-8 bytes in é, leaving 26 spaces.
        let padded = format!("é{}", " ".repeat(26));
        assert!(line(&event).starts_with(&format!("{padded} ch")));

        let mut summary = Summary::default();
        summary.add(&event);
        let table = summary.table();
        let row = table.lines().nth(1).expect("summary row");
        assert!(row.starts_with(&format!("{padded} 1")), "{row}");

        // 26 ASCII bytes plus é is exactly the 28-byte field width.
        let exact = "abcdefghijklmnopqrstuvwxyzé";
        let event = describe(exact, &[0xB0, 1, 2]).expect("CC");
        assert!(line(&event).starts_with(&format!("{exact} ch")));
    }
}
