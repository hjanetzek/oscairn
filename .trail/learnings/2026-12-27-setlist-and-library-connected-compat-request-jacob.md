---
title: Setlist and Library connected() compat request changes the test fixture request count
author: Jacob
date: 2026-12-27
branch: opus-179-185-moving-sounds
cost: { minutes: 75, tokens: 639298 }
id: l-25fbb308
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/versions.rs
  - core/control/rust/src/rpc.rs
  - ui/src/parts.rs
  - ui/src/library/version_plan.rs
  - ui/src/library/mod.rs
  - ui/src/library/actions.rs
  - ui/src/library/catalog_flow.rs
  - ui/src/setlist.rs
  - ui/src/setlist/manage.rs
  - ui/src/shell.rs
---

## Decided
The Setlist screen's `connected()` and Library screen's `connected()` both send a
`plugins.compatibilityReport` request on connect (RFC 0043 step 7). Every test fixture that
creates a setlist or navigates to one must account for this extra request.

## Watch out
- `serve(N, ...)` in test helpers reads exactly N requests. The setlist fixtures went from
  12 to 13 (`on_setlist_doc`, `on_placeholders`, the inline fixtures in tests.rs, light_theme.rs,
  loading.rs). The Play-on-shell fixture went from 18 to 19.
- `bar.rs`'s `request_in` and `tests.rs`'s `Fixture::answer` skip known background requests in a loop.
  `plugins.compatibilityReport` must be in those skip lists, or later tests that read the "next"
  request will get the compat request instead of the one they expect.
- `library_fake.rs`'s `Fake::called()` returns ALL calls ever made, including the setlist's
  `{"open": false}` compat request. Tests that assert on `called("plugins.compatibilityReport")`
  must expect both the setlist's and the parts status's calls.

In the code: `ui/src/tests/setlist_bar.rs` (serve count), `ui/src/tests/bar.rs:42` (request_in
skip list), `ui/src/tests.rs:452` (Fixture::answer skip list).
