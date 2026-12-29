// SPDX-License-Identifier: AGPL-3.0-or-later
#![allow(clippy::indexing_slicing)]
//! The engine's JACK MIDI ports as MIDI endpoints of their own kind (RFC jack-audio-and-midi, step 2): a part's `jack`
//! device rule takes every JACK MIDI input, or those its pattern names, and no USB device or app source; the rule is kept
//! in a Performance file, and `session.status` lists the ports with kind `jack`. Its own test binary: the environment and
//! the data folder are the process's.
mod common;
use common::*;
use oscairn_control::session::{resolve_devices, ChainPlace, DeviceRule, EndpointKind, MidiEndpoint, PartInput, DEVICE_MATCHES, DEVICE_RULE_KINDS};
use oscairn_control::json::Value;
use oscairn_control::JsonRpc;
use oscairn_engine_core::Event;

const GAIN: u32 = 7;
const SYNTH: &str = "org.kick.test.synth";

fn rule(kind: &str, matching: &str, pattern: &str) -> DeviceRule {
    let at = |list: &[&str], name: &str| list.iter().position(|n| *n == name).unwrap_or(usize::MAX);
    let mut r = DeviceRule::default();
    (r.kind, r.matching, r.pattern) = (at(&DEVICE_RULE_KINDS, kind), at(&DEVICE_MATCHES, matching), pattern.into());
    r
}
fn endpoint(kind: EndpointKind, source: u8, name: &str) -> MidiEndpoint {
    MidiEndpoint { kind, source, name: name.into(), port: 0 }
}
fn near(a: f32, b: f64) -> bool {
    (f64::from(a) - b).abs() < 1e-6
}
/// A block with one note from `source`; the left channel's last sample.
fn play(s: &mut Rig, on: bool, key: u8, source: u8) -> Res<f32> {
    let e = [Event::midi(if on { 0x90 } else { 0x80 }, key, if on { 127 } else { 0 }, 0)];
    s.service()?;
    let (mut l, mut r) = (vec![0f32; FRAMES], vec![0f32; FRAMES]);
    assert!(forbid_allocation(|| s.audio.process_with(&[], &[l.as_mut_ptr(), r.as_mut_ptr()], FRAMES as u32, &e, &[], &[source])), "render with sources");
    Ok(l[FRAMES - 1])
}

#[test]
fn a_jack_rule_chooses_jack_inputs_only_and_its_pattern_narrows() {
    let table = [
        endpoint(EndpointKind::Usb, 1, "zynthian:midi_out"),
        endpoint(EndpointKind::Jack, 2, "zynthian:midi_out"),
        endpoint(EndpointKind::Jack, 3, "a2j:KeyStep"),
        endpoint(EndpointKind::App, 63, "zynthian:midi_out"),
    ];
    let mask = |rules: Vec<DeviceRule>| resolve_devices(&rules, &table);
    assert_eq!(mask(vec![rule("jack", "contains", "")]), 1 << 2 | 1 << 3, "every JACK MIDI input, no USB device or app source");
    assert_eq!(mask(vec![rule("jack", "contains", "ZYNTHIAN")]), 1 << 2, "a pattern narrows by name, ignoring case");
    assert_eq!(mask(vec![rule("jack", "regex", "^a2j:")]), 1 << 3, "by a regular expression");
    assert_eq!(mask(vec![rule("jack", "equals", "a2j")]), 0, "equals is the whole name");
    assert_eq!(mask(vec![rule("usb", "contains", "")]), 1 << 1, "a usb rule never takes a JACK input");
    assert_eq!(mask(vec![rule("usbNamed", "contains", "zynthian")]), 1 << 1, "nor a usbNamed rule");
    assert_eq!(mask(vec![rule("external", "contains", "")]), 0b1110 | 1 << 63, "a JACK input is external");
    assert!(rule("jack", "contains", "").valid(), "a jack rule needs no pattern");
}

#[test]
fn session_status_lists_jack_ports_as_kind_jack() -> Res {
    let _home = Home::new("jack-status")?;
    let mut s = session(FRAMES)?;
    s.set_midi_inputs(vec![endpoint(EndpointKind::Jack, 1, "midi_in")]);
    s.set_midi_outputs(vec![endpoint(EndpointKind::Jack, 1, "midi_out")]);
    let mut rpc = JsonRpc::new();
    let status = result("session.status", &ask(&mut rpc, &mut s, "session.status", "{}"))?;
    let kinds = |list: &str| -> Vec<(String, String)> {
        match status.member(list) {
            Some(Value::Array(l)) => l.iter().map(|e| (text(e, "name"), text(e, "kind"))).collect(),
            _ => Vec::new(),
        }
    };
    assert_eq!(kinds("midiInputs"), [("midi_in".to_owned(), "jack".to_owned())]);
    assert_eq!(kinds("midiOutputs"), [("midi_out".to_owned(), "jack".to_owned())]);
    Ok(())
}
fn text(v: &Value, key: &str) -> String {
    match v.member(key) {
        Some(Value::String(t)) => t.clone(),
        _ => String::new(),
    }
}

#[test]
fn a_part_with_a_jack_rule_hears_jack_inputs_and_keeps_the_rule_in_its_performance() -> Res {
    let Some([fixture]) = fixtures(["OSCAIRN_TEST_FIXTURE_V1"]) else { return Ok(()) };
    let home = Home::new("jack-part")?;
    place("", 0);
    let mut s = session(FRAMES)?;
    let (inside, outside) = (s.add("inside", &fixture, SYNTH)?, s.add("outside", &fixture, SYNTH)?);
    s.set_parameter(inside, GAIN, 0.25)?;
    s.set_parameter(outside, GAIN, 0.5)?;
    s.set_midi_inputs(vec![endpoint(EndpointKind::Usb, 4, "midi_in"), endpoint(EndpointKind::Jack, 5, "midi_in"), endpoint(EndpointKind::Jack, 6, "seq_in")]);
    let jack = s.add_part("JACK", PartInput { devices: vec![rule("jack", "contains", "")], ..PartInput::default() }, None)?;
    let named = s.add_part("Named", PartInput { devices: vec![rule("jack", "equals", "seq_in")], ..PartInput::default() }, None)?;
    s.insert_into_part(jack, 0, inside, ChainPlace::default())?;
    s.insert_into_part(named, 0, outside, ChainPlace::default())?;
    s.commit()?;
    block(&mut s, FRAMES)?;
    let heard = play(&mut s, true, 60, 5)?;
    assert!(near(heard, 0.25), "a JACK input plays the jack part only: {heard}");
    play(&mut s, false, 60, 5)?;
    let heard = play(&mut s, true, 62, 6)?;
    assert!(near(heard, 0.75), "the named JACK input plays both: {heard}");
    play(&mut s, false, 62, 6)?;
    let heard = play(&mut s, true, 64, 4)?;
    assert!(near(heard, 0.0), "a USB device of the same name plays neither: {heard}");
    play(&mut s, false, 64, 4)?;
    // Saved, and opened on another setup whose JACK ports are numbered otherwise.
    let saved = home.path("jack");
    s.save_performance(&saved)?;
    let file = std::fs::read_to_string(std::path::Path::new(&saved).join("performance.json")).map_err(|e| e.to_string())?;
    assert!(file.replace(' ', "").contains(r#""kind":"jack""#), "saved as kind jack: {file}");
    let mut t = session(FRAMES)?;
    t.set_midi_inputs(vec![endpoint(EndpointKind::Jack, 9, "seq_in")]);
    t.load_performance(&saved, false)?;
    assert_eq!(t.parts()[0].input.devices, s.parts()[0].input.devices, "the jack rule round-trips");
    assert_eq!(t.parts()[1].input.devices, s.parts()[1].input.devices, "and the named one");
    block(&mut t, FRAMES)?;
    let heard = play(&mut t, true, 62, 9)?;
    assert!(near(heard, 0.75), "the JACK input there plays both: {heard}");
    play(&mut t, false, 62, 9)?;
    Ok(())
}
