---
title: "Rust Session: off plugins, played-change ramps, pools, panic, panel controls (#667, #683)"
author: Jacob
date: 2026-12-16
branch: rust-session-667
cost: { minutes: 11838, tokens: 68677792 }
id: l-b887b0e5
scope: repo
status: active
src: agent
touches:
  - core/engine/rust/src/graph.rs
  - core/control/rust/src/session/parts.rs
  - core/control/rust/src/session/performance/pool.rs
  - core/control/rust/src/session/controller_input.rs
  - core/control/tests/replay.cpp
---

## Decided
- The Rust graph had no played-change ramp: Graph::commit(ramped) only passed `ramped` to the planner (which turns off plugin grouping) and begin_block adopted plans with rampGains false, so every route taken out was cut where the C++ fades it over 5 ms. It now ports graph.cpp's commit: end_routes before the compile, the plan compiled from `planned` (routes plus those ending), committed, settle_at, and the plan's ramp_gains given to rust_core_run_adopt. Any Rust render that switches something during play depended on this; graph.enable was the first transcript to show it.
- #683 is done as the pool's layout only (performance/pool.rs): a plain instrument saves `snapshot` = "pool 1 ..." with its instance under 0/, and loads it back; a pool with sounds beside its default is refused, since the Rust has no sounds.prepare. The C++ PreparedInstrument also changes the switch (a plain instrument has sound contexts there, so the beside path), which the layout alone does not give.
- Panel controls replay through two new host lines in both drivers: `! panel KIND COUNT ROLE FUNCTIONS FOLLOWS REST JUMP` (Session::setHostControllers) and `! control NAME KIND VALUE` (controllerControl), answered `< {"played":B}`.
## Watch out
- The lifecycle fixture is not a plain instrument (its audio-ports callback answers 1 for inputs too), so the C++ does not pool it; the sample fixture is the one, and plays only with OSCAIRN_SAMPLE_FIXTURE_TONE.
- A missing pool snapshot is not refused: the node stands in (restoreOrStandIn) and its files are saved back as they were, so a later save of that Performance has no node snapshot. Put such a case last in a transcript.
- A controller in a transcript needs controllers.set's "ports" naming the input, then `! input`, a render, and controllers.view {"part":N} before knobs play; assignable buttons are numbered from button:101.
- After a planted break is restored, rebuild the Rust replay driver before the next run, or it replays the broken build.
