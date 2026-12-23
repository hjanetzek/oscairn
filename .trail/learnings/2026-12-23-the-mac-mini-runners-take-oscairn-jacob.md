---
title: "The Mac mini runners take Oscairn's jobs only with a label that says the machine is ready"
author: Jacob
date: 2026-12-23
branch: batch-1222c
cost: { minutes: 1, tokens: 4897 }
id: l-c496702f
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/ci.yml"
---

## Decided
The macOS jobs go to the Mac mini only when one of its runners is online and carries a second label saying the machine can build this code; without it they go to the hosted runners. The label is set by hand after the machine is upgraded, because the runner API tells a runner's system but not its version or its Xcode.
In the code: choose-macos-runner in ci.yml, label oscairn-macos-15 beside oscairn-mini. The machine needs macOS 15 or later, a current Xcode, and ccache, ninja, lilv and lv2 installed.
## Tried and ruled out
Choosing the mini whenever a runner was online: on macOS 14 with Xcode 15.2 all four first macOS jobs failed, twice (PR 814 and PR 826). Homebrew has no bottles there, so ccache builds z3 from source and fails; and Rust programs link against an SDK without os_sync_wait_on_address (macOS 14.4 and later), so the plugin core and oscairn-render do not link.
## Watch out
Do not name the label macos-15: a self-hosted runner with that label would also take jobs that ask for the hosted macos-15. The runner is chosen once per run, so rerunning failed jobs goes to the same kind of machine. Not tried: pointing the linker at the Command Line Tools' newer SDK on the mini.
