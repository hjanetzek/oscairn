---
title: "Home falls back to the plain list only for a launcher that answered and then stopped, not for one still starting"
author: Jacob
date: 2026-12-26
branch: opus-939-home-grid-boot
cost: { minutes: 9, tokens: 75801 }
id: l-6962d1bd
scope: repo
status: active
src: agent
touches:
  - ui/src/tests/launcher.rs
  - ui/src/shell/launcher_glue.rs
  - docs/rust-ui.md
---

## Decided
- A failed launcher request turns Home into the shell's plain list only when the launcher had answered before (since it was chosen or the engine came). A launcher still starting keeps the person's view (tiles, no cards). At boot the first request could fail, so Home showed the list until the retry five seconds later and then switched to the grid (#939).

## Watch out
- Which failure the first boot request hits on the FANTOM was not seen on the device. Every failure of a launcher that never answered is now handled the same way, whatever the cause.
- `plain` stays set once on: a second failure after the first keeps the list, and only an answer, a new launcher or the engine coming back clears it.

In the code: ui/src/shell/launcher_glue.rs launcher_answered (`plain |= seen != 0`); test a_launcher_that_never_answered_keeps_the_tiles in ui/src/tests/launcher.rs.
