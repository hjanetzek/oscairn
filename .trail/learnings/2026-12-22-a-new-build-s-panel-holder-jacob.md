---
title: "A new build's panel holder takes the open device from the old one, which is never stopped"
author: Jacob
date: 2026-12-22
branch: opus-29-fantom-panel
cost: { minutes: 7, tokens: 364657 }
id: l-1aaccda2
scope: repo
status: active
src: agent
touches:
  - devices/roland-fantom0/rust/src/panel_reader.rs
---

## Decided
The running holder is never killed or restarted: once the panel's device is closed, the panel is silent until the next power-on. A new build's holder asks the old one over its own socket and gets the open device, the listening socket and the readers' connections (SCM_RIGHTS). The old one ends only after the new one has said it has them (TAKEN, then DONE), so a new one that fails halfway changes nothing. The start asks only when the running program differs from the bundle's own, by comparing the files: no version number to keep. A holder too old to answer is kept with a warning until power-on.

## Tried and ruled out
A version number refused when not higher (the first design, never merged): one more thing to bump, and going back to an older build would be refused. A one-second timer in the holder so that no request is missed: the asker repeats itself five times a second instead, and the holder stays asleep.

## Watch out
A signal that comes just before the holder's wait begins does not end that wait; tests must pause after each step before the next connect, or fail a few times in a hundred under load. The asker is an ordinary reader until its request is seen, so a control touched at that moment puts panel messages ahead of the answer: they are skipped. Not yet run on the unit.

In the code: hand_over, take_over and reap in devices/roland-fantom0/rust/src/panel_reader.rs; step 4 of devices/roland-fantom0/bundle/oscairn-fantom-start; tests/panel_holder_process.rs. The C++ holder does not have it.
