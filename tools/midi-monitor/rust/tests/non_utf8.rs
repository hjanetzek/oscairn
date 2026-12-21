// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(unix)]

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::CommandExt;
use std::process::Command;

const OK: &str = "ok: the MIDI monitor's lines and table\n";

fn assert_self_test(output: std::process::Output) {
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), OK);
}

#[test]
fn non_utf8_trailing_argument_does_not_abort() {
    let output = Command::new(env!("CARGO_BIN_EXE_oscairn-midi-monitor"))
        .arg("--self-test")
        .arg(OsString::from_vec(vec![0xFF]))
        .output()
        .unwrap();
    assert_self_test(output);
}

#[test]
fn non_utf8_program_name_does_not_abort() {
    let output = Command::new(env!("CARGO_BIN_EXE_oscairn-midi-monitor"))
        .arg0(OsString::from_vec(vec![0xFE]))
        .arg("--self-test")
        .output()
        .unwrap();
    assert_self_test(output);
}
