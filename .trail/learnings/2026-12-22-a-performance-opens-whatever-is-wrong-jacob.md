---
title: "A Performance opens whatever is wrong with one plugin's saved state; that part alone fails"
author: Jacob
date: 2026-12-22
branch: opus-331-811-stability
cost: { minutes: 1, tokens: 4258 }
id: l-d95b17b5
scope: repo
status: active
replaces: l-7e93d2b4
src: agent
touches:
  - core/control/src/performance.cpp
  - core/control/rust/src/session/performance/load.rs
  - core/plugin-host/src/unavailable_plugin.cpp
  - core/clap-host/rust/src/instance.rs
---

## Decided
Any fault while loading a node's saved state stands that node in, silent, with its files kept: refused, missing, or damaged in any file, a shared engine's included (its other nodes then stand in too). A fault is told apart by where it was thrown, not by its words, because a damaged snapshot header has many messages and the old text match let all but one refuse the whole Performance. A plugin loaded for this node alone whose worker dies on the state is tried once more in a new worker and then stands in: it would die at every read. A taken-over instance whose worker dies is still read again, since that death may have nothing to do with the state. A state that is there but cannot be read lets the Performance open and refuses a save, because the save would lose it.
In the code: StateFault and restoreOrStandIn in performance.cpp, Fault and restore_or_stand_in in load.rs, unread_ in unavailable_plugin.cpp.
## Tried and ruled out
Standing in for changed ports, a memory refusal, or a tree that is unlistable, holds a link or is past the limits: those are the document's faults or safety checks, and still refuse.
## Watch out
A test that damages a snapshot to make a whole load fail no longer gets a failure: change the saved noteInputs instead, as performance_switch.cpp's rollback case does. The missing-file message holds the C++ library's own words, so it differs by platform and cannot go in a transcript. Importing a Performance into the open one still refuses on a damaged state.
