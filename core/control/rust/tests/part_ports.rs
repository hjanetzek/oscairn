// SPDX-License-Identifier: AGPL-3.0-or-later
#![allow(clippy::indexing_slicing)]
//! A part's own ports (RFC jack-audio-and-midi, draft: a zynthian chain per Oscairn part): `parts.add {jack}` takes a slot
//! of the host's pool and plays the part to its output port, taking notes from its MIDI input alone; `parts.jack` sets,
//! changes and clears them; a part gone by any way lets its slot go; refusals leave nothing half done. The host is a fake
//! pool that records what it is asked. Its own test binary: the environment and the data folder are the process's.
mod common;
use common::*;
use oscairn_control::json::{self, Value};
use oscairn_control::session::{DeviceRule, OpenedPorts, PartPortNames, PartPorts, NO_PART_PORTS};
use oscairn_control::{JsonRpc, Session};
use oscairn_engine_core::graph::Port;
use std::sync::{Arc, Mutex};

const SLOTS: usize = 4;
const FIRST_PORT: u32 = 100;

/// What the fake pool was asked, and how it answers the next open.
#[derive(Default)]
struct Log {
    calls: Vec<String>,
    fail_next: bool,
}
/// A pool of SLOTS slots; slot n's output is graph output port FIRST_PORT + n, its MIDI input "oscairn:<name>".
struct Fake(Arc<Mutex<Log>>);
impl PartPorts for Fake {
    fn slots(&self) -> usize {
        SLOTS
    }
    fn open(&mut self, slot: usize, names: &PartPortNames) -> Result<OpenedPorts, String> {
        let mut log = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        log.calls.push(format!("open {slot} {} {} {}", names.midi_in, names.outputs[0], names.outputs[1]));
        if std::mem::take(&mut log.fail_next) {
            return Err("jack refused the port".into());
        }
        let port = FIRST_PORT + slot as u32;
        Ok(OpenedPorts {
            output: (!names.outputs[0].is_empty()).then_some(port),
            midi_in: (!names.midi_in.is_empty()).then(|| format!("oscairn:{}", names.midi_in)),
        })
    }
    fn close(&mut self, slot: usize) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).calls.push(format!("close {slot}"));
    }
}

/// A Session whose layout has the main output 0 and the pool's ports FIRST_PORT.. (2 channels each), with the fake pool.
fn rig() -> Res<(Rig, Arc<Mutex<Log>>)> {
    let folders = session(FRAMES)?.bundled_plugins().to_vec();
    let outputs = std::iter::once(0).chain((0..SLOTS as u32).map(|n| FIRST_PORT + n)).map(|id| Port { id, channels: 2 }).collect();
    let mut s = Session::with_layout(48000.0, FRAMES as u32, vec![Port { id: 0, channels: 2 }], outputs)?;
    s.set_bundled_plugins(folders);
    let audio = s.take_audio().ok_or("no audio half")?;
    let log = Arc::new(Mutex::new(Log::default()));
    s.set_part_ports(Some(Box::new(Fake(log.clone()))));
    Ok((Rig { audio, s }, log))
}
/// The calls since the last look.
fn calls(log: &Arc<Mutex<Log>>) -> Vec<String> {
    std::mem::take(&mut log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).calls)
}
fn call(rpc: &mut JsonRpc, s: &mut Session, method: &str, params: &str) -> Res<Value> {
    result(method, &ask(rpc, s, method, params))
}
/// A refusal's message.
fn refusal(rpc: &mut JsonRpc, s: &mut Session, method: &str, params: &str) -> String {
    let reply = ask(rpc, s, method, params);
    json::parse(reply.as_bytes())
        .and_then(|r| r.member("error").and_then(|e| e.member("message")).and_then(text).map(str::to_owned))
        .unwrap_or_else(|| format!("not refused: {reply}"))
}
/// A string's text.
fn text(v: &Value) -> Option<&str> {
    match v {
        Value::String(t) => Some(t),
        _ => None,
    }
}
fn jack(midi: &str, left: &str, right: &str) -> String {
    format!(r#"{{"midiIn":{},"outputs":[{},{}]}}"#, json::quote(midi), json::quote(left), json::quote(right))
}
fn add(rpc: &mut JsonRpc, s: &mut Session, name: &str, ports: &str) -> Res<Value> {
    call(rpc, s, "parts.add", &format!(r#"{{"name":"{name}","jack":{ports}}}"#))
}
fn part_id(v: &Value) -> Res<u32> {
    Ok(number(v, "part")? as u32)
}
fn the_part(s: &Session, id: u32) -> Res<oscairn_control::session::Part> {
    s.parts().iter().find(|p| p.id == id).cloned().ok_or_else(|| format!("no part {id}"))
}
fn pool(rpc: &mut JsonRpc, s: &mut Session) -> Res<(f64, f64)> {
    let status = call(rpc, s, "session.status", "{}")?;
    let pool = status.member("partPorts").ok_or("no partPorts")?;
    Ok((number(pool, "slots")?, number(pool, "free")?))
}

#[test]
fn parts_add_with_jack_opens_a_slot_and_plays_the_part_through_it() -> Res {
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    let reply = add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?;
    let id = part_id(&reply)?;
    let opened = reply.member("jack").ok_or("no jack in the reply")?;
    assert_eq!(number(opened, "port")?, f64::from(FIRST_PORT));
    assert_eq!(opened.member("midiIn").and_then(text), Some("oscairn:keys_in"));
    assert_eq!(calls(&log), ["open 0 keys_in keys_l keys_r"]);
    let part = the_part(&s, id)?;
    assert_eq!((part.output, part.bus), (FIRST_PORT, 0), "it plays to its slot's port");
    assert_eq!(part.input.devices, vec![DeviceRule::jack("oscairn:keys_in")], "it takes notes from its MIDI input alone");
    assert_eq!(part.input.devices[0].kind, 8, "of the kind jack");
    assert_eq!(part.input.devices[0].matching, 0, "equals");
    // The second takes the next slot; graph.get and session.status say so.
    let bass = part_id(&add(&mut rpc, &mut s, "Bass", &jack("bass_in", "bass_l", "bass_r"))?)?;
    assert_eq!(the_part(&s, bass)?.output, FIRST_PORT + 1);
    assert_eq!(calls(&log), ["open 1 bass_in bass_l bass_r"]);
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    assert!(calls(&log).is_empty(), "a commit keeps the slots of parts that use them");
    let graph = call(&mut rpc, &mut s, "graph.get", "{}")?;
    let Some(Value::Array(parts)) = graph.member("parts") else { return Err("no parts".into()) };
    let keys = parts[0].member("jack").ok_or("no jack in graph.get")?;
    assert_eq!(number(keys, "port")?, f64::from(FIRST_PORT));
    let names = keys.member("names").ok_or("no names")?;
    assert_eq!(names.member("midiIn").and_then(text), Some("keys_in"));
    assert_eq!(format!("{:?}", names.member("outputs")), format!("{:?}", Some(json::parse(br#"["keys_l","keys_r"]"#).ok_or("")?)));
    assert_eq!(pool(&mut rpc, &mut s)?, (SLOTS as f64, (SLOTS - 2) as f64));
    // A part of its own outputs alone takes notes from every input; one of a MIDI input alone plays to the main output.
    let pad = part_id(&add(&mut rpc, &mut s, "Pad", &jack("", "pad_l", "pad_r"))?)?;
    assert_eq!((the_part(&s, pad)?.output, the_part(&s, pad)?.input.devices.len()), (FIRST_PORT + 2, 0));
    let midi = part_id(&add(&mut rpc, &mut s, "Midi", &jack("midi_only", "", ""))?)?;
    assert_eq!(the_part(&s, midi)?.output, 0);
    assert_eq!(the_part(&s, midi)?.input.devices, vec![DeviceRule::jack("oscairn:midi_only")]);
    s.service()?;
    assert_eq!(calls(&log), ["open 2  pad_l pad_r", "open 3 midi_only  "], "a tick lets none go");
    Ok(())
}

#[test]
fn names_in_use_a_full_pool_and_bad_names_are_refused_with_nothing_left() -> Res {
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?;
    calls(&log);
    let parts = s.parts().len();
    let mut refused = |s: &mut Rig, params: String, says: &str| {
        let message = refusal(&mut rpc, s, "parts.add", &params);
        assert!(message.contains(says), "{params}: {message}");
        assert_eq!(s.parts().len(), parts, "{params}: no part added");
    };
    for (ports, says) in [
        (jack("keys_in", "a", "b"), "in use by part 1"),
        (jack("x", "KEYS_L", "b"), "in use by part 1"), // a device rule matches ignoring case
        (jack("a:b", "l", "r"), "no ':'"),
        (jack("a\u{1}", "l", "r"), "no control characters"),
        (jack(&"n".repeat(65), "l", "r"), "1 to 64 bytes"),
        (jack("", "", ""), "at least one name"),
        (jack("m", "l", ""), "both named or neither"),
        (jack("same", "same", "r"), "given twice"),
        (jack("m", "Twice", "twice"), "given twice"),
    ] {
        refused(&mut s, format!(r#"{{"jack":{ports}}}"#), says);
    }
    refused(&mut s, format!(r#"{{"jack":{},"output":0}}"#, jack("m", "l", "r")), "not with input or output");
    refused(&mut s, format!(r#"{{"jack":{},"input":{{"kind":"notes"}}}}"#, jack("m", "l", "r")), "not with input or output");
    refused(&mut s, r#"{"jack":{"midiIn":"m","outputs":["l"]}}"#.into(), "two names");
    refused(&mut s, r#"{"jack":{"midiIn":"m","outputs":["l","r"],"extra":1}}"#.into(), "");
    assert!(calls(&log).is_empty(), "nothing refused reached the host");
    // A full pool.
    for n in 1..SLOTS {
        add(&mut rpc, &mut s, "p", &jack(&format!("in{n}"), &format!("l{n}"), &format!("r{n}")))?;
    }
    calls(&log);
    let parts = s.parts().len();
    let message = refusal(&mut rpc, &mut s, "parts.add", &format!(r#"{{"jack":{}}}"#, jack("more", "ml", "mr")));
    assert!(message.contains("slots for a part's own ports is taken"), "{message}");
    assert_eq!(s.parts().len(), parts);
    assert!(calls(&log).is_empty());
    assert_eq!(pool(&mut rpc, &mut s)?, (SLOTS as f64, 0.0));
    Ok(())
}

#[test]
fn a_failing_open_or_a_port_not_in_the_layout_leaves_no_part_and_no_slot() -> Res {
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    log.lock().map_err(|e| e.to_string())?.fail_next = true;
    let message = refusal(&mut rpc, &mut s, "parts.add", &format!(r#"{{"jack":{}}}"#, jack("m", "l", "r")));
    assert!(message.contains("jack refused the port"), "{message}");
    assert!(s.parts().is_empty());
    assert_eq!(calls(&log), ["open 0 m l r"], "a refused open is no slot to close");
    // A part the Session refuses (its name too long) after its slot opened: the slot is closed again.
    let long = "n".repeat(257);
    let message = refusal(&mut rpc, &mut s, "parts.add", &format!(r#"{{"name":"{long}","jack":{}}}"#, jack("m", "l", "r")));
    assert!(message.contains("at most 256 bytes"), "{message}");
    assert!(s.parts().is_empty());
    assert_eq!(calls(&log), ["open 0 m l r", "close 0"]);
    assert_eq!(pool(&mut rpc, &mut s)?, (SLOTS as f64, SLOTS as f64));
    // A port that is not in the layout.
    s.set_part_ports(Some(Box::new(Missing(log.clone()))));
    let parts = s.parts().len();
    let message = refusal(&mut rpc, &mut s, "parts.add", &format!(r#"{{"jack":{}}}"#, jack("m2", "l2", "r2")));
    assert!(message.contains("no 2-channel graph output port"), "{message}");
    assert_eq!(s.parts().len(), parts);
    assert_eq!(calls(&log), ["open 0 m2 l2 r2", "close 0"], "the slot that opened is closed again");
    Ok(())
}
/// A pool whose ports are not the layout's.
struct Missing(Arc<Mutex<Log>>);
impl PartPorts for Missing {
    fn slots(&self) -> usize {
        1
    }
    fn open(&mut self, slot: usize, names: &PartPortNames) -> Result<OpenedPorts, String> {
        Fake(self.0.clone()).open(slot, names).map(|o| OpenedPorts { output: o.output.map(|_| 999), ..o })
    }
    fn close(&mut self, slot: usize) {
        Fake(self.0.clone()).close(slot);
    }
}

/// zynthian finds the feature by session.hello's capabilities.
#[test]
fn session_hello_lists_parts_jack() -> Res {
    let (mut s, _log) = rig()?;
    let hello = call(&mut JsonRpc::new(), &mut s, "session.hello", "{}")?;
    let Some(Value::Array(capabilities)) = hello.member("capabilities") else { return Err("no capabilities".into()) };
    assert!(capabilities.iter().any(|c| text(c) == Some("parts.jack")), "parts.jack is a capability");
    Ok(())
}

#[test]
fn without_a_pool_the_calls_that_ask_for_ports_are_refused() -> Res {
    let (mut s, _log) = rig()?;
    s.set_part_ports(None);
    let mut rpc = JsonRpc::new();
    let message = refusal(&mut rpc, &mut s, "parts.add", &format!(r#"{{"jack":{}}}"#, jack("m", "l", "r")));
    assert_eq!(message, NO_PART_PORTS);
    assert!(s.parts().is_empty());
    let id = part_id(&call(&mut rpc, &mut s, "parts.add", "{}")?)?;
    for ports in [jack("m", "l", "r"), "null".into()] {
        let message = refusal(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{ports}}}"#));
        assert_eq!(message, NO_PART_PORTS, "{ports}");
    }
    assert!(call(&mut rpc, &mut s, "session.status", "{}")?.member("partPorts").is_none(), "no pool to report");
    Ok(())
}

#[test]
fn parts_remove_closes_its_slot() -> Res {
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    let id = part_id(&add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?)?;
    add(&mut rpc, &mut s, "Bass", &jack("bass_in", "bass_l", "bass_r"))?;
    calls(&log);
    call(&mut rpc, &mut s, "parts.remove", &format!(r#"{{"part":{id}}}"#))?;
    s.service()?;
    assert_eq!(calls(&log), ["close 0"], "at the next tick, committed or not");
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    assert!(calls(&log).is_empty(), "closed once");
    // Its names are free again, and so is its slot.
    add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?;
    assert_eq!(calls(&log), ["open 0 keys_in keys_l keys_r"]);
    Ok(())
}

#[test]
fn undo_of_an_add_closes_its_slot_and_redo_does_not_open_it_again() -> Res {
    let (mut s, log) = rig()?;
    s.clear_history();
    let mut rpc = JsonRpc::new();
    let id = part_id(&add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?)?;
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    calls(&log);
    call(&mut rpc, &mut s, "edit.undo", "{}")?;
    assert!(s.parts().is_empty());
    assert_eq!(calls(&log), ["close 0"]);
    call(&mut rpc, &mut s, "edit.redo", "{}")?;
    assert_eq!(the_part(&s, id)?.output, FIRST_PORT, "the part comes back as it was");
    assert!(s.part_ports_of(id).is_none(), "but with no slot: the client asks again");
    assert!(calls(&log).is_empty());
    let opened = call(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{}}}"#, jack("keys_in", "keys_l", "keys_r")))?;
    assert_eq!(number(opened.member("jack").ok_or("no jack")?, "port")?, f64::from(FIRST_PORT));
    assert_eq!(calls(&log), ["open 0 keys_in keys_l keys_r"]);
    Ok(())
}

#[test]
fn another_performance_opened_lets_every_slot_go() -> Res {
    let _home = Home::new("part-ports-new")?;
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?;
    add(&mut rpc, &mut s, "Bass", &jack("bass_in", "bass_l", "bass_r"))?;
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    calls(&log);
    call(&mut rpc, &mut s, "performance.new", "{}")?;
    let mut closed = calls(&log);
    closed.sort();
    assert_eq!(closed, ["close 0", "close 1"]);
    assert_eq!(pool(&mut rpc, &mut s)?, (SLOTS as f64, SLOTS as f64));
    // A state loaded in place: its parts are the same ids, but not the ones that held the slots.
    let keys = part_id(&add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?)?;
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    let state = call(&mut rpc, &mut s, "performance.state", "{}")?;
    let text = state.member("state").and_then(text).ok_or("no state")?.to_owned();
    calls(&log);
    call(&mut rpc, &mut s, "performance.load", &format!(r#"{{"state":{}}}"#, json::quote(&text)))?;
    for _ in 0..200 {
        if s.loading().is_none() {
            break;
        }
        s.service()?;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.parts().iter().any(|p| p.id == keys), "the state has the part");
    assert!(s.part_ports_of(keys).is_none(), "but it holds no slot");
    assert_eq!(calls(&log), ["close 0"]);
    Ok(())
}

#[test]
fn parts_jack_sets_changes_and_clears_a_parts_ports() -> Res {
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    let other = part_id(&add(&mut rpc, &mut s, "Other", &jack("other_in", "other_l", "other_r"))?)?;
    let id = part_id(&call(&mut rpc, &mut s, "parts.add", r#"{"input":{"kind":"notes","maxNotes":8}}"#)?)?;
    calls(&log);
    let jack_of = |reply: Value| -> Res<(f64, String)> {
        let j = reply.member("jack").ok_or("no jack")?;
        Ok((number(j, "port")?, j.member("midiIn").and_then(text).unwrap_or_default().to_owned()))
    };
    // Set.
    let set = call(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{}}}"#, jack("a_in", "a_l", "a_r")))?;
    assert_eq!(jack_of(set)?, (f64::from(FIRST_PORT + 1), "oscairn:a_in".to_owned()));
    let part = the_part(&s, id)?;
    assert_eq!((part.output, part.input.devices.clone(), part.input.max_notes), (FIRST_PORT + 1, vec![DeviceRule::jack("oscairn:a_in")], 8), "its other input settings stay");
    assert_eq!(calls(&log), ["open 1 a_in a_l a_r"]);
    // The same again: as it is.
    call(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{}}}"#, jack("a_in", "a_l", "a_r")))?;
    assert!(calls(&log).is_empty());
    // Changed, keeping one of its own names: its last slot closed first.
    let changed = call(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{}}}"#, jack("a_in", "b_l", "b_r")))?;
    assert_eq!(jack_of(changed)?, (f64::from(FIRST_PORT + 1), "oscairn:a_in".to_owned()));
    assert_eq!(calls(&log), ["close 1", "open 1 a_in b_l b_r"]);
    // A change refused (another part's name) opens its last ports again.
    let message = refusal(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{}}}"#, jack("other_in", "c_l", "c_r")));
    assert!(message.contains(&format!("in use by part {other}")), "{message}");
    assert_eq!(calls(&log), ["close 1", "open 1 a_in b_l b_r"]);
    assert_eq!(the_part(&s, id)?.output, FIRST_PORT + 1);
    // So does a refused open.
    log.lock().map_err(|e| e.to_string())?.fail_next = true;
    let message = refusal(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":{}}}"#, jack("d_in", "d_l", "d_r")));
    assert!(message.contains("jack refused the port"), "{message}");
    assert_eq!(calls(&log), ["close 1", "open 1 d_in d_l d_r", "open 1 a_in b_l b_r"]);
    assert_eq!(s.part_ports_of(id).map(|(n, _)| n.outputs[0].clone()), Some("b_l".to_owned()));
    // Cleared: the main output, every input.
    let cleared = call(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":null}}"#))?;
    assert!(matches!(cleared.member("jack"), Some(Value::Null)), "{cleared:?}");
    let part = the_part(&s, id)?;
    assert_eq!((part.output, part.input.devices.len(), part.input.max_notes), (0, 0, 8));
    assert_eq!(calls(&log), ["close 1"]);
    assert!(s.part_ports_of(id).is_none());
    // A part of none: cleared, as it is.
    call(&mut rpc, &mut s, "parts.jack", &format!(r#"{{"part":{id},"jack":null}}"#))?;
    assert!(calls(&log).is_empty());
    // A part moved off its port by another edit lets its slot go at the commit.
    call(&mut rpc, &mut s, "parts.output", &format!(r#"{{"part":{other},"port":0}}"#))?;
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    assert_eq!(calls(&log), ["close 0"]);
    assert!(refusal(&mut rpc, &mut s, "parts.jack", r#"{"part":99,"jack":null}"#).contains("unknown part"));
    Ok(())
}

#[test]
fn a_synth_in_a_part_of_its_own_ports_plays_to_its_port_alone() -> Res {
    let Some([plugin]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let _home = Home::new("part-ports-synth")?;
    place("", 0);
    let (mut s, _log) = rig()?;
    let mut rpc = JsonRpc::new();
    let synth = s.add("synth", &plugin, "")?;
    let id = part_id(&add(&mut rpc, &mut s, "Keys", &jack("keys_in", "keys_l", "keys_r"))?)?;
    s.insert_into_part(id, 0, synth, Default::default())?;
    call(&mut rpc, &mut s, "graph.commit", "{}")?;
    let graph = call(&mut rpc, &mut s, "graph.get", "{}")?;
    let output = number(&graph, "output")?;
    let Some(Value::Array(connections)) = graph.member("connections") else { return Err("no connections".into()) };
    let to_output: Vec<(f64, f64)> = connections
        .iter()
        .filter(|c| c.member("kind").and_then(text) == Some("audio") && number(c, "to").ok() == Some(output))
        .map(|c| Ok((number(c, "toPort")?, number(c, "toChannel")?)))
        .collect::<Res<_>>()?;
    let mut ports: Vec<f64> = to_output.iter().map(|r| r.0).collect();
    ports.dedup();
    assert_eq!(ports, [f64::from(FIRST_PORT)], "the synth plays to its slot's port, nothing to port 0: {to_output:?}");
    let mut channels: Vec<f64> = to_output.iter().map(|r| r.1).collect();
    channels.sort_by(f64::total_cmp);
    assert_eq!(channels, [0.0, 1.0], "both of its channels: {to_output:?}");
    Ok(())
}
