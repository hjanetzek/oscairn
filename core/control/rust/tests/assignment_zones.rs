//! A Sound's own assignment of a control with a function (a wheel's pitch bend, a footswitch's sustain) turns that
//! controller off in the part's note zones unless it passes (physical_controls.cpp's inputFor, parts.cpp's buildPart).
//! zonesJson leaves the receive bits out of graph.get, and this branch has no notes.controller, so the transcripts
//! cannot see them; this does.
use oscairn_control::session::{Assignment, AssignmentKind, ControlGroup, PartInput, Session, WireKind, GRAPH_INPUT, GROUP_ROLES};

fn group(kind: &str, functions: &[&str]) -> ControlGroup {
    let role = GROUP_ROLES.iter().find(|r| r.0 == "assign").map(|r| r.1).unwrap_or_default();
    ControlGroup {
        role,
        kind: kind.to_owned(),
        count: functions.len() as u32,
        functions: functions.iter().map(|f| (*f).to_owned()).collect(),
        ..ControlGroup::default()
    }
}

/// The part's input zones' pedals and functions bits.
fn receive(session: &Session, node: u32) -> Vec<(u8, u16)> {
    let wire = session.wires().iter().find(|w| w.kind == WireKind::Notes && w.from == GRAPH_INPUT && w.to == node);
    wire.map_or(Vec::new(), |w| w.zones.iter().map(|z| (z.pedals, z.functions)).collect())
}

#[test]
fn a_sound_s_assignment_turns_its_function_off_in_the_part() -> Result<(), String> {
    let Some(path) = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()) else {
        eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
        return Ok(());
    };
    let mut session = Session::new(48000.0, 64)?;
    let node = session.add("synth", &path, "")?;
    let part = session.add_part("", PartInput::default(), None)?;
    session.insert_into_part(part, 0, node, 0)?;
    session.set_controllers(vec![group("wheels", &["pitchBend", "modulation"]), group("footswitches", &["sustain"])], Vec::new())?;
    assert_eq!(receive(&session, node), [], "every controller passes: no zone");
    let level = Assignment { kind: AssignmentKind::Parameter, node, param: 2, id: 0 };
    // Pitch bend is the first class, sustain the first pedal: two bits each, 1 is none.
    session.assign("wheel:1", level, part, false)?;
    assert_eq!(receive(&session, node), [(0, 1)]);
    session.assign("footswitch:1", level, part, false)?;
    assert_eq!(receive(&session, node), [(1, 1)]);
    session.assign("wheel:2", level, part, true)?;
    assert_eq!(receive(&session, node), [(1, 1)], "an assignment that passes leaves the function on");
    session.reset_control("wheel:1")?;
    assert_eq!(receive(&session, node), [(1, 0)]);
    // The Performance's own assignment (part 0) does not touch a part's zones.
    session.assign("footswitch:1", level, 0, false)?;
    assert_eq!(receive(&session, node), [(1, 0)]);
    // A device without the function: the assignment stays, inert.
    session.set_controllers(Vec::new(), Vec::new())?;
    assert_eq!(receive(&session, node), []);
    Ok(())
}
