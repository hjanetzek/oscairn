---
title: "The renderer is Rust on the Rust graph; LV2 plays there offline only, and the C++ engine host stays until AudioEngine is Rust"
author: Jacob
date: 2026-12-22
branch: opus-23-hosts-shells
cost: { minutes: 156, tokens: 1133845 }
id: l-340cb661
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/ci.yml"
  - core/CMakeLists.txt
  - core/Cargo.lock
  - core/Cargo.toml
  - docs/rfcs/0049-control-layer-in-rust.md
  - hosts/README.md
  - hosts/engine/CMakeLists.txt
  - hosts/engine/rust/Cargo.toml
  - hosts/engine/rust/src/audio.rs
  - hosts/engine/rust/src/lease.rs
---

## Decided
- The headless renderer calls the Rust graph directly and replaced the C++ one. The engine's shell in Rust runs beside the C++ one, on the null device only and not installed, because the shipped engine still needs AudioEngine's devices, MIDI, panel, profiles and sound assets, which are not Rust.
- LV2 bundles load in a Rust graph only when it renders offline. In real time they are still refused: a Session that loaded one could not save it (no snapshot) and would wire one channel of its stereo pair. Issue 807 has the rest.
- In the code: core/engine/rust/src/lv2.rs, hosts/render/rust, hosts/engine/rust, oscairn_core_program in hosts/CMakeLists.txt.

## Tried and ruled out
- Comparing the renderers on CLAP chains only. 25 runs were equal while every LV2 bundle was refused, LV2 did not link on macOS, and a plugin with an ambiguous main bus rendered silence where the C++ one gave an error. Build with OSCAIRN_LV2=ON to test the renderer.

## Watch out
- A committed plan plays only after GraphAudio::begin_block; without it process gives silence and no error.
- cargo::rustc-link-arg in a library's build script reaches that crate's own tests only. A program using the crate needs rustc-link-lib and rustc-link-search.
- A Rust program loading sanitized plugins must be linked by the C++ driver with -Cdefault-linker-libraries=yes, or the ThreadSanitizer runtime does not link.
- engine-core-cargo tests the whole core workspace in 300 s: a new program in it is excluded there and given its own test.
