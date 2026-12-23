// SPDX-License-Identifier: AGPL-3.0-or-later
//! worker_prestart.cpp on the Rust Session: an open starts the worker processes its loads need together, not one load after
//! another. The worker here takes half a second to start, so four parts of two plugins open in about one start, and no
//! process is left over: every one holds a plugin. With `chain`, the same for the groups' processes.
//! Its own test binary: the environment and the placement policy are the process's.
#![cfg(unix)] // the slow worker is a shell script
mod common;
use common::*;
use oscairn_control::session::{ChainPlace, PartInput};
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

const STARTUP: f64 = 0.5;

#[test]
fn an_open_starts_its_workers_together() -> Res {
    let Some([synth, delay, worker]) = fixtures(["OSCAIRN_TEST_PLUGIN", "OSCAIRN_TEST_EFFECT", "OSCAIRN_VERSIONS_WORKER"]) else { return Ok(()) };
    let home = Home::new("prestart")?;
    let (slow, empty, four) = (home.path("slow-worker"), home.path("empty"), home.path("four"));
    std::fs::write(&slow, format!("#!/bin/sh\nsleep {STARTUP}\nexec \"{worker}\" \"$@\"\n")).map_err(|e| e.to_string())?;
    std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    place("", 0);
    session(FRAMES)?.save_performance(&empty)?;
    let mut s = session(FRAMES)?;
    for i in 0..4 {
        let part = s.add_part(&format!("Part {i}"), PartInput::default(), None)?;
        for (at, (name, path)) in [("synth", &synth), ("delay", &delay)].into_iter().enumerate() {
            let n = s.add(&format!("{name} {i}"), path, "")?;
            s.insert_into_part(part, at as u32, n, ChainPlace::default())?;
        }
        s.commit()?;
    }
    s.save_performance(&four)?;
    drop(s);
    for chain in [false, true] {
        place(&slow, 0);
        let mut policy = oscairn_engine_core::placement_policy();
        policy.chain = chain;
        oscairn_engine_core::set_placement_policy(policy);
        let mut s = session(FRAMES)?;
        s.load_performance(&empty, false)?;
        block(&mut s, FRAMES)?;
        let began = Instant::now();
        s.load_performance(&four, false)?;
        let took = began.elapsed().as_secs_f64();
        block(&mut s, FRAMES)?;
        let running = workers();
        let holding: BTreeSet<String> = s.engine_timing(false).instances.iter().map(|i| i.worker.clone()).collect();
        eprintln!("chain {chain}: opened in {took:.2} s, {} processes: {holding:?}", running.len());
        // One after another, at least four starts (with chain a part's plugins may share their group's process).
        assert!(running.len() >= 4 && took < STARTUP * 2.5, "chain {chain}: started together: {took} s for {}", running.len());
        assert_eq!(running.len(), holding.len(), "chain {chain}: each process holds a plugin, none left spare");
        assert!(failures(&s).is_empty(), "chain {chain}: {}", failures(&s));
        s.load_performance(&empty, false)?;
        block(&mut s, FRAMES)?;
    }
    Ok(())
}
