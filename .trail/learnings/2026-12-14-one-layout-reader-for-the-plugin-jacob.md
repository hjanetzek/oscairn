---
title: "One layout reader for the plugin check and the UI (RFC 0049 step 2): oscairn-layout"
author: Jacob
date: 2026-12-14
branch: rust-files-layout
cost: { minutes: 10844, tokens: 66133822 }
id: l-997796f7
scope: repo
status: active
src: agent
touches:
  - ui/src/plugin_layout.rs
  - core/control/tests/files_vectors.cpp
  - core/control/rust/tests/files_vectors.rs
---

Decided (orchestrator): layouts are read by one crate, core/layout/rust (oscairn-layout, no dependencies), which both workspaces build: the core workspace through oscairn-control, the UI by a path dependency. It holds the sheredom-equal JSON reader too (moved from oscairn-control, which re-exports it as oscairn_control::json). `check` is layout.cpp ported function by function; `read` runs the check first and builds the UI model only from a file it passes, so the UI now draws exactly what the plugin check passes and logs the check's words otherwise. Listed differences against the old UI reader (serde_json, lenient): it drew files the check refuses (unknown fields, wrong types) and refused files the check passes (an empty page, a detail before its table, 1.0, -0, "" or " 0" as whole numbers); a key twice now takes the first value, as the check reads it.

Watch out: the C++ check hangs on some hostile files, so those are Rust-only tests (core/layout/rust/tests/hostile.rs). A table of 10^18 rows whose column has no {i} resolves the same parameter 10^18 times: the Rust resolves it once (a column with {i} fails within one more row than there are parameters). A detail inside a detail walks 64^depth: the Rust checks each detail once (its answer does not depend on the outer row). A place at 2^63 or a place whose x + w overflows passes the C++ (cast and signed overflow, platform-dependent): the Rust refuses it. read caps what it draws at MAX_ITEMS (65536).

layouts-drawn.txt is the old UI reader's output, recorded once (it cannot be re-recorded: that reader is gone). layout-params.json is the UI's parameter lists the cases read against (FM fixture, organ, PART page parts 10 and 12, gain, two made-up sets).
