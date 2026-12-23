---
title: "Identical builds under two plugin IDs: the installer mixed them up, not the package index"
author: Jacob
date: 2026-12-22
branch: opus-585-identical-plugins
cost: { minutes: 17, tokens: 276417 }
id: l-4e99d66e
scope: repo
status: active
src: agent
touches:
  - core/control/tests/package_parts.py
---

## Decided
Issue 585 suspected the repository index. Reproduced, the index was right: each plugin ID has its own package entry, and only the content-addressed listing blob is shared, which RFC 0050 wants (same files, same listing, same hash; IDs live in the manifest). The fault was on the device. A build part has no ID or version of its own, so "this device has this part already" matched on platform and listing hash alone. With the first plugin installed, the second one's build was taken as held, then refused with "a build part does not match the build installed here". A held build part is now also matched by the plugins (format, ID, version) it holds.

## Tried and ruled out
Putting the plugin ID into the listing, so the hashes differ: it breaks RFC 0050's identity rule and the sharing of blobs between packages.

## Watch out
- The issue 745 spoof test used the same bytes for both plugins, so it was really testing this bug: its "spoof" was a valid package. Its two builds now differ (at the same size, or the installed-bytes check refuses first).
- When both packages are installed, two records hold the same listing. A lookup that returns the first match can return the other plugin's. Test it by installing the second package twice in a row; alternating the two hides it.

In the code: SkipPart and Part::holds_builds (core/package/rust), HeldPart and holdsBuilds (core/control C++), verified_held_builds / verifiedHeldBuilds, core/control/tests/package_parts.py.
