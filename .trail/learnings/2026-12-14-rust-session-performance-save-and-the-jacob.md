---
title: "Rust Session: performance.save, info and the save serials; saved files compared with ! files (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-14
branch: rust-session-performance
id: l-5e7a1c42
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/performance.rs
  - core/control/rust/src/session/undo.rs
  - core/control/tests/replay.py
  - core/control/tests/replay.cpp
  - core/control/rust/src/bin/oscairn-replay-rust.rs
---

## Decided
- A saved Performance is compared through a host line, `! files FOLDER`, in both drivers: each file's SHA-256 (a JSON file's without its info block, as contentHash cuts it) and each JSON file parsed. replay.py masks `hash`, `sha256` and `platform` in files answers against the transcript (they depend on the machine's paths and builds) and compares them between drivers, as render hashes are. So the Rust's performance.json is checked byte for byte outside the info block against the C++'s on one machine.
- Fresh IDs (16 hex digits under `id`, `revision`, `parent`) are renamed by value, not by key, so a revision's parent equal to the one before is still compared.
- The save state (serial_, floor_, saved_) lives in undo.rs: push numbers steps, a merge renumbers the last, dropping old steps moves the floor, clearHistory sets floor and saved, setInfo sets saved to MAX.

## Watch out
- `replay.py bless` keeps an old answer when the new one compares equal line by line; with fresh IDs that mixes IDs of two runs in one transcript. Strip the `<` lines before blessing a transcript with saves.
- std::to_chars writes 0.0001 as `1e-04` and 100000 as `1e+05` (shortest form, fixed on a tie); performance.rs's numeric does the same, checked against libc++'s output.
- A node with sound assets was refused by the Rust save at first; it saves them now, with their libraries (#667 items 7 and 8).
- Not ported yet: performance.load/reload and the switch. The Rust graph has no replacement plan (prepareReplacement, carryOver, takeNotes, publishReplacement, silent); those come first, in core/engine/rust/src/graph.rs over edit.rs's existing carry_over and ring_out.
