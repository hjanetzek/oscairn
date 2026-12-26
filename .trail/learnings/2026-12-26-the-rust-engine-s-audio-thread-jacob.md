---
title: "The Rust engine's audio thread joins MMCSS itself on Windows, because cpal leaves its WASAPI thread at normal priority"
author: Jacob
date: 2026-12-26
branch: opus-257-windows-desktop
cost: { minutes: 1, tokens: 1520 }
id: l-2254c1fc
scope: repo
status: active
src: agent
touches:
  - core/engine/rust/src/device_thread.rs
  - core/engine/rust/src/worker/sys_windows.rs
---

## Decided
- On Windows the engine's audio callback joins MMCSS's "Pro Audio" task at critical priority on its first block of each stream, through the same call the plugin workers use. A thread joins once; later calls on it just say yes.
- The call allocates nothing (the task name is a fixed UTF-16 array), since it runs inside the audio callback.

## Tried and ruled out
- Trusting the device's thread to be real-time already: cpal 0.18 raises its WASAPI thread only with its `realtime` feature (audio_thread_priority), which this repo does not turn on. Without it the thread stays at normal priority.

## Watch out
- Wine's avrt functions are stubs that always succeed, so a Wine run checks the logic, not the scheduling; only a real Windows run (the Windows CI job's engine-core-cargo) checks that Windows registers the thread.

In the code: `EngineAudio::join` in core/engine/rust/src/device_thread.rs, `make_realtime` and `realtime_task` in core/engine/rust/src/worker/sys_windows.rs. Cross-build: rust:1-bookworm + gcc-mingw-w64-x86-64, target x86_64-pc-windows-gnu, --release, run in the opus681-wine image (amd64). (#167)
