---
title: "A DAW's reset plays one unheard frame, and a dense block is cut in more core blocks instead of dropping events"
author: Jacob
date: 2026-12-22
branch: opus-813-rust-daw-flip
cost: { minutes: 1, tokens: 2792 }
id: l-11255089
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session.rs
  - core/engine/rust/src/graph.rs
  - hosts/plugin-core/rust/src/lib.rs
  - hosts/plugin-clap/rust/src/lib.rs
  - hosts/audio/rust/src/audio_host/midi.rs
---

## Decided
- A reset renders one frame that no one hears. The engine's panic drops the notes of the block it lands in, so a reset that only set the flag lost the first note after a DAW's jump. It is done in the reset itself, before the DAW's new transport is given: later, the frame would take the first beat at the new place with it.
- A DAW's reset also cuts effects' tails. The player's Panic does not (it resets plugins that take notes), and stays as it was.
- The shell reads the host's events slice by slice and cuts the block where the core's 256 are full. What is left at the last frame, or in a block of no frames, plays in unheard single frames. Nothing is dropped, so no note-off can be.
- Scratch folders are new random names straight in the temporary folder, each private to the user. No shared parent, so no first user owns it; and the temporary folder stays, so the asset store still lets go of a deleted save's root.
- With every MIDI input number given, a new device takes that of one that is not there, which gets another when it returns. That is intended: the other choice is a new device that does not play. A device that is there keeps its own.
## Tried and ruled out
- Ending all notes when a block has too many events: no note hangs, but the block's new notes are lost and everything sounding is cut.
- A shared scratch folder with the user's ID in its name: another user can still make it first.
## Watch out
- The C++ core and shell have the same faults and are left alone, as they go at the flip.
- "First sound at frame N" in a test needs exact silence before it: a tail under the threshold is still not zero, and the check then passes on anything. Reset first.
In the code: SessionAudio::reset (core/control/rust/src/session.rs), GraphAudio::reset_plugins (core/engine/rust/src/graph.rs), Instance::reset and scratch (hosts/plugin-core/rust/src/lib.rs), process and take (hosts/plugin-clap/rust/src/lib.rs), number (hosts/audio/rust/src/audio_host/midi.rs).
