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
            session.service();
            audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], 64);
            session.service();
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
