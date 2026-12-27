---
title: "RFC progress checkboxes: a later step's completion proves an earlier step's stale Left"
author: Jacob
date: 2026-12-27
branch: opus-rfc-checkbox-sync
cost: { minutes: 1, tokens: 20907 }
id: l-3c6c13da
scope: repo
status: active
src: agent
touches:
  - docs/rfcs/0049-control-layer-in-rust.md
  - docs/rfcs/0047-daw-plugin.md
  - docs/rfcs/0041-windows-desktop.md
  - docs/rfcs/0048-plugin-sdk.md
---

## Decided

A progress step whose "Left:" items are contradicted by a later checked step is complete. In docs/rfcs/0049-control-layer-in-rust.md, step 4 said "Left: the timing below on the FANTOM, and the owner playing it" while step 5 (C++ deletion) was already checked — the flip happened, so the Left was stale. The box was ticked with step 5's commit as proof.

For docs/rfcs/0047-daw-plugin.md, steps whose remaining items are explicitly deferred to another step ("learn waits for step 6", "the editor shows the warning (step 12)") are checked off when their own scope is built. The deferred item belongs to the later step's checkbox, not this one's.

## Tried and ruled out

Checking off docs/rfcs/0041-windows-desktop.md steps 2-6: each gate requires real-Windows-machine testing (WASAPI audio, MMCSS 10-minute deadline, DPI change on Windows 11) that cannot be confirmed from git history alone. Only step 1 (CI builds with MSVC, ctest passes) has a gate that is purely CI-verifiable.

Checking off docs/rfcs/0048-plugin-sdk.md steps: the layout files are substantially built (#430) but the step descriptions have no built/left annotations and the gates require FANTOM-0 testing that is not confirmable from commits.

## Watch out

A step that says "made the default (date)" AND "Left: X" is inconsistent — the Left predates the flip. Read the later steps before trusting a Left annotation.

Steps whose "Left:" is "a run in a real host" (RFC 0047 steps 8-13) are NOT covered by the REAPER Docker test, which references only steps 2-3. Each feature needs its own real-host test to be checked off.
