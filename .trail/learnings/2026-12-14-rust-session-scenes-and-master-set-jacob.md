---
title: "Rust Session scenes and master.set (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-14
branch: rust-session-scenes
cost: { minutes: 10888, tokens: 66282682 }
id: l-17877da2
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/scenes.rs
  - core/control/rust/src/rpc/scenes.rs
  - core/control/CMakeLists.txt
  - core/control/tests/transcripts/scenes.txt
---

Decided: core/control/src/parts.cpp is built -ffp-contract=off. Apple clang on arm64 fused blendScenes' mix (a + (b - a) * eased) into one multiply-add, so a glide's master pan differed from the Rust in the last bit (0.07000000000000002 vs 0.07) while x86_64 did not fuse; turning contraction off makes the C++ the same on every platform, and the Rust (which fuses only where it says mul_add) matches it. Watch out: (1) scenes.txt uses the basic synth's Mod wheel (param 10) as its stepped parameter, not Oscillator (param 4): switching Oscillator mid-glide changes the plugin's parameter info a tick later or not, so graph.get's parameterRevision equality pattern differed between bless and replay runs of the same C++. (2) A scene launched at the next beat or bar waits on the audio thread's status_playing, which a transport.set playing:false only clears after the next rendered block: render once after stopping before selecting, or the select stays pending. (3) The limits of #645/#649 (256 scenes, 128-byte names) are in the Rust already; #649's scenes_limits.txt replays equal through the Rust driver alone and can join control_rust_transcripts once #649 merges. 20 planted breaks, each caught by control-replay-rust on scenes.txt (4 needed transcript cases added first: bar vs beat, an undone add of the selected scene, a removed selected scene, the stepped switch).
