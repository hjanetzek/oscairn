---
title: "Delete C++ built-in plugins: the Rust ports are the primary targets, the C++ sources gone"
author: Jacob
date: 2026-12-27
branch: opus-452-delete-cpp-builtins
cost: { minutes: 37, tokens: 182751 }
id: l-901ac282
scope: repo
status: active
src: agent
touches:
  - hosts/plugin-core/tests/sampling_synth.cpp
  - hosts/plugin-core/tests/edited_synth.cpp
  - hosts/engine/tests/asset_synth.cpp
  - plugins/CMakeLists.txt
  - core/control/tests/pack_holder.cpp
  - core/control/tests/growing_synth.cpp
  - core/control/CMakeLists.txt
  - hosts/standalone/CMakeLists.txt
  - CMakeLists.txt
---

## Decided
The five built-in plugins (Basic Synth, LFO, Split and Join, Transpose, MIDI Delay) are built from their Rust crates as the primary CMake targets. The C++ sources and all C++-vs-Rust differential tests are deleted. Each plugin follows the motion-sequencer/envelope-follower pattern: cargo builds per triple, lipo for universal macOS, IMPORTED GLOBAL MODULE target, same target names as before so every $<TARGET_FILE:oscairn_basic_synth> etc. resolves without changes elsewhere.

A shared `builtin_cargo` env setup in plugins/CMakeLists.txt avoids repeating the flags/linker/sanitizer boilerplate for all five.

The C++ Basic Synth stays as a test fixture (core/engine/tests/basic_synth_fixture.cpp) because five test plugins include it wholesale to build test-only wrappers (sampling_synth, edited_synth, asset_synth, pack_holder, growing_synth).

## Tried and ruled out
- Deleting the C++ Basic Synth entirely: five test fixtures #include it. They need a C++ plugin that produces sound and has parameters. No Rust replacement makes sense for C++ test code that wraps the plugin at the source level.
- Keeping the differential tests: with C++ deleted, there is nothing to compare against.
- A CMake function for the Rust plugin boilerplate: the codebase repeats the pattern per plugin (motion-sequencer, envelope-follower); a function would change the convention.

## Watch out
- The `oscairn_add_plugin` CMake function (for C++ MODULE plugins) is deleted. Any new C++ plugin would need its own target.
- The splitters-value-text test (GCC miscompilation at -O2) is gone: it tested C++ code. The Rust splitters have their own value-text coverage in cargo tests.
- Trail check flags "brings back basic synth" at plugins/CMakeLists.txt:55 — that is a false positive: the learning (#441, Dec 22) is about replacing test-delay with Basic Synth, not about the Rust-primary cutover.

In the code:
- plugins/CMakeLists.txt: all five plugins as IMPORTED GLOBAL targets
- core/engine/tests/basic_synth_fixture.cpp: the C++ Basic Synth, test-only
- Five test fixtures updated: core/control/tests/{pack_holder,growing_synth}.cpp, hosts/{plugin-core/tests/{sampling_synth,edited_synth},engine/tests/asset_synth}.cpp
