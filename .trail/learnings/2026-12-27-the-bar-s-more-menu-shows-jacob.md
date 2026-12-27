---
title: "The bar's More menu shows only the scrolled view at FANTOM size, and an extra tool can push items past it"
author: Jacob
date: 2026-12-27
branch: opus-511-default-marker
cost: { minutes: 60, tokens: 392542 }
id: l-c1018aad
scope: repo
status: active
src: agent
touches:
  - ui/src/params.rs
  - ui/src/tests/param_list.rs
  - ui/src/tests/plugin_layout.rs
  - ui/src/tests/search.rs
  - ui/src/tests/part_edit.rs
  - ui/src/shell.rs
  - ui/src/menu.rs
  - ui/src/nav.rs
  - ui/src/topbar.rs
  - ui/src/grid.rs
---

## Decided
The bar's "More" menu at FANTOM size (1280×720, scale 1.55) shows about 7 visible rows. `menu_rows()` in tests returns only the visible viewport, not all items. When a new tool is added to the bar (like Default), items that were at the edge of the visible window (like Sidechain at index 7) become scrolled out. Test code that uses `invoke_tapped(at("label"))` from `menu_rows` fails because the item is not in the visible rows.

## Tried and ruled out
Adding `f.screen.frame()` before `invoke_more_tapped()`: doesn't help because the menu model is already populated, it's just that the view is narrower than the item list.

## Watch out
Any test that opens the bar's More menu and expects to find an item by its position in `menu_rows()` breaks when a tool is added above that item. Use dial navigation (`while menu_rows().cursor != target { Move by 1 }; Confirm`) instead of `invoke_tapped(at("label"))` for items that might not be in the visible window at all screen sizes.

In the code:
- `ui/src/menu.rs:136`: `level.items[first..end]` — only the scrolled view is in the Slint model
- `ui/src/menu.rs:278`: `tap(row)` does `first + row`, so the row is viewport-relative
- `ui/src/tests/part_edit.rs:648`: the `tap_sidechain` closure navigates to Sidechain by moves
