// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC drivenbymoss (draft): the DrivenByMoss host looks for USB controllers once a second, not on every control tick. A
//! binary of its own: it sets OSCAIRN_DRIVENBYMOSS for its process (the environment is shared by a binary's tests).
#![cfg(feature = "drivenbymoss")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use oscairn_control::session::Session;
use std::time::{Duration, Instant};

#[test]
fn the_usb_controllers_are_looked_for_once_a_second_not_on_every_tick() {
    // The only test of this binary, before any thread of it starts.
    std::env::set_var("OSCAIRN_DRIVENBYMOSS", "1");
    let mut session = Session::new(48000.0, 256).expect("session");
    assert_eq!(session.drivenbymoss_usb_scans(), 1, "once, as the Session is made (before the engine opens its ports)");
    let start = Instant::now();
    let mut ticks = 0;
    while start.elapsed() < Duration::from_millis(300) {
        session.service().expect("service");
        ticks += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ticks > 20, "{ticks} control ticks");
    assert_eq!(session.drivenbymoss_usb_scans(), 1, "no other scan within a second, over {ticks} ticks");
}
