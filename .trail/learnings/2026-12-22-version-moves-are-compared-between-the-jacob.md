---
title: "Version moves are compared between the C++ and Rust layers by replaying a move of saved Sounds, not Performances"
author: Jacob
date: 2026-12-22
branch: opus-792-rfc52-version-move
cost: { minutes: 37, tokens: 237196 }
id: l-bad9b257
scope: repo
status: active
src: agent
touches:
  - core/control/CMakeLists.txt
  - core/control/rust/src/bin/oscairn-replay-rust.rs
  - core/control/rust/src/session/performance.rs
  - core/control/rust/src/session/versions.rs
  - core/control/tests/replay.cpp
  - core/control/tests/replay.py
  - core/control/tests/transcripts/version_move_choices.txt
---

## Decided
A version move's documents are compared by a replay transcript run through both layers, so the whole document's hash is checked. It moves Sounds because the replay can give a saved Sound a fixed ID, which the move request must name; a Performance's ID is random and the replay has no way to set it.

In the code: core/control/tests/transcripts/version_move_choices.txt; `! sound-id`, `! plugin-store ... [LAYOUTS]`, `! version-job JOB`.

## Tried and ruled out
Comparing the moved files as they are: a moved document names the build in the run's own data folder, so even a Sound moved identically differs between runs, in the file's hash and in its info block's hash. The transcript writes over the data folder before listing the files, and masks the info hash.

In the code: `! replace FILE <data> DATA` before `! files`, `# mask hash`, `# mask pathHint` (the path also holds the platform), `# mask move`.

## Watch out
- Plain `cargo test` skips the version-move tests that need the plugin fixtures; ctest's control-rust sets them.
- The C++ move refuses a stored build whose own version is not the one asked for; the Rust move has no such check (read, not reproduced; noted on #792).
- In both layers a node that shares another node's engine keeps its item choices unfiltered.
