---
title: "A library path given to a Rust crate's build script must be passed on as a folder and a name, or crates that depend on it do not link"
author: Jacob
date: 2026-12-22
branch: opus-23-rust-midi-out-and-lv2
cost: { minutes: 49, tokens: 232531 }
id: l-d6b432e8
scope: repo
status: active
src: agent
touches:
  - core/control/tests/transcripts/lv2/lv2_plugins.txt
  - core/control/tests/transcripts/parts_midi_out_play.txt
  - core/lv2-host/tests/fixture.cpp
  - core/lv2-host/tests/fixture.ttl
  - core/lv2-host/tests/manifest.ttl.in
  - core/lv2-host/rust/build.rs
---

## Decided
The Rust LV2 host passes lilv on as a link search folder and a library name, never as a raw linker argument.

## Tried and ruled out
A raw linker argument with the library's full path: cargo applies it only to that crate's own tests and programs. Its own tests linked, so it looked right until the control layer depended on it.

## Watch out
- Plain cargo test of the LV2 host outside CMake does not find lilv; it needs the environment CMake sets.
- A test section can say what it does not do: "with no instrument" kept a split's first instrument, so two paths of a part's MIDI out had no test. Breaking the code on purpose showed it.
- Leaving out the MIDI taps when a Performance opens is not seen by any transcript, even with a note in the first block.

In the code: core/lv2-host/rust/build.rs (cargo::rustc-link-search and rustc-link-lib, not rustc-link-arg); OSCAIRN_LV2_LIBS=$(pkg-config --libs lilv-0 | tr ' ' '|'); core/control/tests/transcripts/parts_midi_out_play.txt.
