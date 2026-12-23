// SPDX-License-Identifier: AGPL-3.0-or-later
//! shared_costs.cpp on the Rust Session (RFC 0045): a plugin's measured cost is recorded per sound, so it does not depend
//! on how many parts shared the instance it was measured on, nor a Performance's estimate on what was played before it.
//! One Basic Synth part alone and three sharing an instance are played block by block together, so both are measured on
//! the same machine at the same moments.
//! Its own test binary: the environment and the placement policy are the process's.
mod common;
use common::*;
use oscairn_control::json;
use oscairn_control::session::{Budget, ChainPlace, NoteZone, PartInput};
use oscairn_control::Session;
use oscairn_engine_core::Event;
use std::path::Path;

fn budget(cpu: f64) -> Budget {
    Budget { cpu, ..Budget::default() }
}
/// `n` Basic Synth parts, a third of the keys each (all of them for one).
fn parts(s: &mut Session, synth: &str, n: u8, max_notes: u16) -> Res {
    for i in 0..n {
        let node = s.add(&format!("synth {i}"), synth, "")?;
        let (low_key, high_key) = if n == 1 { (0, 127) } else { (43 * i, if i + 1 == n { 127 } else { 43 * i + 42 }) };
        let input = PartInput { zones: vec![NoteZone { low_key, high_key, ..NoteZone::default() }], max_notes, ..PartInput::default() };
        let part = s.add_part(&format!("Part {i}"), input, None)?;
        s.insert_into_part(part, 0, node, ChainPlace::default())?;
        s.commit()?;
    }
    Ok(())
}
fn instances(s: &mut Session) -> usize {
    s.engine_timing(false).instances.len()
}
/// At rest long enough for the cost at rest to be known, then eight notes held in each part, each session every block.
fn play(sessions: &mut [(Rig, u8)]) -> Res {
    let (mut l, mut r) = (vec![0f32; FRAMES], vec![0f32; FRAMES]);
    for i in 0..4201 {
        for (s, n) in sessions.iter_mut() {
            let first = |p: u8| if *n == 1 { 60 } else { 43 * i16::from(p) + 17 };
            let notes: Vec<Event> =
                if i == 1200 { (0..*n).flat_map(|p| (0..8).map(move |k| Event::note(true, first(p) + k, 0.8, 0, 0, 0))).collect() } else { Vec::new() };
            s.service()?;
            s.audio.process_with(&[], &[l.as_mut_ptr(), r.as_mut_ptr()], FRAMES as u32, &notes, &[], &[]);
        }
    }
    Ok(())
}
/// The Basic Synth's cost at rest and per voice (the only plugin measured there), in shares of a block.
fn figures(home: &Path) -> Res<(f64, f64)> {
    let text = std::fs::read(home.join("measurements.json")).map_err(|e| format!("{}: {e}", home.display()))?;
    let doc = json::parse(&text).ok_or("measurements are not JSON")?;
    match doc.member("plugins") {
        Some(json::Value::Object(all)) if all.len() == 1 => all.iter().next().map(|(_, m)| Ok((number(m, "rest")?, number(m, "voice")?))).ok_or("none")?,
        other => Err(format!("one plugin measured: {other:?}")),
    }
}

#[test]
#[ignore = "the Rust Session records a shared instance's cost for all its parts together (#810)"]
fn a_shared_instances_cost_is_recorded_per_sound() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("shared-costs")?;
    place("", 0);
    let performance = home.path("three");
    // Three parts with an instance each, at most eight notes each; opened to share memory they share one.
    std::env::set_var("OSCAIRN_SHARING", "cpu");
    let mut s = session(FRAMES)?;
    parts(&mut s, &synth, 3, 8)?;
    assert_eq!(instances(&mut s), 3, "built with an instance each");
    s.save_performance(&performance)?;
    drop(s);
    std::env::set_var("OSCAIRN_SHARING", "memory");

    let homes = [home.0.join("alone"), home.0.join("shared")];
    let mut sessions = Vec::new();
    for (at, n) in homes.iter().zip([1u8, 3]) {
        std::fs::create_dir_all(at).map_err(|e| e.to_string())?;
        std::env::set_var("OSCAIRN_DATA_HOME", at);
        let mut s = session(FRAMES)?;
        s.set_budget(budget(0.9))?;
        parts(&mut s, &synth, n, 0)?;
        assert_eq!(instances(&mut s), 1, "{n} parts play one instance");
        sessions.push((s, n));
    }
    play(&mut sessions)?;
    for (at, (s, _)) in homes.iter().zip(sessions) {
        std::env::set_var("OSCAIRN_DATA_HOME", at);
        drop(s); // saves its measurements
    }
    let [alone, shared] = &homes;
    let ((rest, one), (_, three)) = (figures(alone)?, figures(shared)?);
    eprintln!("per voice: {one:.3e} alone, {three:.3e} sharing; at rest alone {rest:.3e}");
    assert!(one > 0.0 && three > 0.0, "a cost per voice measured both ways");
    // Recorded as the instance's, three parts' 24 voices over the lead part's 8, it was about three times as much.
    let ratio = three / one;
    assert!(ratio < 1.8 && (relaxed() || ratio > 1.0 / 1.8), "a voice costs the same whether its part shared the instance: ratio {ratio}");

    // Estimated after each history, against a budget its parts fit when costed per sound (an instance's figure came to about twice).
    for at in &homes {
        std::env::set_var("OSCAIRN_DATA_HOME", at);
        let mut s = session(FRAMES)?;
        s.set_budget(budget((1.5 * (rest + 8.0 * one)).max(0.001)))?;
        let e = s.estimate(&performance)?;
        assert_eq!(e.plugins.len(), 3, "three parts estimated");
        assert!(e.fits, "it fits whatever played before ({}): {:?}", at.display(), e.plugins);
    }
    std::env::remove_var("OSCAIRN_SHARING");
    Ok(())
}
