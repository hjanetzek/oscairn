// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Rust Session reads the process's Rust hardware service directly.

#![allow(clippy::panic, clippy::unwrap_used)]

use oscairn_control::{JsonRpc, Session};
use oscairn_hardware_timeline::capabilities::from_profile;
use oscairn_hardware_timeline::service::{clear_current, set_current, Service};
use std::sync::LazyLock;

static SERVICE: LazyLock<Service> = LazyLock::new(|| {
    let profile = include_str!("../../../hardware/tests/simulated-profile.json");
    let capabilities = from_profile(profile).unwrap();
    Service::new(capabilities, Vec::new(), 0)
});

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        clear_current();
    }
}

#[test]
fn hardware_capabilities_come_from_the_rust_service() {
    let _reset = Reset;
    set_current(&SERVICE);
    let mut rpc = JsonRpc::new();
    let mut session = Session::new(48_000.0, 128).unwrap();
    let answer = rpc
        .dispatch(&mut session, br#"{"jsonrpc":"2.0","id":1,"method":"hardware.capabilities","params":{}}"#)
        .unwrap();
    assert!(answer.contains(r#""id":"sim0""#), "{answer}");
    assert!(answer.contains(r#""id":"sim-timer""#), "{answer}");
}
