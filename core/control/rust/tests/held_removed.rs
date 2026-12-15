//! A plugin taken out is freed once the plan that played it and the undo history let it go (setlist_change.cpp's
//! heldRemoved check, #599).
use oscairn_control::session::{Session, GRAPH_INPUT, GRAPH_OUTPUT};

#[test]
fn removed_plugin_freed_once_rung_out() -> Result<(), String> {
    // ctest's control-rust passes a fixture plugin; a bare cargo test has none to load.
    let Some(path) = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()) else {
        eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
        return Ok(());
    };
    let mut session = Session::new(48000.0, 64)?;
    let mut audio = session.take_audio().ok_or("no audio half")?;
    let (mut left, mut right) = (vec![0f32; 64], vec![0f32; 64]);
    let mut render = |session: &mut Session| {
        for _ in 0..4 {
            assert!(session.service().is_ok());
            audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], 64);
            assert!(session.service().is_ok());
        }
    };
    let node = session.add("synth", &path, "")?;
    session.connect_notes(GRAPH_INPUT, node)?;
    session.connect_audio(node, GRAPH_OUTPUT)?;
    session.commit()?;
    render(&mut session);
    session.remove(node, false)?;
    session.commit()?;
    assert_eq!(session.graph().held_removed(), 1, "held while the old plan may still play it");
    render(&mut session);
    assert_eq!(session.graph().held_removed(), 1, "held while the undo history holds it (undo.cpp)");
    session.clear_history(); // as a Performance change clears it
    render(&mut session);
    assert_eq!(session.graph().held_removed(), 0, "freed once the old plan and the history let it go");
    Ok(())
}

/// A Session with its audio half, and a render that lets the graph collect what nothing holds.
fn session_and_render() -> Result<(Session, impl FnMut(&mut Session)), String> {
    let mut session = Session::new(48000.0, 64)?;
    let mut audio = session.take_audio().ok_or("no audio half")?;
    let (mut left, mut right) = (vec![0f32; 64], vec![0f32; 64]);
    let render = move |session: &mut Session| {
        for _ in 0..4 {
            assert!(session.service().is_ok());
            audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], 64);
            assert!(session.service().is_ok());
        }
    };
    Ok((session, render))
}

#[test]
fn step_past_the_history_depth_frees_its_plugin() -> Result<(), String> {
    let Some(path) = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()) else {
        eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
        return Ok(());
    };
    let (mut session, mut render) = session_and_render()?;
    let kept = session.add("kept", &path, "")?;
    let gone = session.add("gone", &path, "")?;
    session.commit()?;
    session.clear_history();
    session.remove(gone, false)?;
    session.commit()?; // step 1 holds it
    for i in 0..100 {
        // 99 more steps fill the history (100, undo.cpp's historyDepth); the 100th drops the removal's step.
        render(&mut session);
        assert_eq!(session.graph().held_removed(), 1, "held while its step is in the history ({i} steps after)");
        if i % 2 == 0 {
            session.connect_audio(kept, GRAPH_OUTPUT)?;
        } else {
            session.disconnect(oscairn_control::session::WireKind::Audio, kept, GRAPH_OUTPUT)?;
        }
        session.commit()?;
    }
    render(&mut session);
    assert_eq!(session.graph().held_removed(), 0, "freed with the step that fell off the history");
    Ok(())
}

#[test]
fn step_past_the_held_plugin_limit_frees_its_plugin() -> Result<(), String> {
    let Some(path) = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()) else {
        eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
        return Ok(());
    };
    let (mut session, mut render) = session_and_render()?;
    let nodes = (0..9).map(|i| session.add(&format!("synth{i}"), &path, "")).collect::<Result<Vec<_>, _>>()?;
    session.commit()?;
    session.clear_history();
    for (i, &node) in nodes.iter().enumerate() {
        session.remove(node, false)?;
        session.commit()?;
        render(&mut session);
        // Up to 8 (undo.cpp's maxHeldPlugins) the history holds them all; the ninth drops the first removal's step.
        assert_eq!(session.graph().held_removed(), (i + 1).min(8), "after removing {}", i + 1);
    }
    Ok(())
}
