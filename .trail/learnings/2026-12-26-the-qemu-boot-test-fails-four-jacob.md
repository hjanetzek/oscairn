---
title: "The QEMU boot test fails four checks on main that have nothing to do with X: swap never turns on, and the log readers count as UIs"
author: Jacob
date: 2026-12-26
branch: opus-871-drop-xorg
cost: { minutes: 24, tokens: 90579 }
id: l-c7e7a7a4
scope: repo
status: active
src: agent
touches:
  - os/buildroot/external.mk
  - ui/src/apps/host.rs
  - os/buildroot/package/oscairn/oscairn.mk
  - os/scripts/boot-test.py
  - os/build.sh
---

## Decided
The X.org removal was judged by the boot test's display and keymap checks, which pass. The four failures were traced to other causes and given to their own issues (#178 comment, #935), not fixed in the X work.

## Tried and ruled out
Using CI as the baseline: CI does not run the QEMU boot test at all, so a failing check there says nothing about when it started failing. No image without the X change was built to compare.

## Watch out
- Compressed swap never turns on at boot. The session sets the shell cgroup's swap limit before memory accounting is enabled for that cgroup; only the UI enables it, later. Three swap checks fail because of this.
- The log reader is a symlink to the UI program, and BusyBox pidof matches by executable. Counting UIs with pidof gives 3 (the UI and two readers), not 1.
- "couldn't find a Compose file for locale C" from xkbcommon is a message, not a failure: key input still reaches the UI without X's locale files.

In the code: os/buildroot/board/common/session/usr/libexec/oscairn-session (compressed_swap, subtree_control), ui/src/apps/host.rs join_shell_cgroup, os/buildroot/package/oscairn/oscairn.mk (ln -sf oscairn-ui oscairn-log), os/scripts/boot-test.py "the UI and the compositor run on". Run with OSCAIRN_OS_VOLUME=<volume> os/build.sh test.
