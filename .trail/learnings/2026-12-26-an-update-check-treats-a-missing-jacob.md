---
title: "An update check treats a missing published release as nothing newer, and recognizes the 404 by curl's message, not its exit code"
author: Jacob
date: 2026-12-26
branch: opus-update-404-calm
cost: { minutes: 5, tokens: 71062 }
id: l-bcb6ef37
scope: repo
status: active
src: agent
touches:
  - core/package/rust/src/bundle.rs
  - core/package/rust/tests/bundle.rs
---

## Decided
When the release file is not published (HTTP 404), checking for an update is not a fault: it says up to date and the Update page shows Nothing newer. Every other curl failure stays an error and carries curl's own message.

## Tried and ruled out
Matching curl's exit 22 for HTTP errors. curl 8.7 with -f returns 22 over HTTP/1.1 but 56 over HTTP/2 for the same 404, so the exit code alone misses it on real servers.

## Watch out
The stand-in curl in the package tests now answers a missing file with "returned error: 404" and exit 56, and https://nowhere.invalid/ with a DNS failure (exit 6).

In the code: core/package/rust/src/bundle.rs fetch() reads curl's stderr on a thread and returns Ok(false) when it contains "returned error: 404"; published() maps that to Ok(None).
