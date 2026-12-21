---
title: "The device's item picker is the Library screen in a pick mode, not a new overlay (RFC 0052 slice 12)"
author: Jacob
date: 2026-12-21
branch: opus-rfc52s12
cost: { minutes: 30, tokens: 334817 }
id: l-d6bfac5e
scope: repo
status: active
src: agent
touches:
  - core/layout/rust/src/lib.rs
  - core/layout/rust/tests/item_picker.rs
  - ui/slint/grid.slint
  - ui/src/grid.rs
  - ui/src/library/item.rs
  - ui/src/library/mod.rs
  - ui/src/library/pick.rs
  - ui/src/params.rs
  - ui/src/plugin_layout.rs
  - ui/src/shell.rs
---

## Decided
The plugin page's item-picker opens the Library screen itself in a pick mode (one tab, the same search and sidebar, built-in pinned first, no bar actions or audition), so the RFC's "same component" holds and the Library's virtualized list is reused. Items are host-own focus stops numbered after the layout's selections.

## Watch out
- Leaving the parameter page normally unsubscribes params.changed; while its picker is open the subscription is kept so the list follows a mode (filter) change.
- In multi-window mode a picker must not be sent to the Library's own window: go() skips `elsewhere` while picking.
- The panel's cancel is the shell's uniform Back: one cancel closes the picker, it does not drop the cursor first.
- library.query items need `hash` for assets.choose (Item gained it).

In the code: ui/src/library/pick.rs, Library `pick`/`picking`/`refit`, Row::Builtin/Row::Loading; params.rs `picker_of`, `ask_chosen`, `take_pick`, `choose_item`, Control::Picker (grid kind 12 draws part.slint's Row); shell.rs on_params/go and library_glue.rs library_act; tests ui/src/tests/item_picker.rs.
