---
title: The indexing-slicing lint must be run on the control and layout crates alone; engine-core and clap-host already fail it
author: Jacob
date: 2026-12-21
branch: batch-1220c
cost: { minutes: 1, tokens: 1479 }
id: l-22e260cb
scope: repo
status: active
src: agent
touches:
  - core/clap-host/rust/src/bindings.rs
  - core/clap-host/rust/src/host.rs
  - ".github/workflows/ci.yml"
  - hosts/common/rust/tests/json_differential.rs
  - core/hardware/rust/tests/capabilities.rs
---

## Decided
Run the clippy indexing-slicing check on oscairn-control and oscairn-layout by themselves, because core/clap-host/rust/src/bindings.rs, core/clap-host/rust/src/host.rs and core/engine/rust/src (route.rs, run.rs and others) already fail it on main. CI's own clippy (.github/workflows/ci.yml, the `clippy --locked --no-deps` step) uses only -D warnings, and that passes.

## Watch out
oscairn-control depends on clap-host and engine-core, so a workspace-wide run with -D clippy::indexing-slicing fails in those crates first and never lints control. It looks like control was checked when it was not.
hosts/common/rust/tests/json_differential.rs and the other *_differential.rs files build their C++ oracle with the system `c++`. They skip on Windows because the Windows CI runner has no system C++ compiler, so they would fail there. core/hardware/rust/tests/capabilities.rs skips the same way.

In the code:
- from core/: cargo +1.95.0 clippy --offline --no-deps --all-targets -p oscairn-layout -p oscairn-control -- -D warnings -D clippy::indexing-slicing
- hosts/common/rust/tests/*_differential.rs: #![cfg(not(windows))]
