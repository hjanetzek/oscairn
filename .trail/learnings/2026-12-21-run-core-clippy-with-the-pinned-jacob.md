---
title: Run core clippy with the pinned toolchain and --no-deps; a new empty Layout field must be stripped in the drawn-layouts comparison
author: Jacob
date: 2026-12-21
branch: batch-1220d
cost: { minutes: 27, tokens: 201781 }
id: l-afeb96c5
scope: repo
status: active
src: agent
touches:
  - core/control/rust/tests/files_vectors.rs
---

## Decided
Local clippy for the core crates runs as CI does: the toolchain pinned in the top CMakeLists (OSCAIRN_RUST_VERSION) and --no-deps. The default newer toolchain without --no-deps lints the vendored clap-sys and fails on a legacy numeric constant, which is not a fault in our code.

## Watch out
The Rust files vectors compare the Debug form of every drawn layout with what the old reader recorded. A field added to the layout model (RFC 0052 slice 12 added pickers) changes that form for every case, and 455 cases "draw otherwise" until the field's empty form is stripped before comparing, as the version 2 fields already are.

In the code:
- cargo +1.95.0 clippy --offline --no-deps --all-targets -- -D warnings -D clippy::indexing-slicing (in core/control/rust)
- core/control/rust/tests/files_vectors.rs layouts_drawn: the .replace(", pickers: []", "") chain
