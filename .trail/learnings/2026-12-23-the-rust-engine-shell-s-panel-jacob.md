---
title: "The Rust engine shell's panel would have played nothing: an answer-by-answer comparison with the C++ shell found it, the C++ shell's own tests did not"
author: Jacob
date: 2026-12-23
branch: opus-23-stage7-engine-shell
cost: { minutes: 80, tokens: 1096134 }
id: l-50619493
scope: repo
status: active
src: agent
touches:
  - hosts/engine/tests/shell_parity.py
  - hosts/audio/rust/src/audio_host.rs
  - core/control/rust/src/session/hosts.rs
  - hosts/audio/rust/src/audio_host/devices.rs
  - hosts/audio/AudioEngine.cpp
---

## Decided
The Rust engine shell does all the C++ one does on Linux and macOS, and a build option chooses which is installed; the C++ one stays the default. It is held to the C++ shell by one test that starts both and compares what each says: every refused command line with its exit code, the status, the devices, the controllers, the lamps' bytes, a key on a pseudo-terminal, the panel's slider and the end on a signal. The shell gives the audio host the device profile it has already read whole, so the profile is read once.

A host's refusal now carries whether the request was wrong or the machine failed. The Rust control layer had answered both with the same error code, under the C++ shell as well.

## Tried and ruled out
Trusting the C++ shell's own Python tests run against the Rust shell: all passed while two faults were there. The audio host read the device profile with the reader for controllers' profiles, which leaves a device's controls out, so a FANTOM's sliders and knobs would have done nothing. A test over every built-in profile did not see it either: it only asked for more than ten groups in all, which the controllers' profiles gave alone.

## Watch out
On Linux the session setup comparison fails for both shells on the Rust Session, as it does not count the plugin workers' shared code (issue 819, item 2). macOS counts none, so it passes there.
Counts that depend on load (late blocks, deadline misses) differ between two runs of one engine; compare that they are numbers, not their values.
The panel can only be tested on Linux: its holder's socket is an abstract one.

In the code: hosts/engine/tests/shell_parity.py, AudioEngine::new's profile argument (hosts/audio/rust/src/audio_host.rs), HostError (core/control/rust/src/session/hosts.rs), -DOSCAIRN_ENGINE_SHELL=rust.
