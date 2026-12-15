---
title: "Rust Session controller input: MIDI handed over, mapped on the control thread; the graph's parameter queue (#23, #636)"
author: Jacob
date: 2026-12-14
branch: rust-session-controller-input
cost: { minutes: 1681, tokens: 14002330 }
id: l-c9e40e45
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/controller_input.rs
  - core/engine/rust/src/graph.rs
  - core/control/tests/replay.cpp
---

Decided: the C++ maps a controller's message on the MIDI thread under ControllerInput's lock; the Rust MIDI thread only pushes into MidiQueue (a Vyukov bounded queue of u64 words, no allocation, no lock) and the control thread maps it against the snapshot (Session::take_controller_midi, also at the start of service()), because resolveControls allocates on every message. The replay drivers' '! midi SOURCE HEX' maps at once, as the C++'s MIDI thread does, and the model takes the moves at the next service(), so a params.get between them shows the old value in both. Watch out: render hashes differed on scene buttons until the Rust graph got queue_parameter (Graph::queueParameter: values ride the modulation queue, bit 32 of the param word marks a modulation); the C++'s queued values reach the plugin besides what service() applies, and the plugin hears the difference. Watch out: inputs are bound only when the snapshot compiles (service), so a transcript needs a render between '! input' and its first '! midi'. Planted-break notes: the live gain writes (set_fader, blend's pans and master) are rewritten by the model's write_live_gains in the same service before any block, so no single-threaded replay sees them; a snapshot-only change shows only through controllers.get's waiting in the same batch.
