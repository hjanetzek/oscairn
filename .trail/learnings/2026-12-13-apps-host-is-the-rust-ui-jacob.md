---
title: "Apps' host is the Rust UI (RFC 0022 step 3)"
author: Jacob
date: 2026-12-13
branch: rfc22-step3
cost: { minutes: 10320, tokens: 65694521 }
id: l-ba0cb7d8
scope: repo
status: active
src: agent
touches:
  - docs/rust-ui.md
  - ui/src/edit.rs
  - ui/src/shell.rs
  - ui/src/shell/edit_glue.rs
  - ui/src/tests/part_edit.rs
  - docs/layout-file.md
  - ui/slint/grid.slint
  - ui/src/tests/widgets.rs
  - ui/src/chain.rs
  - ui/src/params.rs
---

Decided: with the JUCE AppProcesses gone (#285), the Rust UI hosts app processes (ui/src/apps/host.rs) on a connection of its own to the engine, read with recvmsg, because the apps.connect reply carries the app's descriptor (SCM_RIGHTS) and the shell's main client reads through a BufReader that would drop it. Answers reach the UI thread as a synthetic 'oscairn.app.answered' event through the same post closure the engine client uses, so tests drive it via run_shell_until. Choices per action live in <config>/apps.json; the shell's own Setlist is a built-in offer of oscairn.send.performance only (a built-in offer the shell cannot hand over would make the choice a lie). Watch out: step 2's supervision (bounded restarts, hang rule, memory limit) is NOT in the Rust host; an app's own ask with no choice made is canceled. The engine-backed test (tests/apps_host.rs, python3 apps) skips in CI's ui-rust job, which has no engine.
