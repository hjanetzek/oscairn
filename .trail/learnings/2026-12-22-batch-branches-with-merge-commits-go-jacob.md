---
title: "Batch branches with merge commits go in as their non-merge commits, cherry-picked"
author: Jacob
date: 2026-12-22
branch: batch-1221c
cost: { minutes: 1, tokens: 698 }
id: l-5c52a9ec
scope: repo
status: active
src: agent
touches:
  - core/engine/rust/src/worker/sys.rs
  - core/plugin-host/src/worker_common.cpp
---

## Decided
When a batch takes a branch that merged origin/main into itself, cherry-pick only its non-merge commits (`git rev-list --reverse --no-merges origin/main..<branch>`). Do not merge the branch. Its "Merge remote-tracking branch" commits have no issue reference, so they would put commits without one into main.

## Watch out
A branch's three-dot diff stat can look clean while its merge commits still lack references. Check `git log origin/main..<branch>` as well as the diff stat.

In the code: batch PRs into `main`; for m5-766-v2 (#766, touching `core/engine/rust/src/worker/sys.rs` and `core/plugin-host/src/worker_common.cpp`) only its 11 non-merge commits went into batch-1221c.
