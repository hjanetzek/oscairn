---
title: "A plugin switched off stops its lanes in the plan, and what they moved is put back only after that plan is in"
author: Jacob
date: 2026-12-26
branch: opus-918-off-plugin-lanes
cost: { minutes: 28, tokens: 56848 }
id: l-a45032bc
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session.rs
  - core/control/rust/src/session/controls.rs
  - core/control/rust/tests/control_source.rs
  - core/engine/rust/src/plan.rs
---

## Decided
- A switched-off (retiring) plugin's lanes are dropped by the planner, for direct mappings and controls alike, rather than by the Session unmapping them: the mappings and controls stay saved as they are, and switching it on again brings them back with no edit.
- What the lanes moved settles in Session::commit, after the graph's commit: settled before it, an audio block on the old plan could move the parameter again in the same block, and nothing would put it back.
- A parameter a lane modulated is sent 0 and then the controls' own amount again. sync_modulation only remembers what it sent itself, so it sees nothing to change and the lane's last amount would stay.

## Watch out
- A direct mapping in Set mode has no base the controls hold, so its target keeps the lane's last value, as with a stopped sequencer.

In the code: plan.rs `off` (retiring source), Session.lanes_stopped, settle_stopped_lanes in session/controls.rs, test a_switched_off_lfo_moves_nothing in tests/control_source.rs (#918).
