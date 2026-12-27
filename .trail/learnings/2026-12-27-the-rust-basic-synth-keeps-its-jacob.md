---
title: "The Rust Basic Synth keeps its sounds in the SDK's sound contexts, and a sound bus the host never activated plays into main"
author: Jacob
date: 2026-12-27
branch: opus-452-rust-basic-synth
cost: { minutes: 44, tokens: 361821 }
id: l-3ab53264
scope: repo
status: active
src: agent
touches:
  - sdk/rust/oscairn-plugin/src/ffi.rs
  - sdk/rust/oscairn-plugin/src/lib.rs
  - plugins/basic-synth/rust/tests/sounds.rs
  - docs/plugin-porting.md
  - plugins/basic-synth/rust/src/lib.rs
---

## Decided
The Rust Basic Synth no longer carries its own port of the C++ Engine's context array: its sounds live in the SDK's `contexts::Contexts`/`Playing` (the main thread prepares, selects and discards while blocks run; the audio thread pins a sound while a voice sounds). Its voices, voice-budget order and the `oscairn-synth-2` state text stay its own. With that it offers oscairn.sound-contexts draft 5, sound-snapshots (ring-out, choke, one sound saved alone), preset discovery with its five factory presets prepared as sounds, and audio-ports-activation, so it is the primary build again and the C++ source is only the test fixture.

Two SDK additions were needed for parity with the C++ Engine:
- `Block::output_routed(port)`: true only for outputs the host has set active. The C++ plugin treats a bus never named in set_active as inactive and plays it into main (docs/plugin-porting.md says plugins must); `output_active` keeps CLAP's default of every port active.
- A parameter flush calls `begin_block` for SOUND_CONTEXTS plugins, as the C++ paramsFlush applied queued selections before its events.

## Tried and ruled out
- Changing the SDK's starting port mask to "main only": the SDK's own test (a port is active until the host says not) holds CLAP's rule, so a second mask was added instead.
- `cargo fmt` on the plugin: the ported file was never rustfmt-clean, and it rewrites about 300 untouched lines. Format only new code.

## Watch out
- Sound names must be UTF-8 now (the SDK's names are Strings); the C++ took any bytes.
- The SDK's sound_values returns at most the capacity given; the C++ returned 14 regardless.
- A released note takes about a second to end (0.12 s release to 1e-4), so a test that waits for a sound to become discardable must render that long.

In the code:
- plugins/basic-synth/rust/src/lib.rs: SynthSounds (Sounds), Factory (Presets), apply_selections, begin_block, save_state/save_sound/load_foreign
- sdk/rust/oscairn-plugin/src/ffi.rs: routed mask, params_flush calling begin_block
- plugins/basic-synth/rust/tests/sounds.rs
