---
title: "Rust control layer, Session skeleton: the graph in Rust for Rust callers, process(), transport, parameters, notifications (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-12
branch: control-session-skeleton
cost: { minutes: 297, tokens: 10717839 }
id: l-66fae91b
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session.rs
  - core/control/rust/src/rpc.rs
  - core/control/rust/src/bin/oscairn-replay-rust.rs
---

## Decided
- The Rust Session plays a Rust graph (core/engine/rust/src/graph.rs), not the C++ Graph through a seam: Graph (control thread: nodes as oscairn_clap_host::Instance, the edit.rs and edit_notes.rs tables called directly, plan.rs's plan() on a plan::Input built in Rust, the core's notes, audio and run made as graph.cpp's compile makes them) and GraphAudio (audio thread: the plan playing, the block through the run's plugin table), sharing only atomics (Exchange: pending plan, retired ring, live gains). Session and SessionAudio split the same way; the note queue holds each 64-byte event as eight AtomicU64, so the control crate keeps unsafe_code = "forbid".
- protocol_basics.txt replays equal through the Rust, audio included: control-replay-rust compares the Rust's render hashes with the C++'s (same machine), so it is the process() differential. A planted velocity * 0.5 in Session::note failed it at the render hashes.

## Watch out
- The C++ replay driver's FNV-1a starts at 1469598103934665603, the standard basis with its last digit left out; the Rust driver copies that number, or every hash differs (silent blocks too).
- cargo fmt run in core/engine/rust reformatted the whole crate (budget.rs, run.rs, worker_host...); format new files with rustfmt --config-path on the file alone.
- Unported pieces answer -32601 in the Rust only: transport.set's clockOutputs, notes.send's input, the status, record, controllers and controls.changed topics. pads.get answers the default map (pads.set comes with PR 9). The skeleton graph hosts in-process CLAP plugins only; no worker placement, shared engines, lanes, taps, harmonies, listener or audio helpers yet.
