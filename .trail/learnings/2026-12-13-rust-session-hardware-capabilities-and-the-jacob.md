---
title: "Rust Session: hardware.capabilities and the audio device; json_protocol.txt is far from replaying"
author: Jacob
date: 2026-12-13
branch: rust-session-hw
cost: { minutes: 1039, tokens: 17789377 }
id: l-2fc6feef
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/rpc.rs
  - core/control/tests/transcripts/hardware_audio.txt
  - core/control/tests/replay.py
---

Watch out: replay.py's compare stops at 5 differences (limit=5), so the first failures of a transcript through the Rust are not all of them. json_protocol.txt was thought to lack only hardware.capabilities, audio.devices and audio.set; with those in it still differs on state.info, state.save, presets.list, properties.*, window.*, sounds.*, effects.*, harmony.*, session.status and graph.add/remove/connect/disconnect/map/unmap/commit. To list them all, count the differing lines with a larger limit before scoping a PR. Decided: hardware.capabilities answers the CPU-only service's constant, because hardware::setCurrent is called only by tests (no product installs a hardware service); audio.devices and audio.set check their fields in the C++ order then answer -32005, because no host hands the Rust Session an audio list yet (Session::setAudioHost in the C++). Both carry shortcut comments. A planted break swapping the string checks after the integer checks is not caught: both give -32602 and replays compare codes only.
