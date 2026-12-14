---
title: "App budget tests: flood rates that hold on slow runners"
author: Jacob
date: 2026-12-14
branch: ci635-fix
cost: { minutes: 10521, tokens: 65902933 }
id: l-a37ec3e3
scope: repo
status: active
src: agent
touches:
  - core/control/tests/local_socket.cpp
---

## Found
control-local-stream ('both budgets refuse: 0 cheap') and control-not-blocked-taken (helper refusal) failed on macOS CI and TSan from the test's own flood rate, not the budget code. Refused requests cost nothing, so the cheap bucket (500/s, burst 500) only empties when accepted requests arrive faster than 500/s: 5 cheap per round at 30-80 rounds/s on a slow runner never did. Reproduce locally with taskpolicy -b (efficiency cores).
## Decided
The flood sends 45 cheap requests a round. The helper case sends 16 JSON-RPC batches of 64: a batch is charged in full when read, so refusal no longer depends on how fast single lines are sent (600 singles took over 0.2 s on CI, enough refill to avoid any refusal).
## Watch out
session_setup_is_the_fantom_07s on Windows (connect 10060) is #584, independent of these changes.
