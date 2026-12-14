---
title: "Rust Session controls: drive as a trait, the lane fixture, what the replay misses (#23)"
author: Jacob
date: 2026-12-14
branch: rust-session-controls
cost: { minutes: 30, tokens: 12676 }
id: l-f34cc34f
scope: repo
status: active
src: agent
touches:
  - core/control/tests/transcripts/controls.txt
  - core/control/CMakeLists.txt
  - core/control/rust/src/bin/oscairn-replay-rust.rs
  - core/control/rust/src/rpc.rs
  - core/control/rust/src/rpc/controls.rs
  - core/control/rust/src/rpc/scenes.rs
  - core/control/rust/src/session.rs
  - core/control/rust/src/session/controls.rs
  - core/control/rust/src/session/parts.rs
  - core/control/rust/src/session/scenes.rs
---

Decided: Session::drive's closures became a trait (session/controls.rs Drive: controls(), current(), apply(), modulate()), because the Session's own apply can morph scenes and so drive controls again on the same list. Taking the list out of the Session for the drive made that nested drive fail with 'unknown control'. The controller input's copy of the controls implements Drive when it is ported. service() returns Result: a scene that fails to apply ends the tick, as the C++ throws out of service() and AudioEngine::contained logs it once. The static master (staticMaster_) is true only until the first compileWires, so only a transcript with '! session' and no '! startup' reaches it. Watch out: the step sequencer fixture (seq) emits lane locks only while the transport plays, and a control whose tree has a table curve refuses a lane source. The first controls.txt targeted a control that already had a table, so the lane was never driven and 5 lane breaks passed; check the source call is accepted. Modulation on Detune is inaudible with the Basic Synth's oscillator at 0, so use Level. Planted breaks the replay misses: syncModulation after commit and Graph::planned (modulation queued before a node's first plan was not audible in either layer), the lane origin (the sequencer sends SET events only) and live_only's static master check (unreachable).
