---
title: "Rust Session stand-ins: a host with no plugin; what standins.txt cannot see; take_notes is observable after all (RFC 0049 step 4, #23)"
author: Jacob
date: 2026-12-14
branch: rust-session-standins
id: l-3c9e5a17
scope: repo
status: active
src: agent
touches:
  - core/clap-host/rust/src/instance.rs
  - core/control/rust/src/session/performance/load.rs
  - core/control/tests/replay.cpp
  - core/control/rust/src/bin/oscairn-replay-rust.rs
---
## Decided
- A stand-in is `Instance(H, Some(StandIn))`. H is a Host made with Host::create and no plugin, given the saved descriptor, ports and parameters, so every description read works unchanged. The methods that differ branch on the second field: process (zeros), asleep, the snapshot save and load (the files kept by relative path), set_parameter, parameter_text (%g at 6 digits), reset, reconfigure and send_event. The host functions gated on the plugin or on an extension are already safe with none.
- A damaged saved file is made with two host lines in both drivers: `! replace FILE FROM TO` (literal, every occurrence, FROM must be there) and `! remove FILE`.
## Watch out
- Three behaviors no transcript can see, so a planted break of each passes:
  - The save locks a stand-in without a build digest. On one machine the document's own lock entry equals the computed one.
  - A stand-in keeps the values set on it. Its save writes back the saved files, and params.get answers from the Session.
  - asleep: nothing ported yet reads it.
- The 2026-12-14 load learning says a kept instance's take_notes cannot be observed. It can, in a unit test: without it, the held note is cut at the change (tests/performance_switch.rs).
- A save placed in a transcript moves openRoot, so a later performance.reload reopens what was saved. Put saves only where that does not change what the transcript tests.
