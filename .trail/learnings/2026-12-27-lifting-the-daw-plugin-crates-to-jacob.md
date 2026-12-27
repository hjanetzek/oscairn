---
title: "Lifting the DAW plugin crates to Windows (CLAP, #943)"
author: Jacob
date: 2026-12-27
branch: opus-943-daw-windows
cost: { minutes: 18, tokens: 224916 }
id: l-13cd0fae
scope: repo
status: active
src: agent
touches:
  - hosts/plugin-core/rust/src/lib.rs
  - hosts/plugin-core/rust/src/state.rs
  - hosts/plugin-clap/rust/src/lib.rs
  - hosts/plugin-clap/rust/src/gui.rs
  - hosts/CMakeLists.txt
  - hosts/plugin-core/CMakeLists.txt
  - hosts/plugin-clap/CMakeLists.txt
  - hosts/plugin-clap/rust/Cargo.toml
  - hosts/plugin-clap/rust/tests/clap_gui.rs
  - hosts/plugin-clap/rust/tests/clap_shell.rs
---

## Decided
Lifting plugin-core and plugin-clap to Windows: OsStrExt (Unix-only) replaced with as_encoded_bytes/from_encoded_bytes_unchecked (Rust 1.74+, cross-platform); CLAP_WINDOW_API_WIN32 added alongside Cocoa/X11 in gui.rs; worker_beside() on Windows uses GetModuleHandleExW/GetModuleFileNameW; test files use LoadLibraryA/GetProcAddress behind cfg(windows) instead of dlopen/dlsym; CMakeLists wire MSVC linker flags (exports.def, /INCLUDE:clap_entry) and Windows system libraries.

In the code:
- hosts/plugin-core/rust/src/state.rs: as_encoded_bytes / from_encoded_bytes_unchecked
- hosts/plugin-clap/rust/src/gui.rs: three-way API constant (Cocoa/Win32/X11)
- hosts/plugin-clap/rust/src/lib.rs: cfg(windows) worker_beside with Win32 FFI
- hosts/plugin-clap/rust/tests/clap_gui.rs: Windows window module (CreateWindowExW)
- hosts/plugin-core/CMakeLists.txt: MSVC lib name, exe suffix, system libraries
- hosts/plugin-clap/CMakeLists.txt: exports.def, MSVC linker flags

## Watch out
- from_encoded_bytes_unchecked is unsafe; the safety invariant is that the bytes came from as_encoded_bytes on the same platform, or from a portable (UTF-8) path in a saved state.
- The Windows clap_gui test returns None from plugins_window() (skipping the sub-test) because Win32 message-pump-driven windows need a real message loop to embed; a CI-safe solution would need a test fixture with a message pump.
- trail check flags these changes against LV2 learnings (broad "plugin" matches); they are false positives since no LV2 code is involved.
