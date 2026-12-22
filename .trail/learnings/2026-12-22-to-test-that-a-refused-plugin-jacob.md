---
title: "To test that a refused plugin state changed nothing, load the plugin's next save into another instance"
author: Jacob
date: 2026-12-22
branch: opus-295-296-daw-vst3-au
cost: { minutes: 47, tokens: 152615 }
id: l-98aecbdc
scope: repo
status: active
src: agent
touches:
  - hosts/plugin-clap/tests/daw_formats.cpp
---

## Decided
- The formats' test host saves after the refused states, loads that into a fresh instance and checks the value there.
## Tried and ruled out
- Asking the instance for the value: the VST3 and AU wrappers answer from their own copy, so a planted break that changed the plugin's own value passed.
- Comparing the bytes of a save before and after: two saves in a row always differ, with nothing changed, because each save gives the Performance a new revision whose parent is the last one. The content hash stays the same.
## Watch out
- Planted breaks in the build files can hide each other: one that forces a relink also copies the Audio Unit's Info.plist back. Build clean between them, and reconfigure twice for the plist one.
In the code: the end of main in hosts/plugin-clap/tests/daw_formats.cpp; info.revision and info.parent in the saved Performance.
