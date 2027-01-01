// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC drivenbymoss (draft), step 2: the library's recorded Maschine Mk2 sessions replayed through
//! Oscairn's [`Instance`], as the library's own replay test plays them through its `App`
//! (drivenbymoss-rust's tests/conformance_replay.rs, whose recording format this reads).
//!
//! A recording (`*-rust.rec`, written by the library's Bitwig extension) holds everything that went
//! into the controller and came out: model lines, ticks, MIDI in and out, settings, commands. The
//! replay feeds the inputs at their recorded times and checks:
//!
//! - after each input, the instance asked for the same commands, MIDI out, notes and note input
//!   tables as recorded, as sets (the order within one call may differ);
//! - at the end marker, the LEDs are the Java version's (`*-java.leds`), but for its known
//!   differences (`*-java.known`).
//!
//! The recordings are the pinned commit's ([`LIBRARY_COMMIT`]): in cargo's git checkout of it, or
//! in the folder `OSCAIRN_DBM_REPLAY_DIR` names. Not finding them fails the test.
#![cfg(feature = "drivenbymoss")]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use drivenbymoss::backend::BackendCall;
use drivenbymoss::protocol::{Arg, Legacy};
use oscairn_control::drivenbymoss::{Instance, LIBRARY_COMMIT};

/// How the conformance runner keyed system exclusive messages (the first line of a LED file).
const SYSEX_KEY_BYTES: &str = "#sysex_key_bytes";

struct Event {
    time_ms: f64,
    kind: String,
    fields: Vec<String>,
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn parse(path: &Path) -> Vec<Event> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let mut parts = line.split('\t');
            let time_ms = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
            let kind = parts.next().unwrap_or("").to_owned();
            Event { time_ms, kind, fields: parts.map(unescape).collect() }
        })
        .collect()
}

/// What came out of the controller, in the recording: the events the replay compares.
fn is_output(kind: &str) -> bool {
    matches!(kind, "noArg" | "string" | "strings" | "int" | "double" | "delay" | "enable" | "out" | "raw" | "filters" | "keys" | "velocities")
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

/// Doubles compared with 6 fraction digits (Java's and Rust's formatting differ).
fn double(text: &str) -> String {
    text.parse::<f64>().map_or_else(|_| text.to_owned(), |v| format!("{v:.6}"))
}

fn recorded(event: &Event) -> String {
    let mut fields = event.fields.clone();
    if event.kind == "double" {
        if let Some(last) = fields.last_mut() {
            *last = double(last);
        }
    }
    format!("{} {}", event.kind, fields.join(" ")).trim_end().to_owned()
}

/// A call of the instance in the recording's form; none for what the recorder leaves out.
fn replayed(call: &BackendCall) -> Option<String> {
    let line = match call {
        BackendCall::Command(cmd) => {
            let cmd = cmd.cmd();
            let Legacy { processor, command, arg } = cmd.legacy();
            let p = processor.id();
            match arg {
                Arg::None => format!("noArg {p} {command}"),
                Arg::Str(v) => format!("string {p} {command} {v}"),
                Arg::Strs(v) => format!("strings {p} {command} {}", v.join(" ")),
                Arg::Int(v) => format!("int {p} {command} {v}"),
                Arg::Double(v) => format!("double {p} {command} {v:.6}"),
                Arg::Delay => format!("delay {p}"),
                Arg::Enable(e) => format!("enable {p} {}", u8::from(e)),
            }
        }
        BackendCall::SendMidi(0, data) if !data.is_empty() => format!("out {}", hex(data)),
        BackendCall::Midi(0, status, d1, d2) => format!("raw {}", hex(&[*status as u8, *d1 as u8, *d2 as u8])),
        BackendCall::NoteInputFilters(0, i, f) => format!("filters {i} {}", f.join(" ")),
        BackendCall::KeyTranslation(0, i, t) => format!("keys {i} {}", t.iter().map(i32::to_string).collect::<Vec<_>>().join(" ")),
        BackendCall::VelocityTranslation(0, i, t) => format!("velocities {i} {}", t.iter().map(i32::to_string).collect::<Vec<_>>().join(" ")),
        _ => return None,
    };
    Some(line.trim_end().to_owned())
}

/// The LED state as the conformance runner keeps it: the last value per status and data 1; a
/// system exclusive message per its first `key_bytes` bytes, or per all but its last data byte.
fn update_leds(leds: &mut BTreeMap<String, String>, data: &[u8], key_bytes: usize) {
    if data.first() == Some(&0xF0) && key_bytes > 0 && key_bytes < data.len() {
        leds.insert(hex(&data[..key_bytes]), hex(&data[key_bytes..data.len() - 1]));
    } else if data.first() == Some(&0xF0) && data.len() >= 2 {
        leds.insert(hex(&data[..data.len() - 2]), format!("{:02X}", data[data.len() - 2]));
    } else if data.len() == 3 {
        leds.insert(hex(&data[..2]), format!("{:02X}", data[2]));
    }
}

/// The runner's patterns (`fnmatch`: `*`, `?`, `[...]`).
fn glob(pattern: &[char], text: &[char]) -> bool {
    match pattern.first() {
        None => text.is_empty(),
        Some('*') => (0..=text.len()).any(|i| glob(&pattern[1..], &text[i..])),
        Some('?') => !text.is_empty() && glob(&pattern[1..], &text[1..]),
        Some('[') => {
            let Some(end) = pattern.iter().position(|&c| c == ']') else { return false };
            !text.is_empty() && pattern[1..end].contains(&text[0]) && glob(&pattern[end + 1..], &text[1..])
        }
        Some(&c) => text.first() == Some(&c) && glob(&pattern[1..], &text[1..]),
    }
}

fn pairs(path: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.to_owned(), b.to_owned())))
        .collect()
}

/// The pinned commit's Maschine Mk2 recordings: `OSCAIRN_DBM_REPLAY_DIR`, else cargo's git
/// checkout of the commit (`$CARGO_HOME/git/checkouts/drivenbymoss-rust-*/<commit>/`).
fn recordings_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OSCAIRN_DBM_REPLAY_DIR") {
        return PathBuf::from(dir);
    }
    let cargo_home = std::env::var("CARGO_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cargo"));
    let checkouts = cargo_home.join("git/checkouts");
    let short = &LIBRARY_COMMIT[..7];
    let found = std::fs::read_dir(&checkouts)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("drivenbymoss-rust-"))
        .map(|e| e.path().join(short).join("tests/conformance/maschine_mk2/replay"))
        .find(|p| p.is_dir());
    found.unwrap_or_else(|| {
        panic!(
            "the Maschine Mk2 recordings of drivenbymoss-rust {short} are not in {}: set OSCAIRN_DBM_REPLAY_DIR to its tests/conformance/maschine_mk2/replay",
            checkouts.display()
        )
    })
}

/// One recording replayed through an [`Instance`]: the problems found, none when it plays as
/// recorded.
fn replay(path: &Path) -> Vec<String> {
    let events = parse(path);
    let init = events.iter().find(|e| e.kind == "init").expect("an init event");
    let (uuid, host) = (init.fields[0].clone(), init.fields.get(1).cloned().unwrap_or_default());

    // The controller's configuration files as recorded, in a folder of the replay's own.
    let dir = std::env::temp_dir().join(format!("oscairn-dbm-replay-{}-{}", std::process::id(), path.file_stem().unwrap().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in events.iter().filter(|e| e.kind == "config") {
        std::fs::write(dir.join(&e.fields[0]), e.fields.get(1).map_or("", String::as_str)).unwrap();
    }

    let mut instance = Instance::new(&uuid, &dir, &host).expect("the recording's controller");
    let stem = path.file_stem().unwrap().to_string_lossy().to_string();
    let java = path.with_file_name(format!("{}-java.leds", stem.trim_end_matches("-rust")));
    let key_bytes = pairs(&java).iter().find(|(k, _)| k == SYSEX_KEY_BYTES).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);

    let mut problems = Vec::new();
    let (mut expected, mut actual) = (Vec::<String>::new(), Vec::<String>::new());
    let mut leds = BTreeMap::new();
    let mut leds_at_end = None;
    let mut last = String::from("the start of the recording");
    let compare = |expected: &mut Vec<String>, actual: &mut Vec<String>, after: &str, problems: &mut Vec<String>| {
        expected.sort();
        expected.dedup();
        actual.sort();
        actual.dedup();
        if expected != actual && problems.len() < 20 {
            let missing: Vec<_> = expected.iter().filter(|e| !actual.contains(e)).take(5).collect();
            let extra: Vec<_> = actual.iter().filter(|a| !expected.contains(a)).take(5).collect();
            problems.push(format!("after {after}: missing {missing:?}, unexpected {extra:?}"));
        }
        expected.clear();
        actual.clear();
    };
    let take = |instance: &mut Instance, actual: &mut Vec<String>, leds: &mut BTreeMap<String, String>| {
        for call in instance.take_calls() {
            if let BackendCall::SendMidi(0, data) = &call {
                update_leds(leds, data, key_bytes);
            }
            actual.extend(replayed(&call));
        }
    };

    for event in &events {
        if is_output(&event.kind) {
            expected.push(recorded(event));
            continue;
        }
        if !matches!(event.kind.as_str(), "documentSettings" | "setting" | "start" | "model" | "tick" | "in" | "mark" | "handled") {
            continue;
        }
        // What the last input asked is complete.
        take(&mut instance, &mut actual, &mut leds);
        compare(&mut expected, &mut actual, &last, &mut problems);

        instance.set_time(Duration::from_secs_f64(event.time_ms / 1000.0));
        last = format!("{} at {} ms", event.kind, event.time_ms);
        match event.kind.as_str() {
            "documentSettings" => instance.set_document_settings(&event.fields[0]),
            "setting" => instance.set_setting(event.fields[0].parse().unwrap_or(-1), event.fields.get(1).map_or("", String::as_str)),
            "start" => instance.start(),
            "handled" => {
                let words = event.fields.first().map_or(Vec::new(), |f| f.split(' ').filter_map(|w| u64::from_str_radix(w, 16).ok()).collect());
                instance.set_handled_commands(Some(words));
            }
            "model" => instance.update_model(&event.fields[0]),
            "tick" => instance.tick(),
            "in" => {
                let data: Vec<u8> = event.fields[0].split(' ').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect();
                instance.midi_in(&data);
            }
            "mark" if event.fields.first().is_some_and(|f| f == "end") => leds_at_end = Some(leds.clone()),
            _ => {}
        }
        if let Some(why) = instance.failed() {
            problems.push(format!("after {last}: {why}"));
            break;
        }
    }
    take(&mut instance, &mut actual, &mut leds);
    compare(&mut expected, &mut actual, &last, &mut problems);

    // The Java version's LEDs at the end marker, but for its known differences.
    if let (Some(leds), true) = (leds_at_end, java.exists()) {
        let known: Vec<Vec<char>> = pairs(&java.with_extension("known")).into_iter().map(|(p, _)| p.chars().collect()).collect();
        for (key, value) in pairs(&java).into_iter().filter(|(k, _)| k != SYSEX_KEY_BYTES) {
            let id: Vec<char> = format!("leds {key}").chars().collect();
            if leds.get(&key) != Some(&value) && !known.iter().any(|p| glob(p, &id)) {
                problems.push(format!("LED {key}: Java {value}, here {:?}", leds.get(&key)));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    problems
}

fn recording(name: &str) -> PathBuf {
    let path = recordings_dir().join(format!("native_instruments_maschine_mk2-{name}-rust.rec"));
    assert!(path.is_file(), "no recording {}", path.display());
    path
}

#[test]
fn the_maschine_mk2_pad_modes_session_replays_as_recorded() {
    let problems = replay(&recording("pad_modes"));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_maschine_mk2_global_buttons_session_replays_as_recorded() {
    let problems = replay(&recording("global"));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_pinned_commit_is_cargo_tomls() {
    let manifest = include_str!("../Cargo.toml");
    assert!(manifest.contains(&format!("rev = \"{LIBRARY_COMMIT}\"")), "Cargo.toml pins drivenbymoss-rust at {LIBRARY_COMMIT}");
}
