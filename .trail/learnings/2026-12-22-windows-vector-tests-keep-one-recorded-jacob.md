---
title: "Windows vector tests: keep one recorded file, handle Windows differences narrowly in the test, and check from a Mac with a cross-build under Wine"
author: Jacob
date: 2026-12-22
branch: opus-681-win-vectors
cost: { minutes: 27, tokens: 131384 }
id: l-db74a834
scope: repo
status: active
src: agent
touches:
  - core/control/CMakeLists.txt
  - core/control/rust/tests/files_vectors.rs
  - core/control/tests/files_vectors.cpp
  - core/plugin-host/src/posix_win32.h
  - core/control/rust/src/files/versions.rs
  - core/control/src/versions.cpp
---

## Decided
- One recorded vectors file for every platform. A Windows difference is mapped in the test only for the exact output or the exact error expected, so any other difference still fails.
- An item path in a move journal is refused if it has any root, not only if it is absolute: on Windows a path with a leading slash, or a drive letter without a slash, is not absolute but still leaves the data folder.

## Tried and ruled out
- Type-checking for the MSVC target on a Mac: the bundled SQLite needs Windows C headers, so its build script fails.
- An unoptimized Windows test binary under Wine on Apple silicon: not finished after 10 minutes. Build it optimized.

## Watch out
- When this was saved, neither test had run on Windows or Wine with the change, and the C++ Windows branches had not been compiled (Docker was stuck). The Windows CI job is the first real check.
- Other "is absolute" checks on untrusted paths may have the same gap on Windows; they were listed, not audited.

In the code: `rooted` in core/control/rust/src/files/versions.rs, `has_root_path` in core/control/src/versions.cpp, the Windows branches of both files_vectors tests, `LOCK_SH` in core/plugin-host/src/posix_win32.h. The cross-build: target x86_64-pc-windows-gnu with mingw-w64 in a rust container, CARGO_PROFILE_DEV_OPT_LEVEL=2, run in an amd64 Debian container with wine. (#681)
