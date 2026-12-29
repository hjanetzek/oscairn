// SPDX-License-Identifier: AGPL-3.0-or-later
//! Parameter automation from the host (RFC jack-audio-and-midi, draft: modulation from the host): targets registered over
//! the protocol, records applied by `SessionAudio::automate` at their frames and heard sample by sample (the fixture's
//! instrument plays exactly its gain and its modulation while a note is held), targets dropped with their nodes, the base
//! a save writes, and no echo of the records' values.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod common;
use common::*;
use oscairn_control::json;
use oscairn_control::session::{AutomateResult, AutomationAttached, AutomationKind, ChainPlace, ChangeKind, PartInput};
use oscairn_control::JsonRpc;

const SYNTH: &str = "org.kick.test.synth";
const GAIN: u32 = 7; // 0..1, modulatable
const READ_ONLY: u32 = 99;
const BLOCK: usize = 128;

fn near(a: f32, b: f64) -> bool {
    (f64::from(a) - b).abs() < 1e-6
}
/// The fixture's instrument in a part, a note held, its gain registered as a target.
fn held(name: &str) -> Res<Option<(Home, Rig, u32, u32)>> {
    let Some([fixture]) = fixtures(["OSCAIRN_TEST_FIXTURE_V1"]) else { return Ok(None) };
    let home = Home::new(&format!("automation-{name}"))?;
    let mut s = session(BLOCK)?;
    let node = s.add("Synth", &fixture, SYNTH)?;
    let part = s.add_part("Keys", PartInput::default(), None)?;
    s.insert_into_part(part, 0, node, ChainPlace::default())?;
    s.commit()?;
    blocks(&mut s, BLOCK, 2)?;
    s.note(true, 60, 1.0, 0)?;
    blocks(&mut s, BLOCK, 12)?;
    let target = s.automation_target(node, GAIN)?;
    Ok(Some((home, s, node, target)))
}
/// A service tick, the records for the block, and the block; its left channel.
fn play(s: &mut Rig, records: &[(AutomationKind, f64, u32, u32, bool)], target: u32) -> Res<Vec<f32>> {
    s.service()?;
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let audio = &mut s.audio;
    forbid_allocation(|| {
        for &(kind, value, frame, dur, log) in records {
            assert_eq!(audio.automate(target, kind, value, frame, dur, log), AutomateResult::Applied);
        }
        audio.process(&[l.as_mut_ptr(), r.as_mut_ptr()], BLOCK as u32);
    });
    Ok(l)
}
fn reply(rpc: &mut JsonRpc, s: &mut Rig, method: &str, params: &str) -> json::Value {
    json::parse(ask(rpc, s, method, params).as_bytes()).expect("a reply")
}
fn error(v: &json::Value) -> Option<String> {
    v.member("error").and_then(|e| e.member("code")).map(|c| match c {
        json::Value::Number(n) => n.clone(),
        _ => String::new(),
    })
}

#[test]
fn targets_are_registered_once_and_refused_for_what_is_not_there() -> Res {
    let Some((_home, mut s, node, target)) = held("register")? else { return Ok(()) };
    let mut rpc = JsonRpc::new();
    let got = reply(&mut rpc, &mut s, "automation.target", &format!(r#"{{"node":{node},"param":{GAIN}}}"#));
    assert_eq!(number(got.member("result").unwrap(), "target")?, f64::from(target), "the same parameter, the same target");
    let by_name = reply(&mut rpc, &mut s, "automation.target", &format!(r#"{{"node":"Synth","param":{GAIN}}}"#));
    assert_eq!(number(by_name.member("result").unwrap(), "target")?, f64::from(target));
    assert_eq!(error(&reply(&mut rpc, &mut s, "automation.target", r#"{"node":4242,"param":7}"#)).as_deref(), Some("-32001"));
    assert_eq!(error(&reply(&mut rpc, &mut s, "automation.target", &format!(r#"{{"node":{node},"param":12345}}"#))).as_deref(), Some("-32002"));
    assert_eq!(error(&reply(&mut rpc, &mut s, "automation.target", &format!(r#"{{"node":{node},"param":{READ_ONLY}}}"#))).as_deref(), Some("-32005"));
    assert_eq!(error(&reply(&mut rpc, &mut s, "automation.base", &format!(r#"{{"target":{target},"value":"x"}}"#))).as_deref(), Some("-32602"));
    assert_eq!(error(&reply(&mut rpc, &mut s, "automation.base", r#"{"target":4000,"value":0.5}"#)).as_deref(), Some("-32602"));
    let released = reply(&mut rpc, &mut s, "automation.release", &format!(r#"{{"target":{target}}}"#));
    assert!(error(&released).is_none(), "{}", ask(&mut rpc, &mut s, "automation.release", &format!(r#"{{"target":{target}}}"#)));
    assert_eq!(error(&reply(&mut rpc, &mut s, "automation.release", &format!(r#"{{"target":{target}}}"#))).as_deref(), Some("-32602"), "released already");
    assert_eq!(s.audio.automate(target, AutomationKind::Set, 0.3, 0, 0, false), AutomateResult::Invalid, "a released target's records are refused");
    Ok(())
}

#[test]
fn a_set_and_a_ramp_are_heard_at_their_frames() -> Res {
    let Some((_home, mut s, _node, target)) = held("heard")? else { return Ok(()) };
    let out = play(&mut s, &[(AutomationKind::Set, 0.25, 40, 0, false)], target)?;
    assert!(near(out[39], 0.5) && near(out[40], 0.25) && near(out[127], 0.25), "{} {} {}", out[39], out[40], out[127]);
    // From 0.25 to 0.75 over 128 frames: a step every 32 frames, each to where the ramp is at its end.
    let out = play(&mut s, &[(AutomationKind::Ramp, 0.75, 0, 128, false)], target)?;
    for (at, want) in [(0, 0.375), (31, 0.375), (32, 0.5), (64, 0.625), (127, 0.75)] {
        assert!(near(out[at], want), "frame {at}: {} for {want}", out[at]);
    }
    // Geometric, 0.75 to 0.1875: halved every 64 frames.
    let out = play(&mut s, &[(AutomationKind::Ramp, 0.1875, 0, 128, true)], target)?;
    assert!(near(out[64], 0.375 / 2f64.sqrt()) && near(out[127], 0.1875), "{} {}", out[64], out[127]);
    let out = play(&mut s, &[], target)?;
    assert!(out.iter().all(|&v| near(v, 0.1875)), "it stays");
    Ok(())
}

#[test]
fn a_mod_offsets_the_value_and_a_release_ends_it() -> Res {
    let Some((_home, mut s, _node, target)) = held("mod")? else { return Ok(()) };
    let out = play(&mut s, &[(AutomationKind::Mod, 0.2, 0, 64, false)], target)?;
    // From no offset to 0.2 over 64 frames, each step to where the ramp is at its end.
    assert!(near(out[0], 0.6) && near(out[31], 0.6) && near(out[32], 0.7) && near(out[127], 0.7), "{} {} {}", out[0], out[32], out[127]);
    let out = play(&mut s, &[(AutomationKind::Release, 0.0, 16, 0, false)], target)?;
    assert!(near(out[15], 0.7) && near(out[16], 0.5), "{} {}", out[15], out[16]);
    Ok(())
}

#[test]
fn a_mod_on_a_parameter_that_takes_none_is_invalid() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let _home = Home::new("automation-unmodulated")?;
    let mut s = session(BLOCK)?;
    let node = s.add("Basic", &synth, "")?;
    s.commit()?;
    let oscillator = s.parameters(node)?.into_iter().find(|p| p.name.to_string_lossy() == "Oscillator").expect("Basic Synth's oscillator");
    assert_eq!(oscillator.flags & clap_sys::ext::params::CLAP_PARAM_IS_MODULATABLE, 0);
    let target = s.automation_target(node, oscillator.id)?;
    assert_eq!(s.audio.automate(target, AutomationKind::Mod, 1.0, 0, 0, false), AutomateResult::Invalid);
    assert_eq!(s.audio.automate(target, AutomationKind::Set, 1.0, 0, 0, false), AutomateResult::Applied);
    assert_eq!(s.automation_status().invalid, 1, "counted");
    Ok(())
}

#[test]
fn a_target_goes_with_its_node_and_every_client_hears_it() -> Res {
    let Some((_home, mut s, node, target)) = held("dropped")? else { return Ok(()) };
    let mut rpc = JsonRpc::new();
    assert!(rpc.notifications(&mut s, 1).iter().all(|n| !n.contains("automation.dropped")), "nothing before");
    let removed = reply(&mut rpc, &mut s, "graph.remove", &format!(r#"{{"node":{node}}}"#));
    assert!(error(&removed).is_none());
    s.commit()?;
    let heard = rpc.notifications(&mut s, 2);
    let dropped: Vec<&String> = heard.iter().filter(|n| n.contains(r#""method":"automation.dropped""#)).collect();
    assert_eq!(dropped.len(), 1, "{heard:?}");
    assert!(dropped[0].contains(&format!(r#""params":{{"targets":[{target}]}}"#)), "{}", dropped[0]);
    assert!(rpc.notifications(&mut s, 3).iter().all(|n| !n.contains("automation.dropped")), "once");
    assert_eq!(s.automation_status().targets, 0);
    assert_eq!(s.audio.automate(target, AutomationKind::Set, 0.3, 0, 0, false), AutomateResult::Invalid);
    Ok(())
}

#[test]
fn a_save_writes_the_base_and_the_records_play_on() -> Res {
    let Some((home, mut s, node, target)) = held("base")? else { return Ok(()) };
    play(&mut s, &[(AutomationKind::Set, 0.3, 0, 0, false)], target)?;
    let mut rpc = JsonRpc::new();
    assert!(error(&reply(&mut rpc, &mut s, "automation.base", &format!(r#"{{"target":{target},"value":0.6}}"#))).is_none());
    let saved = home.path("based");
    s.save_performance(&saved)?;
    let out = play(&mut s, &[], target)?;
    assert!(out.iter().all(|&v| near(v, 0.3)), "the records' value plays on: {}", out[0]);
    // The fixture's state is its gain's 8 bytes.
    let gain = |dir: &str| -> Res<f64> {
        let bytes = std::fs::read(std::path::Path::new(dir).join("nodes/node-1/0/state/state.clap")).map_err(|e| e.to_string())?;
        Ok(f64::from_le_bytes(bytes.get(..8).ok_or("a short state")?.try_into().unwrap()))
    };
    assert_eq!(gain(&saved)?, 0.6, "the base");
    // Released, records drive it no more: a save writes the value it has.
    play(&mut s, &[(AutomationKind::Release, 0.0, 0, 0, false)], target)?;
    let released = home.path("released");
    s.save_performance(&released)?;
    assert_eq!(gain(&released)?, 0.3, "its value");
    assert!(s.automation_address(target) == Some((node, GAIN)), "still registered");
    Ok(())
}

#[test]
fn the_records_values_are_no_changes_for_clients() -> Res {
    // The control fixture reports each value it is given back, as a plugin's own change would come.
    let Some([echo]) = fixtures(["OSCAIRN_TEST_CONTROL"]) else { return Ok(()) };
    let _home = Home::new("automation-echo")?;
    let mut s = session(BLOCK)?;
    let node = s.add("Echo", &echo, "")?;
    s.connect_audio(node, oscairn_control::session::GRAPH_OUTPUT)?;
    s.commit()?;
    blocks(&mut s, BLOCK, 2)?;
    const VALUE: u32 = 1;
    let target = s.automation_target(node, VALUE)?;
    let reported =
        |s: &Rig, after: u64| s.changes_after(after).events.iter().filter(|c| c.kind == ChangeKind::Value && (c.node, c.param) == (node, VALUE)).count();
    let before = s.change_sequence();
    for v in [0.25, 0.375, 0.5] {
        play(&mut s, &[(AutomationKind::Set, v, 0, 0, false), (AutomationKind::Ramp, v + 0.25, 1, 127, false)], target)?;
    }
    blocks(&mut s, BLOCK, 2)?;
    assert_eq!(reported(&s, before), 0, "the records' values are not echoed");
    // Released, what the plugin reports is a change again.
    play(&mut s, &[(AutomationKind::Release, 0.0, 0, 0, false)], target)?;
    let after = s.change_sequence();
    assert!(s.set_parameter(node, VALUE, 0.125)?);
    blocks(&mut s, BLOCK, 3)?;
    assert!(reported(&s, after) > 0);
    Ok(())
}

#[test]
fn hello_and_status_tell_a_client_what_it_needs() -> Res {
    let Some((_home, mut s, _node, _target)) = held("status")? else { return Ok(()) };
    let mut rpc = JsonRpc::new();
    let hello = ask(&mut rpc, &mut s, "session.hello", "{}");
    assert!(hello.contains(r#""automation""#), "{hello}");
    let status = ask(&mut rpc, &mut s, "session.status", "{}");
    assert!(status.contains(r#""automation":{"version":1,"targets":1,"attached":false,"invalid":0,"full":0}"#), "{status}");
    s.set_automation_attached(Some(AutomationAttached { version: 1, order_port: "oscairn:order".into() }));
    let status = ask(&mut rpc, &mut s, "session.status", "{}");
    assert!(status.contains(r#""automation":{"version":1,"targets":1,"attached":true,"invalid":0,"full":0,"orderPort":"oscairn:order"}"#), "{status}");
    Ok(())
}

#[test]
fn params_list_tells_which_parameters_take_modulation() -> Res {
    let Some((_home, mut s, node, _target)) = held("list")? else { return Ok(()) };
    let mut rpc = JsonRpc::new();
    let list = ask(&mut rpc, &mut s, "params.list", &format!(r#"{{"node":{node}}}"#));
    let parameters = result("params.list", &list)?;
    let Some(json::Value::Array(items)) = parameters.member("parameters") else { panic!("{list}") };
    let flag = |id: f64, name: &str| items.iter().find(|p| number(p, "id").ok() == Some(id)).and_then(|p| p.member(name).cloned());
    assert_eq!(flag(f64::from(GAIN), "modulatable"), Some(json::Value::Bool(true)), "{list}");
    assert_eq!(flag(f64::from(READ_ONLY), "modulatable"), Some(json::Value::Bool(false)));
    assert_eq!(flag(f64::from(GAIN), "logarithmic"), Some(json::Value::Bool(false)), "CLAP has no logarithmic hint");
    Ok(())
}
