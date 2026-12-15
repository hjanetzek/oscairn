---
title: "Rust Session: performance.load reads every saved section; open compiles the read wires without live gains (#667, #23)"
author: Jacob
date: 2026-12-15
branch: rust-load-sections
cost: { minutes: 11394, tokens: 68240987 }
id: l-c46e7267
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/performance/load.rs
  - core/control/rust/src/session/parts.rs
  - core/control/tests/transcripts/performance_load_sections.txt
---

## Decided
- read reads the key, master, roles, a part's key, mappings, sceneUntouched, scenes, the selected and mapping scene, controls, assignments, unlinked, physicalControls and input, in the C++ order; parameterRefs feeds stand-ins, because otherwise a stand-in's document refs fail with "unknown scene parameter". Still refused, because the Rust has no graph.enable, wires.enable, sends or splits: a scene's off plugins or wires, and a scene part's sends or lanes (the C++ opens them).
- open compiles the read wires into the replacement without live gains (compile(false)), because with live gains graph.get's route order differed from the C++: a part's muted fader wire was appended after the rebuild, while the C++ re-adds every main-output route in key order.
- keep-tempo (settings.keepTempo, data folder file keep-tempo) is ported.
## Watch out
- transport.get reads the audio side's status: put `! render 1 512` between a load and transport.get, otherwise a tempo set before the load is not seen.
- A lane control's relative target that is offIn the selected scene does nothing; give it an absolute target and play the transport to observe settleLanes and the lanes' graph targets.
- Planted breaks no transcript catches: noteBases, the part input with a Sound's assignment (input_for at open; no controller functions in replay), the controller input's invalidate at open, and the master baked into the first compile (replaced before any block).
- The cmake target oscairn_control_rust builds every test with LTO (minutes); for planted breaks build only the replay binary with CARGO_PROFILE_RELEASE_LTO=false into another target dir.
