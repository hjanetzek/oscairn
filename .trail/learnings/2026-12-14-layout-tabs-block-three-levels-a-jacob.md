---
title: "Layout tabs block: three levels, a side per level (#623)"
author: Jacob
date: 2026-12-14
branch: tabs-623
cost: { minutes: 11198, tokens: 67729953 }
id: l-bdbf8cb0
scope: repo
status: active
src: agent
touches:
  - "ui/slint/theme.slint#TabPages"
  - "ui/src/tabs.rs#Page"
  - "ui/src/params.rs#arrow"
  - "ui/src/plugin_layout.rs#parse"
---

## Decided
- The third level is not a new model dimension: tabs::Page.tabs holds every page of elements under a page (flat), and Page.groups names the second level with each one's range of tabs. Entries, groups(), page keys and Placed.tab stay flat, so only the strips (Strip::Subs, shown_group, shown_sub, go_sub) know about groups. A page without a third level has empty groups and behaves as before.
- Sides are numbered 0 top, 1 left, 2 bottom, 3 right, chosen so the host's old mode (0 strips, 1 rails, 2 bottom) is the same number; a level left to the host takes the side of the level above it.
- A layout's declared placement wins over the person's Tab placement setting (owner, RFC 0051 open question 1); the test sets each setting and checks the sides do not move.
- A declared rail fits only where a rail gets the theme's width (width * side-share >= rail-width) and the rails leave half the width; the half-width rule alone never fired, since base-rail is capped at 12% of the width.
## Watch out
- The keyboard theme (oscairn-block) draws folder tabs; a right rail is the left one mirrored (TabShape/RailItem/Rail `mirror`), so check right rails in both styles.
- At DESKTOP and FANTOM full page the host's auto picks rails, so a test that only checks a declared `left` cannot tell it from the host's choice: vary the setting.
- Since #690 the rules live in oscairn-layout (core/layout/rust: `pages_of`, `tabs_block`, version 1 or 2), ported from layout.cpp with the same words. The C++ recorder (core/control/tests/files_vectors.cpp) appends the version 2 cases after layoutCases(), and layouts-drawn.txt marks them "version 2" (the old UI reader that drew the rest is gone); the Rust replay strips the empty version 2 fields from Debug before comparing old drawings.
