// SPDX-License-Identifier: AGPL-3.0-or-later
//! sound_presets.cpp on the Rust Session: the Basic Synth's factory presets (RFC 0005 draft 5), listed over JSON-RPC and
//! prepared as native sounds; a held note keeps its sound, and a Performance saved with a preset's sound reopens with it.
//! In the engine, with a worker for each plugin, and in three plugin hosts.
//! Its own test binary: the environment and the placement policy are the process's.
mod common;
use common::*;
use oscairn_control::session::{GRAPH_INPUT, GRAPH_OUTPUT};
use oscairn_control::JsonRpc;
use std::time::Duration;

const LONG: usize = 512;

#[test]
fn factory_presets_are_native_sounds() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("sound-presets")?;
    std::env::set_var("OSCAIRN_WORKER_BUDGET_US", "50000");
    for (mode, worker, hosts) in placements() {
        if !worker.is_empty() && std::env::var("OSCAIRN_TEST_SCAN").map_or(true, |s| s.is_empty()) {
            eprintln!("{mode}: no scan helper to list a worker's presets (Windows): skipped");
            continue;
        }
        eprintln!("{mode}");
        place(&worker, hosts);
        let mut s = session(LONG)?;
        let mut rpc = JsonRpc::new();
        let n = s.add("synth", &synth, "")?;
        s.connect_notes(GRAPH_INPUT, n)?;
        s.connect_audio(n, GRAPH_OUTPUT)?;
        s.commit()?;
        assert!(ask(&mut rpc, &mut s, "session.hello", "{}").contains("\"sounds.presets\""), "session.hello offers native preset sounds");
        // In a worker, the scan helper lists them off this thread: asked again until they are in.
        let mut listed = String::new();
        for _ in 0..1500 {
            listed = ask(&mut rpc, &mut s, "presets.list", r#"{"node":"synth"}"#);
            if !listed.contains("Presets are being listed; ask again") {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let first = r##"{"uri":"clap-preset:1:#warm","name":"Warm"},{"uri":"clap-preset:1:#bright","name":"Bright"},{"uri":"clap-preset:1:#pressure-swell","name":"Pressure swell"}"##;
        assert!(listed.contains(first) && listed.contains("Square vibrato"), "{mode}: the factory presets: {listed}");

        s.note(true, 48, 0.8, 0)?;
        block(&mut s, LONG)?;
        let prepared = ask(&mut rpc, &mut s, "sounds.prepare", r##"{"node":"synth","name":"Warm","preset":"clap-preset:1:#warm"}"##);
        assert!(prepared.contains(r#""context":1"#), "{mode}: a preset prepares a native context: {prepared}");
        let selected = ask(&mut rpc, &mut s, "sounds.select", r#"{"node":"synth","context":1}"#);
        assert!(selected.contains(r#""accepted":true"#), "{mode}: {selected}");
        block(&mut s, LONG)?;
        s.note(true, 60, 0.8, 0)?;
        blocks(&mut s, LONG, 2)?;
        s.service()?;
        let sounds = s.sounds(n)?;
        let playing: Vec<(&str, u32)> = sounds.contexts.iter().map(|c| (c.name.as_str(), c.active_voices)).collect();
        assert!(sounds.mode == "native" && matches!(playing.as_slice(), [(_, 1), ("Warm", 1)]), "{mode}: the held note keeps Default, the new one plays Warm: {playing:?}");
        assert_eq!(s.parameter(n, 1)?, 0.15, "{mode}: Warm's patch is the preset's");

        for (params, code, text) in [
            (r##"{"node":"synth","name":"Gone","preset":"clap-preset:1:#gone"}"##, "-32005", "no such preset"),
            (r##"{"node":"synth","name":"Both","preset":"clap-preset:1:#warm","parameters":[{"id":1,"value":0.5}]}"##, "-32602", ""),
            (r##"{"node":"synth","name":"File","preset":"clap-preset:0:%2Fnowhere.txt#"}"##, "", "no such preset"),
        ] {
            let refused = ask(&mut rpc, &mut s, "sounds.prepare", params);
            assert!(refused.contains("\"error\"") && refused.contains(code) && refused.contains(text), "{mode}: {params}: {refused}");
        }

        // Saved as the plugin's snapshot, not as a reference to the preset.
        s.note(false, 48, 0.0, 0)?;
        s.note(false, 60, 0.0, 0)?;
        block(&mut s, LONG)?;
        let saved = home.path(mode);
        s.save_performance(&saved)?;
        let mut again = session(LONG)?;
        again.load_performance(&saved, false)?;
        block(&mut again, LONG)?;
        let n = node(&again, "synth")?;
        let sounds = again.sounds(n)?;
        assert!(matches!(sounds.contexts.as_slice(), [_, warm] if warm.name == "Warm"), "{mode}: it reopens with the preset's sound");
        assert_eq!(again.parameter(n, 1)?, 0.15, "{mode}: selected");
    }
    Ok(())
}
