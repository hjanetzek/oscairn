---
title: "App supervision in the Rust host (#632)"
author: Jacob
date: 2026-12-14
branch: rfc22-supervision
cost: { minutes: 10497, tokens: 65870018 }
id: l-4cf8302e
scope: repo
status: active
src: agent
touches:
  - ui/src/apps/host.rs
  - ui/src/apps/mod.rs
  - ui/src/tests/apps_host.rs
---

Decided: orphans are handled by one watcher process per host, /bin/sh reading process-group IDs on its stdin (-pgid when one ended) and killing them all at EOF, not PR_SET_PDEATHSIG: pdeathsig fires when the spawning THREAD ends and has no macOS equivalent, and the same watcher runs on both, so CI tests one mechanism. Its pipe end must not leak into other children (the engine outlives the UI on macOS and would hold it open), which is why every spawn in ui/src goes through apps::spawn under SPAWNING; apps::tests::every_process_is_started_through_spawn scans the source for .spawn()/.output()/.status(). Ruled out: a fork-without-exec guard (inherits every descriptor of the UI). Watch out: kill an app's group only before reaping it (exited() uses waitid WNOWAIT), since a reaped leader's ID can be reused. log rotation exists twice (open_log and keep_output): breaking one alone did not fail the output test. Gave-up after 4 crashes lasts until they leave the minute, because no app process is shown yet to offer Open again (no front app until steps 6/7). The orphan test re-runs the test binary as the shell (the_shell_killed) and SIGKILLs it; on Linux the test is the child subreaper so the orphan can be reaped (see the kick-clap-host learning).
