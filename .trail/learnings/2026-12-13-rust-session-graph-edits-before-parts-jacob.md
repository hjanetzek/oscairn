---
title: "Rust Session graph edits before parts (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-13
branch: rust-session-parts
cost: { minutes: 3, tokens: 5174 }
id: l-3d86ed97
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session.rs
---

Decided: graph.add/remove/connect/disconnect/commit went into the Rust Session before section 2 (parts, wires, undo), because the Rust Graph had no remove or disconnect and Session::syncWires only added routes: buildPart, removePart and every undo step need both. Session::sync_wires now diffs per channel against the staged routes and note connections (compileWires' existing/audio maps) and disconnects what no wire makes; the plan playing keeps a removed node's plugin alive through its Arc, so Graph::remove needs no removedHosts_ list. graph.enable, graph.role, graph.map/unmap and graph.replace stay -32601: enable needs the disabled set and draining, map needs macros. Watch out: replay.py bless keeps an old answer that differs only by a clock value, so adding a graph.get to a blessed transcript and blessing again mixes two runs' parameterRevision seeds and the C++ then fails its own transcript; blank every answer line (sed 's/^< .*/</') before re-blessing. A check that a later check repeats with the same code hides from the replay (graph.connect's 'Port/channel routing requires an audio connection' behind 'Expected a number'): the transcript needs a case that passes the later check.
