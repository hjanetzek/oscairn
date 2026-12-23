---
title: "A test plugin must not keep a host pointer past its instance: on Linux the module stays loaded"
author: Jacob
date: 2026-12-23
branch: batch-1222c
cost: { minutes: 98, tokens: 290046 }
id: l-dde32fcd
scope: repo
status: active
src: agent
touches:
  - core/control/CMakeLists.txt
  - hosts/engine/tests/asset_synth.cpp
  - hosts/plugin-core/rust/tests/plugin_core.rs
  - core/CMakeLists.txt
  - core/plugin-host/src/rust_worker_main.c
  - core/clap-host/rust/src/state.rs
  - core/control/rust/tests/common/mod.rs
  - core/control/rust/tests/damaged_state.rs
  - core/control/rust/tests/session.rs
  - core/control/rust/tests/shared_parts.rs
---

## Decided
- The Asset Synth fixture forgets a host when its instance is destroyed. It used to keep the first host its module ever had.

## Tried and ruled out
- Reproducing the crash on macOS, also under Guard Malloc with 120 loaded runs: always clean, as macOS unloads the module between Sessions and its statics start anew.
- Loading the plugin from a second copy so that each Session has a module of its own: since the builds a process added count for every Session in it, as in the C++, a Performance loads the first copy again.

## Watch out
- A crash only on Linux in a test that opens several Sessions in one process: look for statics in the plugin first.

In the code: `first` in hosts/engine/tests/asset_synth.cpp, `ADDED` in core/control/rust/src/session/performance/load.rs, plugin-core-rust in ctest. (#813)
