---
title: "Tests of where a plugin runs read engine.timing, not session.status's workers"
author: Jacob
date: 2026-12-22
branch: opus-23-worker-host-tests
cost: { minutes: 7, tokens: 160429 }
id: l-0fbb0f7f
scope: repo
status: active
src: agent
touches:
  - core/control/rust/tests/hostile_notes.rs
  - core/control/rust/src/session/budget.rs
---

## Decided
- A test that asks whether plugins play in a worker or in the engine reads the instances of engine.timing.
- The hostile note effect's and lost worker's Rust tests make their shared instruments live, not from a saved Performance, until the Rust load forms shared instances (#795).

## Tried and ruled out
- Asking session.status for its workers: a plugin is listed there only once its worker's supervisor has read CPU time, every 100 ms. A short test finished before that and failed under ctest once.
- Loading Samplers with a sample in a Rust Session test: samples resolve through the host's asset store, which only the C seam lends to a Session.

## Watch out
- An ignored test holds the check that measuring asks a worker seldom. It passed with #795 merged and measuring asking only every 200 ticks; take the ignore off with that fix.

In the code: core/control/rust/tests/hostile_notes.rs, native_effects.rs, measure_lost_worker.rs, residents.rs; Session::measure, warm_memory and tend_residents in core/control/rust/src/session/budget.rs.
