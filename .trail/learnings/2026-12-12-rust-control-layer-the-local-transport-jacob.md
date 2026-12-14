---
title: "Rust control layer: the local transport (LocalServer, LocalClient), and the socket replay (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-12
branch: control-local-transport
cost: { minutes: 2280, tokens: 18594477 }
id: l-dc69c820
scope: repo
status: active
src: agent
touches:
  - core/control/tests/replay.py
  - core/control/tests/replay.cpp
---

## Decided
local_socket.cpp is ported in two parts. In: framing, private endpoints and their checks (POSIX and Windows DACLs), the client limit, 1 MiB backpressure, 16 requests per tick, the line limit, eof and hangup, watch/wake, and LocalClient (core/control/rust/src/local_socket.rs, local_transport.rs). Left out until the Session state they reach is ported: the apps relay (apps.connect handing a descriptor over, request/answer/pong, pings, apps.status, appsGone/launchesGone, maxAppClients), the load window (helper thread, gate, -32009, engine.busy) and released() (engine.attach). The Rust server owns no Session: LocalServer::poll(&mut Session, now) dispatches through each peer's JsonRpc, so it has no transport mutex; the C++ needs one only for the helper.
Unsafe code is denied crate-wide (it was forbid, which no module can relax) and allowed in src/sys.rs alone: std has no poll(), geteuid, SO_NOSIGPIPE or ACLs. Windows uses uds_windows and windows-sys 0.61, the UI's crates at the UI lock's versions, so ui-crates.py --check stays current.

## Socket replay
oscairn-replay and oscairn-replay-rust take --socket; control-replay-socket runs replay.py run --socket over control_rust_transcripts through both. Three things a socket cannot carry the way the in-process replay does. (1) restrict: an app's connection comes only from apps.connect, so a client whose first line is '! restrict' stays in process (in protocol_envelope.txt that is clients 2 to 4, two thirds of it). (2) polls: the server calls notifications() on every connection each poll, and the recorder writes each as 'N! poll', so replay.py --socket drops polls and their answers from both sides. (3) A message past 65,536 bytes: the transport closes the connection unanswered instead of answering -32006, so the drivers check the close and replay.py drops those lines.

## Watch out
The recorder numbers a socket client at its first poll, so any extra connection (a throwaway one to test the close) renumbers every client after it. The drivers send one line, then poll until three rounds bring nothing, so the transcript keeps the clients' order. A watcher test that expected a wake from a connection was flaky: poll() checks readiness again when it wakes, and the control thread had already accepted the connection. The C++ behaves the same way. Planted '>=' for '>' in the server's line limit: the framing test and control-replay-socket both failed.
