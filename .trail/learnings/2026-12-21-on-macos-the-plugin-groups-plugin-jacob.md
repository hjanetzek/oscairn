---
title: "On macOS the plugin-groups, plugin-hosts and worker-deadline tests hang until the worker wait-clock fix (issue 766) lands; check a batch with that fix applied"
author: Jacob
date: 2026-12-21
cost: { minutes: 29, tokens: 55886 }
id: l-3674cf1a
scope: repo
status: active
src: agent
touches:
  - hosts/audio/rust/src/fifo.rs
  - core/control/rust/src/session/performance.rs
  - core/control/rust/src/session/performance/import.rs
  - core/control/rust/src/session/performance/load.rs
  - core/control/src/performance.cpp
  - core/control/tests/transcripts/load_rule.txt
  - core/control/rust/src/session/versions.rs
  - core/control/rust/tests/versions.rs
  - core/control/src/versions.cpp
  - core/control/tests/version_moves.cpp
---

## Decided
When plugin-groups-rest-disabled, plugin-groups-rest-all, plugin-groups-rest-0, plugin-hosts and control-worker-deadline time out or fail on a Mac, even alone, that is the open worker wait-clock bug (#766), not the batch. To clear a batch: apply the #766 fix commit to the working tree without committing it, rebuild, rerun those five tests, then reverse it. On batch-1220d all five passed with it and failed without it.

## Watch out
The hang prints nothing (no output before the ctest limit), and a branch build without the fix (slice 10 alone) hangs the same way. So comparing against a sibling branch does not separate the batch from the bug.

In the code:
- fix commit efeff6cb4 (branch m5-766): core/engine/rust/src/worker/sys.rs, core/plugin-host/src/worker_common.cpp
- git diff efeff6cb4~1 efeff6cb4 | git apply   …   git apply -R to undo
