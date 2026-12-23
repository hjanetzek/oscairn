---
title: VST3 and AU around the Rust DAW plugin are built beside the C++ ones and played by our own test host
author: Jacob
date: 2026-12-22
branch: opus-295-296-daw-vst3-au
cost: { minutes: 1, tokens: 5094 }
id: l-2e350add
scope: repo
status: active
src: agent
touches:
  - hosts/plugin-clap/CMakeLists.txt
  - hosts/plugin-clap/tests/daw_formats.cpp
  - hosts/plugin-clap/rust/src/lib.rs
  - hosts/plugin-core/rust/src/lib.rs
---

## Decided
- The Rust shell's VST3 and AU are built beside the C++ shell's and go through the same checks, as the CLAP already did, because the C++ ones ship until RFC 0049's flip.
- A test host of our own plays a Performance through each format. The validators pick no Performance, so they only ever hear silence; the host found two bugs they passed.
- The Rust shell ends a note at its release, not when its voice stops: the core plays MIDI by channel and knows no voices, and an end only lets go of what the host sends one note, which the shell does not take. Without ends, clap-wrapper's VST3 list of notes grows for as long as the DAW plays, on the audio thread.
- Both bugs are left in the C++ core and shell, because they are deleted at the flip and get no new code. The test host checks these two things on the Rust one alone.
## Tried and ruled out
- auval on the owner's Mac: the registrar still does not see a copied component and the owner's session is not to be restarted. The test host registers the Audio Unit in its own process instead, which needs no install; auval itself runs in CI.
- Making the AU link again whenever its Info.plist is newer: the link rewrites the plist, so it linked on every build.
## Watch out
- What a DAW automates while a Performance loads was lost: the panel's controls find a Performance's targets only in a Session service, and the moved values were played before the first one. A load now ends with a service.
- Every CMake configure writes its own Info.plist over the wrapper's, and the component then names no Audio Unit. A target copies it back at each build; building the component's target alone after a reconfigure does not.
In the code: oscairn_daw_formats and oscairn_auv2_plist in hosts/plugin-clap/CMakeLists.txt, hosts/plugin-clap/tests/daw_formats.cpp, end_notes in hosts/plugin-clap/rust/src/lib.rs, Control::load in hosts/plugin-core/rust/src/lib.rs.
