---
title: The Rust control layer builds its own copy of samplepack rather than fetching it or keeping a second reader
author: Jacob
date: 2026-12-22
branch: opus-809-816-rust-polish
cost: { minutes: 49, tokens: 682926 }
id: l-2b3f016a
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/samples.rs
  - core/control/rust/src/sys.rs
  - core/control/rust/src/files/library.rs
  - core/control/rust/src/session/export.rs
---

## Decided
- The Rust session reads, checks and writes sample packs through the samplepack library itself, from a copy of its source in this repository. A test fails when the copy and the commit the C++ links differ.
- The hand-written pack reader that was in the Rust is gone: installing needs full verification and writing, and a second implementation of the format would have had to grow to match.
- An archive's samples and waveforms are stored before its item types are installed, as in the C++.

## Tried and ruled out
- A cargo git dependency on samplepack: device builds run cargo offline with only the crates the lock files list from crates.io, so it cannot be fetched there.

## Watch out
- An item type whose package is not installed is dropped when the library opens, unless something it keeps is stored here. A test that sets up a device by hand has to put the samples and waveforms in place before the session opens, or the export says no type keeps them.
- Sample packs are mapped, not read, and on Linux they are mapped unreadable, unlocked, then made readable: with memory locked, a plain mapping would read in and lock the whole pack.

In the code: core/control/rust/vendor/README.md, core/control/rust/src/session/samples.rs, `Mapping` in core/control/rust/src/sys.rs, `forget_orphans` in core/control/rust/src/files/library.rs, ctest `control-samplepack-vendor`. (#809)
