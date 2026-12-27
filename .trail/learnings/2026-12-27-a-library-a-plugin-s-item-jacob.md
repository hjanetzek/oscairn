---
title: "A library a plugin's item list opened early went stale after a save, so the session could not find what it had just saved"
author: Jacob
date: 2026-12-27
branch: opus-plugin-check-fix
cost: { minutes: 11, tokens: 139255 }
id: l-9a658792
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/files/library.rs
  - core/control/rust/src/session/library.rs
---

## Decided
ItemListing::forget drops the library the list opened as well as what was listed. A plugin that lists items (oscairn.assets draft 5) before the session opens its own library makes the listing open one and keep it for the session to take. forget used to clear only `listed`, so after a save the session's library() took that old library, which had no rescan since, and the saved item was missing.

## Watch out
Only plugin builds that list items at load show it (va 0.16.0-0.17.0, rotary 0.5.0; older and newer va pass), so the sample-fixture tests did not catch it. Reproduce with the published archives in the packages repo: import-release.py's claim_range/extract_build give the builds, and oscairn-plugin-check finds its worker only beside its own exe or through OSCAIRN_VERSIONS_WORKER at build time, not through OSCAIRN_PLUGIN_WORKER.

In the code: core/control/rust/src/files/library.rs ItemListing::forget; Session::library in session.rs takes take_opened(); test a_save_drops_the_library_a_plugins_list_opened in session/library.rs.
