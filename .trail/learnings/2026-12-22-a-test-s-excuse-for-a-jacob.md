---
title: "A test's excuse for a slow machine must not read the engine's own estimate in a normal build"
author: Jacob
date: 2026-12-22
branch: opus-605-voice-importance
cost: { minutes: 60, tokens: 372736 }
id: l-59f0bc56
scope: repo
status: active
src: agent
touches:
  - core/engine/tests/voice_scenario.cpp
---

## Decided
The voice importance scenario's 43-keys claim is excused by the engine's own cost estimate only in a sanitizer build. The earlier fix for the ThreadSanitizer flake excused it everywhere, so an engine that overestimates what a voice costs and gives up held keys with the lane well within its limit passed, printing "not checked". That is the very fault the claim is there to catch.
In the code: `seen.estimateOver` counts only with `oscairn::test::sanitized()` (#605, after #789).
## Tried and ruled out
Skipping every timing claim in a sanitizer build: not needed. A slowdown big enough to break the other claims also lost blocks in the runs measured, so their premises already skipped them.
## Watch out
A native macOS ThreadSanitizer build shows the original failure (41 of 43 keys, lane at just under 800 of 800 us) without Docker or a CI runner. To see that an excuse is not hiding faults, plant one: multiply the sample in `Activity::observe` by 1.3 and the Release test must fail.
