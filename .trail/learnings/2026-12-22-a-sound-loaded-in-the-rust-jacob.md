---
title: "A Sound loaded in the Rust Session must not take over a playing plugin, though it is read by the same code as a Performance"
author: Jacob
date: 2026-12-22
branch: opus-808-810-815-rust-session
cost: { minutes: 59, tokens: 789055 }
id: l-0e65075d
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/budget.rs
  - core/control/rust/tests/worker_sound_memory.rs
  - core/control/rust/src/rpc.rs
  - core/control/rust/src/session.rs
  - core/control/rust/src/session/export.rs
  - core/control/rust/src/session/performance.rs
  - core/control/rust/src/session/performance/import.rs
  - core/control/rust/src/session/performance/load.rs
  - core/control/rust/src/session/performance/sounds.rs
  - core/control/rust/src/session/sharing.rs
---

## Decided
The Rust Session reads a Sound as a one-part Performance. That read may claim, keep or adopt instances of the open Performance, which is right for a switch and wrong for a Sound: the part added played another part's instance. The read now says whether it is a Sound; a Sound may only join an engine already shared, as the C++ does.
A shared engine's group is asked of the engine when it is compared, not copied onto each node, so nodes added by any path are seen as one engine.
In the code: `read_value`'s `sound` in load.rs, `Graph::effect_source` in graph.rs.

## Tried and ruled out
Reading a Sound as a "fresh" load: fresh also stops it joining a shared engine, which the C++ allows when sharing is asked for.

## Watch out
The C++ says two notices when a Performance is opened over one whose plugin had refused its state: the refusal, and that a plugin of the last Performance "had stopped", since a stand-in counts as failed. A test that wants one notice needs a session of its own for each open.
The ports of a saved shared node are its context's (one output), so they are checked after the engine is shared, not on the bare plugin, which lists every bus.
A test that shows a mended gap may hide a second one: the save test found the Sound's fault only after the save and the load were right.
