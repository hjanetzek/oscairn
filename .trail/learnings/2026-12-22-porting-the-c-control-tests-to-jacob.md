---
title: "Porting the C++ control tests to the Rust Session: what they need to be true, and which gaps they found"
author: Jacob
date: 2026-12-22
branch: opus-23-inventory-last
cost: { minutes: 5, tokens: 308577 }
id: l-5fc7ee26
scope: repo
status: active
src: agent
touches:
  - core/control/rust/tests/control_source.rs
  - core/control/rust/tests/remote_client.rs
  - core/engine/rust/src/graph.rs
---

## Decided
Each C++ control test left without a Rust counterpart is its own Rust integration test, one binary per topic, because the environment and the plugin placement policy belong to the process. Tests the Rust Session does not pass yet are kept, ignored, with the issue that owns the gap in the ignore text, so closing the gap is removing the ignore.
Timed tests run apart from the rest, alone on the machine, because the ordinary suite loads it.

## Tried and ruled out
- Pacing the deadline test from an ordinary thread: macOS wakes it late, so it lost one block more than the C++ test. Make the thread real-time.
- Leaving the fixtures' folder as the shipped plugins' folder: a Session looking for a missing plugin loads each file there, and one fixture crashes when it is looked at. Tests that open or list use a folder with copies of their own plugins.
- Checking that an old node's id is refused right after a load: the old plugin still rings out and its id still answers. What the graph lists is what counts.

## Watch out
- A shared instrument's cost, guard and parts are the instance's, not one sound's.
- A Performance opened on any device layout but one stereo output failed in the Rust graph until its replacement took the device's own layout; a test with the default layout does not show that.
- Setting a sound's bus parameter as it is prepared is not what sends it to its bus: the shared context sets it again. Breaking the first alone changes nothing.

In the code: core/control/rust/tests/ (common/mod.rs: bundle, realtime, place), CTest control-rust and control-rust-timing, gaps in #810 and #795.
