---
title: An offline test can miss a crate on CI even when another lock names its version
author: Jacob
date: 2026-12-22
branch: batch-1222b
cost: { minutes: 81, tokens: 616423 }
id: l-75313263
scope: repo
status: active
src: agent
touches:
  - core/control/rust/tests/packages_install.rs
  - hosts/audio/rust/Cargo.lock
  - core/control/CMakeLists.txt
  - ".github/workflows/release.yml"
  - docs/releasing.md
  - ".github/workflows/ci.yml"
  - core/CMakeLists.txt
  - core/control/rust/tests/refused_state.rs
  - core/control/rust/tests/refused_state_restart.rs
  - core/control/rust/tests/worker_count.rs
---

## Decided
A crate with its own lock whose tests run offline takes core's versions wherever core has the crate. Cargo downloads only what a platform's build needs, so a version named in a second lock may never be downloaded there.

In the code: `audio-rust` failed in the Linux control-rust job with "failed to download `cc v1.12.0`". `hosts/audio-device/Cargo.lock` names cc 1.12.0, but on Linux nothing in the build compiles it; core's is 1.14.0. `hosts/audio/rust/Cargo.lock` now has core's cc, find-msvc-tools and memchr.

## Tried and ruled out
Comparing the locks alone: every version was in one of the two, so the lock looked right. What showed the gap was `cargo tree --target x86_64-unknown-linux-gnu` for the crate against the same for core and the audio device, and the "Downloaded" lines of the CI log.

## Watch out
- A Mac with a full cargo cache never shows this.
- A test that compares a restored folder must leave file times out: the installer's backup copy kept them on macOS and not on Linux, so the failed-install test passed locally and failed in CI. Size, hash and path are what matter.
- A cargo test registered in CTest runs in CI only where a job's `-R` filter names it; `audio-rust` had run in no job.
