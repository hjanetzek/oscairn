---
title: "A Performance v14 bundle cannot be swapped onto the FANTOM with the old owner library through swapg's own ST Final check"
author: Jacob
date: 2026-12-22
branch: fantom-rfc52
cost: { minutes: 54, tokens: 242102 }
id: l-8a88b746
scope: repo
status: active
src: agent
touches:
  - core/control/src/package4.cpp
---

## Decided
Swap a bundle that reads only Performance version 14 onto the test unit through a copy of swapg.sh whose check loads nothing and accepts ST Final or Untitled, then install the rebuilt owner library. Rollback still works with that copy, because the old bundle opens ST Final itself.

## Tried and ruled out
- Plain kb-install.sh: the new engine opens the unit's older ST Final with "unsupported format version", falls back to Untitled, and swapg's ST Final check fails, so it rolls back.
- A copy that checks the name "Untitled": on the v14 bundle performance.info gives Untitled no name, so the check read an empty string. Treat a missing name as Untitled; an RPC error still prints nothing and fails.

## Watch out
- Two plugins whose model type kind is the plain word `model` both get the folder `Models` under RFC 0052's naming rule, and the host refuses the second package. Check the published Types/ folders for clashes before a device install.
- A model package whose library part is published with items 0 installs "successfully" as an empty library. Check packages.installed's part `items` count, not only the job state.

In the code: notes/scripts/kb-verify-rfc0052.sh (makes kb/swapg-rfc52.sh), kb-lib.sh unit_info uses i.get('name'); host rule in core/control/src/package4.cpp libraryPart and packages_install.rs validate_library_part.
