---
title: "Tests of the local server drive its clock by hand, and ports run whole flows rather than single functions"
author: Jacob
date: 2026-12-22
branch: opus-23-remaining-transcripts
cost: { minutes: 1, tokens: 2774 }
id: l-67c658b0
scope: repo
status: active
src: agent
touches:
  - core/control/rust/tests/local_stream.rs
---

## Decided

Port a C++-only control test as whole flows (export on one device, install on another, open it), not function by function: the gaps between the Rust and the C++ were between functions, each fine alone.

Tests of app budgets, grace times and heartbeats poll the server themselves with a clock they move, so the outcome does not depend on the machine's speed.

## Tried and ruled out

- One poll, then counting answers: a library save over 25 ms makes the server refuse the app's other connection as busy (-32009), so the count fails now and then. Ask again on -32009, and check that no poll ran more than one.
- Taking a handed-over descriptor right after the reply: macOS's loss of a connection in flight never shows. Leave it in the socket 2 ms while another thread opens and closes sockets.
- A calm app asking once a round beside a flooding one passes even when all apps share one budget. It must ask close to its own limit.

## Watch out

- A Unix socket on macOS holds about 8 KB: send in parts, polling the server in between, or the client times out and closes.
- Removing the install's check of a publisher's claim breaks no test: reading the store checks it again. Break both.

In the code: core/control/rust/tests/local_stream.rs, archives.rs, extractors.rs.
