// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0010's backstop on Linux: a worker the Session starts may have four times its memory limit of address space (#816).
//! Its own test binary: the workers are found as the process's children. Not sanitized: a sanitizer needs more than that.
#![cfg(all(target_os = "linux", not(feature = "sanitized")))]
#![allow(clippy::unwrap_used)]

use oscairn_control::session::{ChainPlace, PartInput, Session};
use std::fs::read_to_string;

/// The programs this process started, by ID.
fn children() -> Vec<String> {
    let parent = format!("PPid:\t{}\n", std::process::id());
    let all = std::fs::read_dir("/proc").unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok());
    all.filter(|p| read_to_string(format!("/proc/{p}/status")).is_ok_and(|s| s.contains(&parent))).collect()
}

#[test]
fn a_workers_address_space_is_limited() -> Result<(), String> {
    let var = |name: &str| std::env::var(name).ok().filter(|p| !p.is_empty());
    let (Some(synth), Some(worker)) = (var("OSCAIRN_TEST_PLUGIN"), var("OSCAIRN_VERSIONS_WORKER")) else {
        eprintln!("OSCAIRN_TEST_PLUGIN or OSCAIRN_VERSIONS_WORKER not set: skipped");
        return Ok(());
    };
    let home = std::env::temp_dir().join(format!("oscairn-address-space-{}", std::process::id()));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::env::set_var("OSCAIRN_DATA_HOME", &home);

    let mut s = Session::new(48000.0, 128)?;
    let mut policy = s.placement_policy();
    policy.worker = worker;
    s.set_placement_policy(policy);
    let part = s.add_part("Part", PartInput::default(), None)?;
    let node = s.add("Synth", &synth, "org.oscairn.basic-synth")?;
    s.insert_into_part(part, 0, node, ChainPlace::default())?;
    s.commit()?;

    let mut workers = 0;
    for pid in children() {
        let command = read_to_string(format!("/proc/{pid}/cmdline")).unwrap();
        let limit: u64 = command.split('\0').nth(2).and_then(|l| l.parse().ok()).ok_or(format!("not a worker: {command:?}"))?;
        let limits = read_to_string(format!("/proc/{pid}/limits")).unwrap();
        let space = limits.lines().find_map(|l| l.strip_prefix("Max address space")).unwrap_or_default();
        assert!(limit > 0 && space.split_whitespace().next() == Some((4 * limit).to_string().as_str()), "worker {pid}, limit {limit}: {space}");
        workers += 1;
    }
    assert!(workers > 0, "the plugin plays in a worker");
    drop(s);
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}
