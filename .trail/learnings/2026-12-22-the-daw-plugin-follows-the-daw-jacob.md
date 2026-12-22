---
title: "The DAW plugin follows the DAW's transport over the Performance's own clock, and the DAW's stop ends latched arpeggios"
author: Jacob
date: 2026-12-22
branch: opus-305-daw-transport
cost: { minutes: 34, tokens: 324776 }
id: l-3dbb99c1
scope: repo
status: active
src: agent
touches:
  - docs/plugin-porting.md
  - docs/rfcs/0047-daw-plugin.md
  - hosts/README.md
  - hosts/plugin-clap/CMakeLists.txt
  - hosts/plugin-clap/rust/Cargo.toml
  - hosts/plugin-clap/rust/src/lib.rs
  - hosts/plugin-clap/rust/tests/clap_transport.rs
  - hosts/plugin-core/CMakeLists.txt
  - hosts/plugin-core/rust/src/lib.rs
  - hosts/plugin-core/rust/tests/plugin_core.rs
---

## Decided
- The DAW's transport lies over the Session's clock source instead of being a third one. The source is saved with the Performance and shown to clients; the DAW's tempo must change neither, and letting it go gives the Performance's own clock back.
- The position moves on by itself between two words from the DAW. The shell cuts long blocks into slices and at each transport event, so only the first slice has the DAW's own position.
- The DAW's stop also sends all notes off to note effects, as the panel's STOP does: a latched arpeggio runs on the free beat, which never stops. The Rust Session lacked that and now has it. If the DAW plays again before the control tick took the stop, the stop is taken back, or it would cut the new notes.
- A scene waiting for its bar starts when the position goes back, because a loop may never reach that bar's end.
## Tried and ruled out
- Sending transport events through the engine's own CLAP host in the shell's test: its events hold 64 bytes and a transport event is 104. The test opens the module and calls CLAP directly.
- Finding notes in a test by silence before them: the Basic Synth's tail lasts most of a second and hides the next note. Look for it getting loud instead.
## Watch out
- Only the Rust plugin follows the DAW. The C++ one, still the default, does not.
- The loop range and the tempo's change per sample are not passed on.
In the code: core/control/rust/src/transport.rs (follow_host), core/control/rust/src/session.rs (follow_host, stop_note_effects), core/control/rust/src/session/scenes.rs, hosts/plugin-clap/rust/src/lib.rs, hosts/plugin-clap/rust/tests/clap_transport.rs.
