---
title: "The build's own tools need their own CVE ignore entries, and the report is re-run after every Buildroot move"
author: Jacob
date: 2026-12-26
branch: opus-821-cve-triage
cost: { minutes: 10, tokens: 75117 }
id: l-b74a90d8
scope: repo
status: active
src: agent
touches:
  - os/buildroot/external.mk
  - os/build.sh
  - os/scripts/cve-report.py
---

## Decided
The last four matches of the FANTOM bundle's report were all build tools (host GCC, host Bison). They were ruled out with their own entries, so the whole report, tools included, reads 0. The Bison pair needs a crafted grammar, and Bison only reads the hash-checked grammars of the packages it builds.

## Watch out
- An entry for a target package does not cover its host build: `GCC_FINAL_IGNORE_CVES` left `host-gcc-final` and `host-gcc-initial` listed until they got `HOST_` entries of their own.
- After the pinned Buildroot moves, run the report again and confirm the versions the entries name are unchanged. An entry whose package moved on should be removed.

In the code: os/buildroot/external.mk (HOST_GCC_INITIAL/HOST_GCC_FINAL/HOST_BISON_IGNORE_CVES), `os/build.sh cve oscairn_fantom_bundle_defconfig`; the report puts any ref starting with `host-` under the build's tools (os/scripts/cve-report.py).
