---
title: "A new control method needs the recorded fuzz answers written again, not only the transcripts' answers"
author: Jacob
date: 2026-12-23
branch: batch-1223a
cost: { minutes: 56, tokens: 189603 }
id: l-28160d37
scope: repo
status: active
src: agent
touches:
  - core/control/tests/vectors/answers.txt
  - core/control/tests/vectors/envelope_fuzz.txt.xz
  - docs/rfcs/0049-control-layer-in-rust.md
  - ".gitattributes"
  - core/clap-host/rust/tests/plugin_discovery.rs
  - core/clap-host/rust/tests/recorded/discovery-linux.txt
  - core/clap-host/rust/tests/recorded/discovery-macos.txt
  - core/control/CMakeLists.txt
  - core/control/README.md
  - core/control/rust/tests/library_scale.rs
---

## Decided
When a branch that adds a control method meets the recorded C++ answers, two records change: the answers for any new transcript, and the fuzz record, since every hello in it lists the methods. Only the new transcripts are recorded again, never the whole answers file: that would bring back the values struck out because they differ by machine.
The fuzz record is binary, so check it by unpacking both versions and taking the new method's name out of the changed lines: nothing else may differ.

In the code: `replay.py record` then `record --merge` with only the new transcripts, into core/control/tests/vectors/answers.txt; `envelope_fuzz.py --record FILE --driver CPP --count 20000` (seed 1, the default) for envelope_fuzz.txt.xz.

## Tried and ruled out
Asking the live C++ through every cargo test entry at once: the engine core's general entry fails there, because it does not set the paths of the discovery and sample pack oracles. Their own entries do, and pass.
In the code: OSCAIRN_ORACLE=live with engine-core-cargo fails; plugin-host-discovery-rust and samples-rust are the entries to run.

## Watch out
A Linux build of everything in a container held to 16 GB is killed while compiling the control layer at 12 jobs. It passes with 4 build jobs and 4 cargo jobs.
In the code: `CARGO_BUILD_JOBS=4 cmake --build build -j4`. (#23)
