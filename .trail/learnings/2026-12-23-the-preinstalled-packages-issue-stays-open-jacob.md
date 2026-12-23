---
title: "The preinstalled packages issue stays open after the Rust flip, and which Linux container failures are not the change's"
author: Jacob
date: 2026-12-23
branch: batch-1223a
cost: { minutes: 62, tokens: 257229 }
id: l-e018d8ae
scope: repo
status: active
src: agent
touches:
  - docs/rfcs/0049-control-layer-in-rust.md
  - ".gitattributes"
  - core/clap-host/rust/tests/plugin_discovery.rs
  - core/clap-host/rust/tests/recorded/discovery-linux.txt
  - core/clap-host/rust/tests/recorded/discovery-macos.txt
  - core/control/CMakeLists.txt
  - core/control/README.md
  - core/control/rust/tests/library_scale.rs
  - core/control/rust/tests/versions.rs
  - core/control/tests/envelope_fuzz.py
---

## Decided
The issue on preinstalled packages in the Rust control layer does not close with the default flip. Its offline withdrawal case comes with the system image work, on another branch, and that case run against the flip's Rust fails: a list that comes with an image and no packages marks nothing withdrawn. It closes when both are merged and the case passes.

## Tried and ruled out
Taking the issue's own comment that the case passed: the test script on the flip's branch has no such case. Look for the case itself before closing on a done-when that names it.
Reading a run as root in an arm64 Linux container as the change's result: nine tests failed. Three passed as a normal user, one passed when run without load, and the two deadline tests fail the same on a clean main there.

## Watch out
A batch that adds a replay transcript must record the C++ answers for it, on macOS and then merged on Linux, or the Rust replays fail after the rebase.
A new container has no cargo registry, so the offline cargo tests fail at once with a missing crate: fetch first.

In the code: core/control/tests/preinstall.py, engine-rust-preinstall, core/control/tests/replay.py (record, --merge), core/control/tests/vectors/answers.txt. As a normal user: control-files-vectors, control-rust, control-app-install. Without load: engine-audio-devices-worker. Same on main: control-worker-deadline, control-rust-timing. (#23, #823, #832)
