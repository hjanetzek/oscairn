---
title: "Plugin tabs placed by context: bottom in Part Edit's pane (#622)"
author: Jacob
date: 2026-12-14
branch: tabs-622
cost: { minutes: 10782, tokens: 66147171 }
id: l-fbd53bbb
scope: repo
status: active
src: agent
touches:
  - "ui/slint/theme.slint#TabPages"
  - "ui/src/params.rs#placed"
  - ui/slint/shell.slint
  - "ui/src/settings_look.rs#Appearance"
---

## Decided
- TabPages resolves placement as: the person's Theme.tab-placement-setting (Settings, Appearance, tab-placement.txt) if not auto, else the theme's tabPlacement if not auto, else the screen's context. shell.slint gives the Grid context bottom while part-edit is true (screen 7 with EditState tiles), auto otherwise. The theme format was left at auto/top/side (no bottom), so Theme.cpp and theme.schema.json did not change.
- The PART page's old pages-bottom flag (keyed on params local) is gone; the PART page is bottom because it is always in Part Edit's pane. With a fixed person's setting it follows the setting too.
## Watch out
- params::Screen reads the placement through Shell's out property grid-layout (evaluated at once), not GridState.layout: that one is set by a changed handler that runs later, so a dial move right after opening in a new context could see the old placement (reasoned from the handler timing, not observed).
- Along the bottom the dial order is rows over the tiles, tiles, tabs strip, pages strip; moving onto a strip lands on its shown entry (selected), not its end, as on top.
