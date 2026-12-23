// SPDX-License-Identifier: AGPL-3.0-or-later
//! What an import (importPerformance) takes of a Performance's plugins: one saved where it is not found is the bundled one
//! of its ID, a sound asset must be there before any plugin loads unless it may be missing, and one saved off stays off.
//! Its own test binary: the environment is the process's.
mod common;
use common::*;
use oscairn_control::session::{Budget, ChainPlace, PartInput};
use std::path::Path;

const SYNTH: &str = "org.kick.test.synth";

/// One synth's Performance, its document as `change` leaves it.
fn saved(home: &Home, enabled: bool, change: impl Fn(&str) -> String) -> Res<Option<String>> {
    let Some([fixture]) = fixtures(["OSCAIRN_TEST_FIXTURE_V1"]) else { return Ok(None) };
    let [fixture] = bundle(home, [fixture])?;
    place("", 0);
    let folder = home.path("saved");
    let _ = std::fs::remove_dir_all(&folder); // the last one's
    let mut s = session(FRAMES)?;
    let node = s.add("synth", &fixture, SYNTH)?;
    let part = s.add_part("Lead", PartInput::default(), None)?;
    s.insert_into_part(part, 0, node, ChainPlace::default())?;
    s.commit()?;
    s.set_parameter(node, 7, 0.8)?;
    s.set_node_enabled(node, enabled)?;
    s.commit()?;
    blocks(&mut s, FRAMES, 2)?;
    s.save_performance(&folder)?;
    let document = Path::new(&folder).join("performance.json");
    let text = std::fs::read_to_string(&document).map_err(|e| e.to_string())?;
    std::fs::write(&document, change(&text)).map_err(|e| e.to_string())?;
    Ok(Some(folder))
}

#[test]
fn a_plugin_saved_elsewhere_is_the_bundled_one_of_its_id() -> Res {
    let home = Home::new("import-bundled")?;
    let elsewhere = |text: &str| {
        let (before, hint) = text.split_once(r#""pathHint":""#).unwrap_or_default();
        format!(r#"{before}"pathHint":"/gone/elsewhere.clap"{}"#, hint.split_once('"').unwrap_or_default().1)
    };
    let Some(folder) = saved(&home, true, elsewhere)? else { return Ok(()) };
    let mut s = session(FRAMES)?;
    s.import_performance(&folder, &[], &[])?;
    assert!(failures(&s).is_empty(), "it plays: {}", failures(&s));
    assert!((s.parameter(node(&s, "synth")?, 7)? - 0.8).abs() < 1e-6, "with its saved state");
    Ok(())
}

#[test]
fn a_sound_asset_is_there_or_may_be_missing() -> Res {
    let home = Home::new("import-assets")?;
    let with = |optional: &str| {
        let assets = format!(r#""assets":[{{"library":"org.example.gone","path":"Samples/a.wav","sha256":"{}"{optional}}}],"pathGone":"#, "0".repeat(64));
        move |text: &str| text.replacen(r#""assets":"#, &assets, 1).replace(r#""pathGone":[],"#, "").replace(r#","pathGone":[]"#, "")
    };
    let Some(folder) = saved(&home, true, with(""))? else { return Ok(()) };
    let mut s = session(FRAMES)?;
    let why = s.import_performance(&folder, &[], &[]).err().ok_or("a missing sound asset is refused")?;
    assert!(why.contains("missing sound asset: "), "{why}");
    assert!(s.node_id("synth").is_none() && s.parts().is_empty(), "nothing of it stays");

    let Some(folder) = saved(&home, true, with(r#","optional":true"#))? else { return Ok(()) };
    let mut s = session(FRAMES)?;
    s.import_performance(&folder, &[], &[])?;
    let notices = s.session_status().notices;
    assert!(notices.iter().any(|n| n.starts_with("synth: optional Samples/a.wav unavailable")), "said: {notices:?}");
    node(&s, "synth").map(|_| ())
}

/// One saved off has never sounded here: there is no tail of it to wait for, so it costs no CPU.
#[test]
fn a_plugin_saved_off_costs_nothing() -> Res {
    let home = Home::new("import-off")?;
    for enabled in [false, true] {
        let Some(folder) = saved(&home, enabled, str::to_owned)? else { return Ok(()) };
        let mut s = session(FRAMES)?;
        s.set_budget(Budget { cpu: 64.0, ..Budget::default() })?;
        s.import_performance(&folder, &[], &[])?;
        assert_eq!(s.enabled(node(&s, "synth")?), enabled);
        let cpu = s.estimate("")?.cpu;
        assert_eq!(cpu > 0.0, enabled, "{cpu} of a block");
    }
    Ok(())
}
