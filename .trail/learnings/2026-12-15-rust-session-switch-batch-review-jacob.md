---
title: "Rust Session switch batch review: the take path needs a plugin without sound snapshots; what open and publish must hand on (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-15
branch: batch-rust-performance
id: l-9f2c4e81
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/performance/load.rs
  - core/engine/rust/src/graph.rs
  - core/control/tests/transcripts/performance_switch_state.txt
---
## Found
- read gave taken playing instances their state before parsing parts and wires; a document refused there left the playing instance with its state. The C++ gives it last, after the whole document.
- publish_replacement must swap param_targets and control_targets and set planned (graph.cpp's notePlanned); open must reset scenes, controls and the master, and read each node's offMode.
## Watch out
- With basic_synth a playing instance is always claimed with sounds beside, and the delay offers effect contexts, so neither reaches read's take of a playing instance. The transpose fixture (no sound snapshots, no effect contexts) does; it is now passed to the replay tests.
- A parameter set by params.set reaches a plugin's saved state only after a render; put `! render` between params.set and performance.save.
- The lifecycle fixture never goes silent, so it is never free to take.
- replay.py run compares an error's presence, not its message: a refusal for another reason (an unknown field) passes against a C++ refusal.
