---
title: "Windows real-time and memory limits: what the system offers, and what could only be checked under Wine"
author: Jacob
date: 2026-12-22
branch: opus-165-167-win-desktop
cost: { minutes: 29, tokens: 348791 }
id: l-74b5e045
scope: repo
status: active
src: agent
touches:
  - core/engine/rust/src/recorder.rs
  - core/engine/rust/src/worker/sys_windows.rs
  - core/engine/rust/src/worker_host/ffi.rs
  - core/engine/rust/src/worker_host/mod.rs
  - core/engine/rust/src/worker_host/os_windows.rs
  - core/plugin-host/include/oscairn/plugin_host.h
  - core/plugin-host/src/plugin_host.cpp
  - core/plugin-host/src/worker_host.h
  - docs/rfcs/0041-windows-desktop.md
  - core/control/rust/src/files/library.rs
---

## Decided
- One start-up call for the engine and each worker does the timer and the memory locking on Windows, in Rust; the C++ engine's start-up function calls it. The 1 ms timer is held at every reliability level, locking only where the level asks.
- Windows can take the fine timer and the processor's speed back from a process with no visible window (Windows 11), and the engine never has one, so the process opts out of both. The two opt-outs are separate calls, because an older Windows may refuse the whole call for the bit it does not know.
- What a process can lock is bounded by its minimum working set (50 pages by default), so the minimum is raised by the size being locked, and lowered when it is let go.
- The per-worker Job Object refuses commit at four times the limit, not at it: at the limit a plugin would crash on a failed allocation before the supervisor could say it used too much memory.

## Tried and ruled out
- Locking future allocations: Windows has no such mode. It is reported as not done.
- Checking the Job Object's limit or a second unlock's failure under Wine: Wine ignores job memory limits and lets a second unlock succeed. The job limit test therefore fails under Wine; the Windows CI job is its first real check.

## Watch out
- The case rule for new library folders cannot be seen to fail on a Mac, whose disk already ignores case; run that mutation on Linux.
- Type-checking the control crate for MSVC on a Mac works with stub compiler and archiver scripts for the bundled SQLite; only linking needs a real toolchain.

In the code: `apply_memory_policy`, `fine_timer`, `lock_ranges` in core/engine/rust/src/worker/sys_windows.rs; `own_job`, `limit_memory` in core/engine/rust/src/worker_host/os_windows.rs; `new_folder` in core/control/rust/src/files/library.rs. The stubs: CC_x86_64_pc_windows_msvc makes an empty object for its -o, AR_x86_64_pc_windows_msvc an empty file for its -out:. (#167)
