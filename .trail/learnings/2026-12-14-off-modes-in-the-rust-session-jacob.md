---
title: "Off modes in the Rust Session; re-blessing transcripts for a new graph.get field (#477)"
author: Jacob
date: 2026-12-14
branch: issue-477-off-modes
cost: { minutes: 10650, tokens: 66083308 }
id: l-0124e537
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session.rs
  - core/control/tests/transcripts/off_modes.txt
  - core/control/tests/parts.cpp
---

Decided: graph.get's offMode is the effective mode (the node's own, else the default where it sits), not null when unset, because Part Edit (ui/src/edit.rs look()) draws a lane or user-branch plugin silent only from that field; the Performance file stores it only when set. The Rust Session ports graph.offMode, graph.get's offMode and its undo step, but not graph.enable (no disabled set there yet), so off modes change nothing audible in the Rust graph until enable is ported; its default knows only part chains (no lanes or buses in the Rust Parts yet). The no-click proof is control-parts rendering a wet-only delay switched off mid-tail against one left on, sample for sample: planting a cut for every off mode in compileWires failed it by 0.25.
Watch out: macOS sed -i on a transcript with non-UTF-8 bytes (json_protocol.txt, protocol_envelope.txt) fails with "illegal byte sequence" and leaves a .!PID!name.txt temp file in the transcripts folder, which control-replay then replays and fails. Use LC_ALL=C sed, and delete any .!* files before running. Adding a graph.get field touches nine transcripts; check the re-blessed diff is only that field and parameterRevision renumbering.
