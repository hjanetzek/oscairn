---
title: "Rust Session: performance.load and the switch; two Rust graph divergences and a missing notes.controller found by performance_switch.txt (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-14
branch: rust-session-switch
id: l-7b3d2e91
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/performance/load.rs
  - core/engine/rust/src/graph.rs
  - core/control/rust/src/rpc.rs
---
## Decided
- The load is ported without a budget (every change seamless), sharing, workers, prepared Performances or stand-ins. A document using what the Rust Session cannot hold (shared engines, assets, splits, buses, sends, scenes, controls, assignments, mappings, roles, plugins off, a key or master not the default) is refused, never opened with it lost.
- The read wires are compiled into the replacement graph by swapping it into the Session for one compile_wires call (open), not by a second compile function.
## Found (each was a render-hash difference against the C++)
- graph.rs compile read the draining list as `count` u32s, but `edit_notes::draining` returns pairs: every draining note connection was live, so a note played after a switch also reached the last Performance's instance.
- The C++ carryOver gives fresh counters to a node at every change, including one already retiring (edit_nodes' carry_over clears the flag, so setRetiring always runs). The Rust graph kept the old counters, so leaving nodes rang out (and the revision moved) when the C++'s did not.
- notes.controller was never ported to the Rust; as a notification its -32601 was silent, so the sustain pedal did nothing.
## Watch out
- performance_switch.txt cannot tell a kept instance from one claimed with sounds beside (they sound alike), and renders too few blocks for anything to ring out in the C++ (fresh counters at every change): tests/performance_switch.rs covers those two.
- The take_notes of a kept instance is not observable in the transcript either (its held note is in the instance before the reload).
