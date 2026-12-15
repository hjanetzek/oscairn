---
title: plugin-check --state-from compares the first render after loading on both sides
author: Jacob
date: 2026-12-15
branch: state-from-order
cost: { minutes: 11412, tokens: 68192867 }
id: l-014800e0
scope: repo
status: active
src: agent
touches:
  - "core/control/tests/plugin_check.cpp#stateFrom"
  - core/clap-host/tests/Fixture.cpp
---

Decided: stateFrom compares the moved state's first render after loadPerformanceFromLibrary with the old build's first render after its reload. Ruled out: playing the moved state once first (6fb09853/e41cff83, #431) to match an assumed earlier render on the old instance: the old build's reload loads the state again, so its compared render is already the first after loading, and the extra render made VA 0.12.0 fail its import (5.4 dB) against 0.11.8 because VA seeds note phase and drift at state load; dropped, both builds then render bit-identically. Watch out: fixture KICK_FIXTURE_NOTE_RANDOM (per-note level from a seed reset at state load) is the regression test, control-plugin-check-state-from-note-random.
