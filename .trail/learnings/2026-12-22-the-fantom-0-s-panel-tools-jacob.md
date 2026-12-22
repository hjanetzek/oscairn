---
title: "The FANTOM-0's panel tools are Rust; the C++ holder stays only as the port's reference"
author: Jacob
date: 2026-12-22
branch: opus-23-fantom-tools
cost: { minutes: 19, tokens: 339302 }
id: l-f6a9e9a9
scope: repo
status: active
src: agent
touches:
  - devices/roland-fantom0/CMakeLists.txt
  - devices/roland-fantom0/include/oscairn/panel_reader.h
  - devices/roland-fantom0/rust/Cargo.toml
  - devices/roland-fantom0/rust/src/bin/oscairn-panel-dump.rs
  - devices/roland-fantom0/rust/src/bin/oscairn-panel-holder.rs
  - devices/roland-fantom0/rust/tests/panel_holder_process.rs
  - devices/roland-fantom0/rust/tests/panel_tools.rs
  - docs/developer-guide.md
---

## Decided
The panel dump and the panel holder that ship are Rust. The C++ holder function stays, unshipped, because the differential test and the C++ panel tests run it; it goes when the engine's C++ panel reader goes.
The C tools (the held-key check and the tickgen reset) were left in C: they are not part of the C++ removal.

## Watch out
A test of the holder's signals needs the holder on its process's main thread: the Rust test harness runs tests on other threads, and the signal then does not wake the wait. So that test has no harness.
On macOS an accepted socket takes the listener's non-blocking and signal flags, on Linux it does not. A holder that forgets to set them on each reader passes on macOS and fails only on Linux, and the takeover guard needs /proc: run these tests on Linux too.
A Rust program ignores SIGPIPE, so a dump piped to another program never ended with it until the default was put back.

In the code: devices/roland-fantom0/rust/src/bin, tests/panel_holder_process.rs, tests/panel_tools.rs, hold_panel in src/panel_reader.rs.
