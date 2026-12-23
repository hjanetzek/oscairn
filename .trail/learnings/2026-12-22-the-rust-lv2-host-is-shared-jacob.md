---
title: The Rust LV2 host is shared between its two threads instead of borrowed by one
author: Jacob
date: 2026-12-22
branch: opus-807-rust-lv2
cost: { minutes: 1, tokens: 15117 }
id: l-2fa08a29
scope: repo
status: active
src: agent
touches:
  - core/lv2-host/rust/src/host.rs
  - core/engine/rust/src/lv2.rs
  - core/control/rust/tests/lv2.rs
---

## Decided
The LV2 host's calls take a shared reference, and each piece of state has a named owner: the audio thread, the control thread, or whoever holds the gate that keeps rendering out while state is saved or loaded. The control and audio threads call it at the same time, so an exclusive reference per call was two exclusive references to one object, which is undefined behavior even when the fields never collide. A lock would have fixed that too, but the audio thread may not wait.

This replaces what the renderer's learning says about LV2 being refused in real time: the Rust Session now plays it.

In the code: `Host` in `core/lv2-host/rust/src/host.rs`; the doc comment there says who owns each cell.

## Tried and ruled out
- Comparing the left and right channels to prove a stereo effect is wired to both mono ports: it still passed with only the first port in the bus. The recorded transcript `lv2_plugins.txt` in the control replay catches that break.
- Fifty saves in a row while playing, to show that a save takes in the queued parameter changes: it passed with the queue ignored. Saving a loud and a quiet state and loading each back catches it.

## Watch out
- CI runs these tests (ctest control-rust, in the job that builds with LV2), but its lint step has no `lv2` feature, and no job links the engine with `OSCAIRN_CONTROL=rust` and `OSCAIRN_LV2=ON` together: run clippy with the feature and that build locally.
- No thread sanitizer run has been made on the Rust side.
