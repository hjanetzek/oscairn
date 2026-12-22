---
title: "A plugin cost of exactly zero in the measured-costs test means the worker was lost, not that the measuring broke"
author: Jacob
date: 2026-12-22
branch: batch-1222a
cost: { minutes: 10, tokens: 55315 }
id: l-04dd075b
scope: repo
status: active
src: agent
touches:
  - core/control/tests/measured_costs.cpp
---

## Decided
A failure reading exactly 0 for the rest or per-voice cost is treated as a stalled CI machine and rerun once; a second failure counts as real. The finding is recorded on #33 with a possible fix: the test notices its worker was lost and measures again, or fails saying so.

In the code: `control-measured-costs` (`core/control/tests/measured_costs.cpp`), seen on macos-15 in PR #806. The test sets `OSCAIRN_WORKER_BUDGET_US=50000`, and its block loop is unpaced.

## Tried and ruled out
- Load alone: 12 runs with the built binaries and 12 with freshly copied and signed ones all passed on a Mac at load about 37.
- Freezing the worker (SIGSTOP) for 0.03 s and 0.2 s: passed. 0.5 s during the first measurement: the per-voice cost read exactly 0 and the run took 9 s instead of 12 s.

## Watch out
- That a stall caused the CI failure is likely, not proven: the CI run read 0 for both figures, the local freeze only for the later one.
- A shorter run than usual is the other sign: the blocks after the loss cost nothing.
- macOS jobs marked failed with no steps and no log were never given a runner. The reason is only in the check run's annotations, and they can be rerun only after the whole run finishes.
