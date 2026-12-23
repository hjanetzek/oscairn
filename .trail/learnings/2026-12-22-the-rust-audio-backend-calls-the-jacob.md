---
title: "The Rust audio backend calls the audio device crate directly, and is tested on ALSA's file plugin"
author: Jacob
date: 2026-12-22
branch: opus-23-audio-cpal-live
cost: { minutes: 26, tokens: 347100 }
id: l-2380fa5f
scope: repo
status: active
src: agent
touches:
  - hosts/README.md
  - hosts/audio/CMakeLists.txt
  - hosts/audio-device/src/core.rs
  - hosts/audio-device/src/host.rs
  - hosts/audio-device/src/lib.rs
  - hosts/audio-device/tests/core.rs
  - hosts/audio/cpal_backend_oracle.cpp
  - hosts/audio/rust/Cargo.lock
  - hosts/audio/rust/Cargo.toml
  - hosts/audio/rust/src/cpal_backend.rs
---

## Decided
The Rust engine shell opens audio through the audio device crate's own Rust API; the C table the C++ engine loads is a thin layer over that same API. One implementation, so there is no second copy of the cpal code and no Rust to C to Rust hop.
Live streams are tested without a sound card: ALSA's file and null plugins drive cpal's real thread, and what was played is read back from the file bit for bit.

## Tried and ruled out
Writing the cpal streams again inside the audio host crate: it would have been a second copy of code already in Rust.
Letting cargo choose crate versions for the changed locks: it picked newer ones than the device bundle carries. The versions were pinned to the audio device crate's instead, so the bundle's crate list did not change.

## Watch out
The audio host crate now needs ALSA's development files on Linux, which the oscairn-ci-rust image lacks.
Its CTest runs offline and relies on the build having fetched the audio device crate's crates first.
No CI job runs that CTest: it exists only with the engine option on, and the one Linux job with it on selects other tests by name.
The device list's input or output direction cannot be told apart on these ALSA plugins (every hint is both ways), so a swapped flag there is not caught.

In the code: hosts/audio-device/src/host.rs, hosts/audio/rust/src/cpal_backend.rs, hosts/audio/rust/tests/cpal_live.rs; audio-rust CTest; os/scripts/ui-crates.py --check; ci.yml control-rust runs -R '^(engine-|control-replay)'.
