---
title: "Rust Session assignments: what the transcripts cannot see yet (#23)"
author: Jacob
date: 2026-12-14
branch: rust-session-assignments
cost: { minutes: 30, tokens: 10500 }
id: l-bec05ea3
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/assignments.rs
  - core/control/rust/src/session/controller_input.rs
  - core/control/tests/transcripts/physical_controls.txt
---

Decided: physical_controls.cpp was ported into session/assignments.rs, and controllers.set (with json_rpc.cpp's controlGroup) came forward from the controller input section into this one, because assignments.controls and assignments.takeUp resolve against the device's groups: without them both answer nothing. The controller input itself (MIDI and panel input, pickup, positions, controllers.get/view) is still to come; controller_input.rs holds only the groups, ports and positions, and its invalidate() and set_unlinked() are empty until then. Watch out: (1) ResolvedControl.bank is not in assignments.controls' answer, and every group sits at position 0 until controllers.view is ported, so bank names, row names, a second bank or row of a kind, and the first-parameters fallback's second bank replay equal even when broken; the controller input's transcript must cover them. (2) The zones a Sound's assignment changes (inputFor) are left out of graph.get by zonesJson and this branch has no notes.controller, so tests/assignment_zones.rs checks them. (3) In the C++, an assignment step is usually labelled Mix, not Physical controls: a Sound's assignment rebuilds the part's wires, so the step also changes them and summarize names wires first; and a step is recorded only when nothing is staged. A transcript that wants the Physical controls label needs a commit, then a Performance-level change alone. (4) The C++ keeps a removed part's Sound assignments, and assignments.reset of that control then answers -32003 unknown part (resetControl's findPart); the Rust copies this.
