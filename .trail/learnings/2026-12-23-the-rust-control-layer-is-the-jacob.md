---
title: The Rust control layer is the default; a passing test run did not show what the engine would have lost
author: Jacob
date: 2026-12-23
branch: opus-23-flip-default
cost: { minutes: 58, tokens: 759390 }
id: l-ebb560f7
scope: repo
status: active
src: agent
touches:
  - core/control/CMakeLists.txt
  - ".github/workflows/ci.yml"
  - hosts/engine/CMakeLists.txt
---

## Decided
The control layer's default is Rust for the engine, the DAW plugin and the replay tests, before the Rust Session does everything the C++ one does. The engine's shell stays C++ until its devices, panel and keyboard are Rust, and links one Rust library of its own that holds the Session and what of the shell is Rust already. The C++ stays buildable as the way back, and a CI job builds and tests it so it does not rot.

Windows and sanitizer builds keep the C++ by default: the engine cannot hand a socket to the Rust on Windows yet, and the Rust, not built with a sanitizer, cannot load the test plugins that are.

## Tried and ruled out
Flipping the default alone. Every test passed (405 of 405), and the engine would still have lost four things without an error: a device profile's memory classes and repositories, repositories on the web, the packages shipped with a release, and Mackie control surfaces. They were written down as shortcuts in the code, not covered by a test.

## Watch out
- A build folder configured before the flip keeps the C++ in its cache; configure it again with the option set, or start a new one.
- The engine's own tests run in CI only in the Linux job made for the two control layers, and in part on Windows. A passing main build says nothing of the engine.
- The Rust shell that will replace the C++ one still lacks web repositories, preinstalled packages and Mackie surfaces: the library has them, the program does not call them.

In the code: core/control/CMakeLists.txt (OSCAIRN_CONTROL); hosts/engine/rust/src/{lib,surfaces}.rs, hosts/engine/RustHost.h; core/control/rust/src/session/preinstall.rs; .github/workflows/ci.yml (control-rust); issues #23, #819, #823.
