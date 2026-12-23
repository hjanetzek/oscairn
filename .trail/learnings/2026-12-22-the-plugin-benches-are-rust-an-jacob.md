---
title: "The plugin benches are Rust: an ungated bench that plays silence still prints plausible times"
author: Jacob
date: 2026-12-22
branch: opus-23-benches
cost: { minutes: 63, tokens: 627801 }
id: l-56a0afc1
scope: repo
status: active
src: agent
---

## Decided
- The benches that play plugins sit inside the engine core crate (they read crate-private worker state), the graph bench in the control crate (it needs a Session), and the engine timing reader is a crate of its own, because it is installed on devices.
- One bench runs in ctest and must report held notes. In the code: `session-bench`, matched on `notes held at the end [1-9]`.
- The timing reader's test compares its report with one the C++ tool printed for the same exchange. In the code: `tools/engine-timing/rust/tests/exchange.txt` and `report.txt`.

## Watch out
- A Rust graph's audio side plays nothing until `begin_block` is called before `process`: the first port ran cleanly and printed 1 us blocks. Compare counts that do not move (processes, lanes, notes held), not only times.
- The Rust graph has no audio helper threads. With plugins or effects in the engine's own process, rendering in parallel gains nothing, where the C++ graph did (4 synths and delays: 74 us serial, 47 us parallel on a Mac; the Rust graph about 70 us either way). In workers both gain alike. Against the C++ benches, set `OSCAIRN_AUDIO_HELPERS=0` on the C++ side for a like comparison.
- A saved Performance loads plugins only from installed builds: to bench one, put the plugins under `Plugins/clap/ID@VERSION/PLATFORM/` in `OSCAIRN_DATA_HOME`.
