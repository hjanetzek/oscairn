---
title: "A batch branch whose work is already on main is left out, and vendoring a crate means regenerating the device's crate list"
author: Jacob
date: 2026-12-26
branch: batch-1226a
cost: { minutes: 58, tokens: 132909 }
id: l-f5952a51
scope: repo
status: active
src: agent
touches:
  - os/buildroot/package/oscairn-ui-crates/crates.inc
  - os/buildroot/package/oscairn-ui-crates/oscairn-ui-crates.hash
  - os/scripts/ui-crates.py
---

## Decided
- A branch cut long before main whose own commit was already merged (rebased, with a new hash) is left out of the batch, not merged. Merging it would add nothing and would undo code main added around it since, and it would bring back files main deleted.
- When a crate moves from crates.io into ui/vendor, the device's crate list is regenerated in the same batch, or the image keeps downloading the crate it no longer uses.

## Tried and ruled out
- Cherry-picking the branch's one real commit: it conflicted in ten files, and every conflict was only main's newer code around changes already on main.

## Watch out
- `git cherry` marks a rebased commit "+" (not on main) when its patch differs only in the surrounding code. Check with `git log --grep` on the subject and `git range-diff A^! B^!` before resolving any conflicts.
- The crate-list check is not part of the Mac ctest run, so passing tests do not show it.

In the code: `git range-diff 6f146192e^! 45935f17c^!` (#848), `python3 os/scripts/ui-crates.py --check`, `os/buildroot/package/oscairn-ui-crates/crates.inc` and `.hash` (#733 i-slint-core).
