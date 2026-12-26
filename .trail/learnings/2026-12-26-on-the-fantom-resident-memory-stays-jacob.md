---
title: "On the FANTOM, resident memory stays flat over 3,000 Performance switches, and plugin hosts never live long enough to leak (issue 876)"
author: Jacob
date: 2026-12-26
branch: opus-876-soak-audit
cost: { minutes: 28, tokens: 9643 }
id: l-bb08ca89
scope: repo
status: active
src: agent
---

## Decided
- The device half of the soak audit is settled by a measurement, not a test: 3,000 Performance switches on a FANTOM-07 (bundle 2f9ef67a, batch-1225c), each with a short chord, quiet every tenth switch, and every 100 switches the same Performance opened, notes stopped, 40 s quiet, then each process's resident, anonymous and swapped memory read from /proc.
- Engine: anonymous memory 79 to 85 MiB at every checkpoint, median 80 in both the first and the second half; resident 106 to 116 MiB; nothing of it swapped. The allocator effect seen on macOS (resident climbing while allocated bytes stay flat) does not show on the device's C library.
- Plugin hosts: 676 different hosts over the run, none seen at more than two checkpoints in a row (at most 100 to 200 switches), all of them together 198 to 239 MiB anonymous plus swap. A leak inside one host cannot grow past what that host does in its short life, so the "leak inside a worker is not ruled out" question from the macOS run does not matter on the device.
- Available memory 253 to 309 MiB after the first checkpoint, no memory kill, no refused load.

## Tried and ruled out
- Following one host's memory across the run, as planned: no host lives long enough. Counting hosts together is what shows a bound.
- Locating the "about 23 bytes a switch outside the Rust heap" from the macOS test on the device: 23 bytes times 3,000 is about 70 KB, under the checkpoint-to-checkpoint noise of several MiB. Still not located; it is not visible on the device either.

## Watch out
- The same run lost about 8 audio blocks per switch (24,020 underruns in 3,000 switches, steady at 600 to 1,100 per 100 switches, no rise over time). Each switch came 1.6 s after the last with a chord struck right after the load. That is a switch-audio question, not memory.
- The UI had 12 MiB swapped at the end; the 64 MiB of swap in use on the unit is mostly not Oscairn's.

In the code: nothing changed. The run's script and data are kept outside the repository. Reading on the unit: /proc/<pid>/status VmRSS, RssAnon, VmSwap of oscairn-engine, oscairn-ui and oscairn-plugin* under the bundle's root.
