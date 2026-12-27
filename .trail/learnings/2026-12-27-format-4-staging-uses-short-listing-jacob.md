---
title: Format-4 staging uses short listing directory names for Windows MAX_PATH
author: Jacob
date: 2026-12-27
branch: opus-837-win-max-path
cost: { minutes: 9, tokens: 94332 }
id: l-a8a113f2
scope: repo
status: active
src: agent
touches:
  - core/package/rust/src/tests.rs
  - core/package/rust/src/read.rs
  - CMakeLists.txt
  - core/control/rust/src/files/library.rs
  - core/plugin-host/src/long_paths.manifest
  - core/control/rust/src/session/packages_install.rs
  - core/CMakeLists.txt
---

## Decided
The package reader's staging directory for each part uses `p0`, `p1`, … instead of the full 64-hex listing SHA-256. The old 64-char name, combined with the staging folder and a waveform's `Items/org.oscairn.sample-types.waveform/<64-hex>.owf` path, exceeded Windows' 260-char MAX_PATH on default installs.

Rust's std already handles long paths on Windows without a manifest (CMakeLists.txt line 181: "Rust's std needs neither"), so the manifest is only for C++ programs linked by CMake. The fix for Rust binaries is entirely in shorter names.

## Tried and ruled out
Adding the `longPathAware` manifest to Rust binaries: unnecessary, since Rust's standard library already uses the extended-length prefix internally on Windows.

## Watch out
The listing directory name is temporary (exists only during staging, then files are moved to their final locations). Nothing downstream depends on it being the listing's SHA-256. But if a future change stores the listing directory path in a file or message, it will show `p0` instead of the hash.

In the code: `read_into` in core/package/rust/src/read.rs:L185, `staged_paths_fit_under_windows_max_path` in core/package/rust/src/tests.rs. (#837)
