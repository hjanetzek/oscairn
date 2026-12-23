---
title: "A test must not copy a plugin over one it loaded before: Linux keeps the module, and the next load crashes"
author: Jacob
date: 2026-12-23
branch: batch-1223a
cost: { minutes: 6, tokens: 288261 }
id: l-84fa227d
scope: repo
status: active
src: agent
touches:
  - core/control/rust/tests/common/mod.rs
  - core/engine/rust/src/samples.rs
  - hosts/audio/CMakeLists.txt
  - core/control/rust/src/files/repository.rs
  - core/control/src/repository.cpp
---

## Decided
The Rust Session tests' helper that copies a plugin into the test's own folder leaves a copy that is already there. It used to write it again each time a test asked, and the second load in one process then crashed.
Why: the fixture has symbols that Linux makes unique in a process, so the first copy stays loaded after its Session ends. Writing its file again first cuts it to nothing, which throws away the module's own changed pages, and they come back from the file without their relocations.
In the code: `bundle` in core/control/rust/tests/common/mod.rs; `import_nodes`, whose tests save twice.

## Tried and ruled out
Taking it for one of the runner's flakes: it passed on macOS, in an arm64 container and in several CI jobs before it failed once. Looped in a container it crashed in 33 of 100 runs, and in 119 of 200 under load. The two tests that copy twice, each run alone, crashed every time; one thread for all three never did, as another test's copy was the one that stayed loaded.

## Watch out
A segfault inside dlsym, with a symbol table address that is only a small offset, means a loaded library's file was overwritten. This is separate from a plugin keeping a host pointer in a static, which also crashes only on Linux.
macOS does not show it: it unloads the module between Sessions. (#819)
