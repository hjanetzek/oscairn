---
title: The Rust Performance load does not form shared groups yet; the biased-sharing reload stays a C++-only check
author: Jacob
date: 2026-12-21
branch: batch-1221b
cost: { minutes: 18, tokens: 153100 }
id: l-f517a4b1
scope: repo
status: active
src: agent
touches:
  - core/control/tests/transcripts/posix/chain_placement_chain.txt
  - core/control/tests/transcripts/posix/chain_placement_plugin.txt
  - core/control/tests/app_fixture.py
  - core/control/tests/transcripts/app_install.txt
  - core/control/rust/src/bin/oscairn-replay-rust.rs
  - core/control/tests/transcripts/measured_costs.txt
  - core/control/CMakeLists.txt
  - core/control/tests/fixtures/meminfo
  - core/control/tests/transcripts/apps_kept.txt
  - core/control/tests/transcripts/apps_kept_socket.txt
---

## Decided
The chain placement replay transcripts do not include the reload under OSCAIRN_SHARING=memory. The Rust port of group forming on load was left out of batch-1221b because its reloads differed from performance.cpp. The C++ chain placement test keeps that check until a full port lands (#23).

## Tried and ruled out
The partial port (join_engine plus a formable/first pass in the Rust read) did replay 0-diff on a fresh load. But a review found differences on reloads: it holds instances before applying the group rules, adopts no playing engines, ignores leading instances, leaves the worker out of instance identity, has no memory-room guard on prepare_snapshot, and reads output arrays unbounded. None of these is caught by a transcript.

## Watch out
If the shared-group load is removed from the Rust code but left in the transcripts, control-replay-rust fails at graph.get: nodes[12].audioOutputs has 1 item and the Rust gives 9. A new port needs its own reload transcripts: a sounding plain-to-shared reload, a shared-to-shared reload, and a first-node switch.

In the code: core/control/tests/transcripts/posix/chain_placement_{chain,plugin}.txt; core/control/rust/src/session/performance/load.rs (the read's node loop); C++ reference core/control/src/performance.cpp:1808-1927,2020-2068. Branch m5-rfc49-transcripts-1 holds the dropped port.
