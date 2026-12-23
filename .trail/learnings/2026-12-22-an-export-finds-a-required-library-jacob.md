---
title: "An export finds a required library's sample files by content, not by the name the device gave them"
author: Jacob
date: 2026-12-22
branch: opus-803-docs-polish
cost: { minutes: 36, tokens: 526721 }
id: l-4f3c33d2
scope: repo
status: active
src: agent
touches:
  - core/control/src/performance.cpp
  - core/control/tests/sample_packs.cpp
---

## Decided
exportArchive (core/control/src/performance.cpp, Rust session/export.rs) finds a required library's files by the whole `Items/<type-id>/` folder and, for `Types/`, by the SHA-256 of what is installed. #803 looked like the first half only (the type's folder was compared with one path segment); with just that fixed the library was still left out.
## Tried and ruled out
Matching the `Items/` prefix alone: the export then fails on `Types/<type>/sample.json is not here as published`, because an installed item type's file is named by the type's ID, not by its name in the package.
## Watch out
The Rust tests in core/control/rust/tests/archives.rs skip themselves and pass when OSCAIRN_TEST_MEMORY is unset: give it the kick-clap-fixture-normal.clap of a build, or a green run says nothing.
