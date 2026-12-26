---
title: "On a branch cut from a batch branch, check learnings against the batch, not main"
author: Jacob
date: 2026-12-26
branch: opus-docs-sweep
cost: { minutes: 1, tokens: 1296 }
id: l-f3d0395b
scope: repo
status: active
src: agent
---

## Decided
A docs or fix branch started from a batch branch (not from main) is checked with trail check against that batch branch. By default it compares with main, so it reads the whole batch (225 files here) and reports the batch's own conflicts as if they were the branch's.

## Watch out
Run without a base it fails with ten conflicts in code the branch never touched. Only the conflicts from the run against the batch belong in the commit message.

In the code: `trail check --base batch-1225c` (the batch branch this worktree was cut from) gave 8 files and 1 word-match conflict; plain `trail check` gave 225 files and 10.
