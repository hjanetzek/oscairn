---
title: "The app gate's rules were already built; what was missing was Rust tests, and two loose ends are left on purpose"
author: Jacob
date: 2026-12-22
branch: opus-655-app-ids
cost: { minutes: 13, tokens: 266700 }
id: l-2d168e3b
scope: repo
status: active
src: agent
touches:
  - docs/control-protocol.md
  - core/control/rust/src/local_socket.rs
  - core/control/rust/src/rpc.rs
  - hosts/common/AppManifest.cpp
---

## Decided
- Every rule in issue 655 was already on main (PR 656) in both control layers. Only tests were added, for limits the Rust layer had ported without one.
- The engine hosts' app manifest readers keep their looser ID rule (128 characters, `.` and `..` accepted). The ID is only matched against the device profile's names there and never becomes a path, which is where the issue asks for the package ID rule.

## Tried and ruled out
- Gating the SFZ text of a prepared sound as a file path: by its contract the text comes with a library, and its files resolve through the host's assets extension.
- Testing the host-queue share only with lines still waiting as notices: the test passed with the bytes already on the host's stream left uncounted. Requests are now moved to the stream one by one, and the answers half covers waiting notices.

## Watch out
- Clippy over the whole core workspace with warnings as errors fails on the vendored CLAP bindings, not on our code. CI lints a named package list.
- The engine cannot apply the reserved-ID rule itself, and a host's own replies can still fill its queue and close it. Both wait for the app sandbox (RFC 0022 step 6).

In the code: `core/control/rust/src/local_socket.rs` (`check_room`, `relayed_for`, `CHEAP_METHODS`), `PATHS` in `core/control/rust/src/rpc.rs`, `hosts/common/AppManifest.cpp`; `cargo clippy --workspace --exclude clap-sys --exclude oscairn-clap-sys`.
