---
title: "A plugin's widget numbers are asked for with a short wait that never ends its process"
author: Jacob
date: 2026-12-22
branch: opus-626-rfc51-step6
cost: { minutes: 34, tokens: 750630 }
id: l-fb49e3e0
scope: repo
status: active
src: agent
touches:
  - core/CMakeLists.txt
  - core/clap-ext/include/oscairn-clap/widget-data.h
  - core/clap-host/rust/src/bindings.rs
  - core/clap-host/rust/src/host.rs
  - core/clap-host/rust/src/instance.rs
  - core/clap-host/rust/src/lib.rs
  - core/clap-host/rust/src/more.rs
  - core/clap-host/rust/vendor/oscairn-clap-sys/src/bindings.rs
  - core/clap-host/tests/Fixture.cpp
  - core/control/CMakeLists.txt
---

## Decided
- A read of the numbers a plugin computes for its widgets waits 50 ms, not the ordinary request's 30 s, and giving up does not fail the plugin's process. The late reply is owed: it is read and dropped before the next request. Running out of the ordinary time kills the process, which is right for a request the engine needs and wrong for a picture: it would cut the sound.
- Whether numbers changed is told by a hash of them, not a counter, so it holds when the process restarts or the plugin is replaced, and both control layers give the same one.
- The limit of 30 reads a second is in the plugin host, so any number of clients share it; the page asking less often at rest is only a saving.
- The screen asks again and again while its page is shown. A notification from the engine was left out: feeds that follow the parameters would need asking anyway.

In the code: core/engine/rust/src/worker_host/mod.rs (ask_briefly, owes, settle), core/clap-host/rust/src/more.rs (widget_feed), ui/src/params.rs (ask_data).

## Tried and ruled out
- Lowering the ordinary request's time for these reads: the same path kills the worker when the time is up.
- Recording a changed feed in a control transcript: a second read within a thirtieth of a second gives the last numbers, so the answer would depend on the machine's speed. The transcript reads each feed for the first time after the change; the engine test covers the change.

## Watch out
- Another request to that process waits for the slow read to end, so a plugin that computes for long in the read delays its other main-thread calls. In process there is no limit at all.
- A widget may not repeat over a feed itself: the check counts a feed as 4,096 elements and refuses it. Count to what is drawn and index the feed.
- Live positions are not feeds; they wait for the UI channel (#394).
