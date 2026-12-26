---
title: "To see BusyBox pidof's real behavior in Docker, run the busybox binary as pidof inside a glibc Debian image"
author: Jacob
date: 2026-12-26
branch: opus-935-934-template
cost: { minutes: 5, tokens: 90361 }
id: l-7a0960d8
scope: repo
status: active
src: agent
touches:
  - core/control/tests/performance.py
  - docs/performance-format.md
  - core/CMakeLists.txt
  - os/scripts/boot-test.py
  - os/scripts/test_boot_ui_count.py
---

## Decided
The boot test's UI count was checked against real BusyBox pidof, not only against a stand-in, because the bug was in how BusyBox matches processes.

## Tried and ruled out
- Doing it all in the busybox image: there every program is BusyBox itself, so a copy renamed oscairn-ui or a link named oscairn-log just says "applet not found" and nothing runs.
- Debian's own pidof (procps): it names only the UI, not the links to it, so the old count looked right there (1) and hid the bug.
- bookworm-slim: the busybox image's binary needs glibc 2.38, which bookworm lacks.

## Watch out
Run a real program (Debian's sleep) as oscairn-ui, with oscairn-log links to it, and put the busybox binary first on PATH under the name pidof (`ln -s /bb /b/pidof`). `busybox --install` fails if the binary is mounted under another name. That gives old 3 and new 1, as the guest does.

In the code: os/scripts/boot-test.py UI_COUNT; os/scripts/test_boot_ui_count.py; docker run debian:trixie with busybox copied out of the busybox image.
