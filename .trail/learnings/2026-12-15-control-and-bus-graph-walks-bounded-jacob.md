---
title: "Control and bus graph walks bounded (#697), repository names by lookup (#685)"
author: Jacob
date: 2026-12-15
branch: harden-697-685
cost: { minutes: 29, tokens: 21305 }
id: l-462659a4
scope: repo
status: active
src: agent
touches:
  - core/control/include/oscairn/session.h
  - core/control/tests/transcripts/bus_paths.txt
  - core/control/CMakeLists.txt
  - core/control/rust/src/session/controller_input.rs
  - core/control/rust/src/session/controls.rs
  - core/control/src/controller_input.cpp
  - core/control/src/parts.cpp
  - core/control/src/performance.cpp
  - core/control/tests/replay.py
  - core/control/tests/transcripts/control_graph_paths.txt
---

## Decided
- Checks whose answer is one bit (Session::checkControlLoops' table, ControllerInput::liveScene's live, Session::feeds, read's bus loop check) are memoized or walk each control or bus once: same answers as the path walks for any graph without loops.
- Walks whose output is one entry per path (Session::drive, flattenControls, busEntries) cannot be linear without changing what they produce, so they stop after a visit count (Session::controlVisits 4096, busVisits 256), counted in the same order in the C++ and the Rust (flatten counts a visit only below depth 64, as the C++'s short-circuit does), so a hostile graph's truncated result is identical in both layers (control_graph_paths.txt compares it).
- The Rust live() had a depth bound of 64 the C++ lacked; it now matches the C++ (memoized, no depth bound).
- replay.py reads "# within SECONDS" from a transcript as each driver run's time limit; files vectors fail any case over 10 s in both layers.
## Watch out
- Session::buildPart's split walk and busEntries' split reach still grow with the paths through splits in one part (lanes times splits); C++ only (the Rust holds no splits yet), not fixed here.
- Running the files vectors as root in Docker changes the "moves" Locked/mode-0 case (root reads a mode-0 folder): run them as a non-root user, or that line differs.
- feeds and read's bus check over 40 buses are still only seconds when exponential; 60 buses make a planted revert time out.
