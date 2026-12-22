// SPDX-License-Identifier: AGPL-3.0-or-later
//! value_reports.cpp on the Rust Session: values a plugin changes with no output event reach params.changed without the
//! control thread comparing every parameter every tick. A quiet second compares none; a values rescan, a sound selected on
//! a shared instance and a plugin's own output event are each published as the plugin's; a sound selected back that other
//! channels also select shows the values this node left it with. In the engine, in workers and in three plugin hosts.
//! Its own test binary: the environment and the placement policy are the process's.
mod common;
use common::*;
use oscairn_control::session::{Change, ChangeKind, GRAPH_INPUT, GRAPH_OUTPUT};
use oscairn_control::Session;
use std::collections::BTreeMap;
use std::time::Duration;

/// Ticks of the control thread, every 5 ms as the engine's.
fn ticks(s: &mut Rig, count: usize) -> Res {
    for _ in 0..count {
        block(s, FRAMES)?;
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
/// Whether a change since `from` is parameter `param` of `node` at `value`, from the plugin itself; ticked for two seconds at most.
fn published(s: &mut Rig, from: u64, node: u32, param: u32, value: f64) -> Res<bool> {
    let is = |c: &Change| c.kind == ChangeKind::Value && c.node == node && c.param == param && c.value == value && c.plugin;
    for _ in 0..400 {
        ticks(s, 1)?;
        if s.changes_after(from).events.iter().any(is) {
            return Ok(true);
        }
    }
    Ok(false)
}
fn quiet_second(s: &mut Rig, mode: &str) -> Res {
    let compared = s.parameters_compared();
    ticks(s, 200)?;
    assert_eq!(s.parameters_compared(), compared, "{mode}: a quiet second compares no values");
    Ok(())
}
/// Every parameter's value.
fn values(s: &Session, node: u32) -> Res<BTreeMap<u32, f64>> {
    s.parameters(node)?.iter().map(|p| Ok((p.id, s.parameter(node, p.id)?))).collect()
}

fn many_parameters(mode: &str, fixture: &str, worker: bool) -> Res {
    let count = if worker { 4000 } else { 5000 }; // a worker's most is 4,096 (OSCAIRN_WORKER_MAX_PARAMETERS)
    std::env::set_var("OSCAIRN_CONTROL_FIXTURE_PARAMETERS", count.to_string());
    let mut s = session(FRAMES)?;
    let a = s.add("a", fixture, "")?;
    std::env::remove_var("OSCAIRN_CONTROL_FIXTURE_PARAMETERS");
    s.connect_notes(GRAPH_INPUT, a)?;
    s.connect_audio(a, GRAPH_OUTPUT)?;
    s.commit()?;
    assert_eq!(s.parameters(a)?.len(), count, "{mode}: the fixture's parameters");
    ticks(&mut s, 10)?;
    assert!(s.parameters_compared() >= count as u64, "{mode}: compared at a node's first tick");
    quiet_second(&mut s, mode)?;

    // A values rescan (the plugin's own preset browser, say).
    let from = s.change_sequence();
    s.note(true, 127, 1.0, 0)?;
    ticks(&mut s, 1)?;
    s.note(false, 127, 0.0, 0)?;
    assert!(published(&mut s, from, a, 2, 0.25)?, "{mode}: a value read again after a rescan is published");
    assert_eq!(s.parameter(a, 2)?, 0.25, "{mode}: and read");

    // A set of the Session's: published once as the control's, and the plugin's echo of it as the plugin's.
    let from = s.change_sequence();
    assert!(s.set_parameter(a, 1, 0.3)?, "a set");
    assert!(published(&mut s, from, a, 1, 0.3)?, "{mode}: the plugin's own event is published");
    let controls = s.changes_after(from).events.iter().filter(|c| c.kind == ChangeKind::Value && !c.plugin).count();
    assert_eq!(controls, 1, "{mode}: the set published once as the control's");
    Ok(())
}

/// Selects a sound on `node`: its first parameter is published, then every value reads as the sound's, each published once.
fn switch_to(s: &mut Rig, node: u32, sound: u32, expected: &BTreeMap<u32, f64>, what: &str) -> Res {
    let from = s.change_sequence();
    assert!(s.select_sound(node, sound, -1).map_err(|f| f.message)?, "select {what}");
    let first = *expected.get(&1).ok_or("no parameter 1")?;
    assert!(published(s, from, node, 1, first)?, "{what}: its value of parameter 1 is published");
    ticks(s, 20)?;
    assert_eq!(&values(s, node)?, expected, "{what}: every value is the sound's");
    let mut seen = BTreeMap::new();
    for c in s.changes_after(from).events.iter().filter(|c| c.kind == ChangeKind::Value && c.node == node) {
        *seen.entry(c.param).or_insert(0) += 1;
    }
    assert!(seen.values().all(|&n| n == 1), "{what}: each changed value published once: {seen:?}");
    Ok(())
}
fn shared_sounds(mode: &str, synth: &str) -> Res {
    let prepare = |s: &mut Session, node: u32, name: &str, values: &[(u32, f64)]| s.prepare_sound(node, name, values, "", "", "", "", "").map_err(|f| f.message);
    let mut s = session(FRAMES)?;
    let a = s.add("a", synth, "")?;
    let b = share(&mut s, "b", a)?;
    s.connect_notes(GRAPH_INPUT, a)?;
    s.connect_audio(a, GRAPH_OUTPUT)?;
    s.connect_audio(b, GRAPH_OUTPUT)?;
    s.commit()?;
    ticks(&mut s, 10)?;
    let next = if s.parameter(b, 1)? == 0.1 { 0.2 } else { 0.1 };
    let sound = prepare(&mut s, b, "Other", &[(1, next)])?;
    let from = s.change_sequence();
    assert!(s.select_sound(b, sound, -1).map_err(|f| f.message)?, "select the sound");
    assert!(published(&mut s, from, b, 1, next)?, "{mode}: a sound selected publishes its values");
    quiet_second(&mut s, mode)?;

    // A, B, A, B on the lead, whose first sound (A) stays selected on the channels no part uses, so the plugin gives none
    // of its values: what is read then is what this node left it with.
    let first = s.sounds(a)?.contexts.iter().rfind(|c| c.selected_channels != 0).map(|c| c.id).ok_or("no sound selected")?;
    let sound_a = values(&s, a)?;
    let next = if sound_a.get(&1) == Some(&0.1) { 0.2 } else { 0.1 };
    let other = prepare(&mut s, a, "Other on a", &[(1, next), (2, 0.375)])?;
    let mut sound_b = sound_a.clone();
    sound_b.extend([(1, next), (2, 0.375)]);
    switch_to(&mut s, a, other, &sound_b, &format!("{mode}: sound B"))?;
    switch_to(&mut s, a, first, &sound_a, &format!("{mode}: sound A back (selected on other channels)"))?;
    switch_to(&mut s, a, other, &sound_b, &format!("{mode}: sound B again"))?;
    switch_to(&mut s, a, first, &sound_a, &format!("{mode}: sound A again"))
}

#[test]
fn changed_values_are_reported_without_polling() -> Res {
    let Some([fixture, synth]) = fixtures(["OSCAIRN_TEST_CONTROL", "OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let _home = Home::new("value-reports")?;
    std::env::set_var("OSCAIRN_WORKER_BUDGET_US", "50000");
    for (mode, worker, hosts) in placements() {
        eprintln!("{mode}");
        place(&worker, hosts);
        many_parameters(mode, &fixture, !worker.is_empty())?;
        shared_sounds(mode, &synth)?;
    }
    Ok(())
}
