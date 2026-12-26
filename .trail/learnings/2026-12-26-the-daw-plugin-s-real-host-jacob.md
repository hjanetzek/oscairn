---
title: "The DAW plugin's real-host check is REAPER for Linux headless in Docker, with its temporary folder inside the container"
author: Jacob
date: 2026-12-26
branch: opus-307-daw-plugin
cost: { minutes: 36, tokens: 193208 }
id: l-9bca9bc1
scope: repo
status: active
src: agent
touches:
  - docs/releasing.md
  - docs/rfcs/0047-daw-plugin.md
  - hosts/plugin-clap/rust/tests/clap_shell.rs
  - tools/reaper-check/.gitignore
  - tools/reaper-check/Dockerfile
  - tools/reaper-check/check.lua
  - tools/reaper-check/check.sh
  - tools/reaper-check/compare.py
  - tools/reaper-check/run.sh
  - tools/daw-plugins-README.txt
---

## Decided
- A real DAW plays the plugin through REAPER for Linux under Xvfb in Docker, not a DAW on the Mac (no audio or MIDI devices may be opened there). REAPER runs a Lua script given on its command line, renders with command 42230 without a dialog, and quits with 40004. The reopen is a second REAPER process with no Performance named, so only the project's state brings it back; the two renders must be equal sample for sample.
- The library is the one the CLAP shell's test makes, kept with OSCAIRN_KEEP_TEST_HOME. The library index holds absolute paths, so the home stays where the test made it.

## Tried and ruled out
- Copying the test's home while the test runs: it races the library's SQLite writes.
- Automating Knob 1: it has no function in a Basic-Synth-only Performance, so the render did not change. Slider 1 (part 1's level, parameter 8) does.

## Watch out
- TMPDIR on a folder shared with macOS: the plugin's Unix sockets fail there ("listen Unix socket: Invalid argument") and the editor does not start. Keep the temporary folder inside the container.
- A plain ubuntu:24.04 image runs the plugin (it links only libc), but REAPER needs libasound2t64 and libgtk-3-0.
- REAPER marks the project dirty right after Main_SaveProjectEx, so quitting would ask to save. Reopen the saved project with "noprompt:" first.

In the code: tools/reaper-check/{run.sh,check.sh,check.lua,compare.py,Dockerfile}; hosts/plugin-clap/rust/tests/clap_shell.rs (OSCAIRN_KEEP_TEST_HOME).
