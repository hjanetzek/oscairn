---
title: "Part Edit's big repaints after the meter fix came from Slint merging its dirty boxes greedily; the core is vendored with a pair merge"
author: Jacob
date: 2026-12-26
branch: opus-733-part-edit-33ms
cost: { minutes: 75, tokens: 142483 }
id: l-b0873011
scope: repo
status: active
src: agent
touches:
  - ui/vendor/i-slint-core-1.18.1/partial_renderer.rs
  - ui/Cargo.toml
  - core/Cargo.toml
  - ui/src/tests/fm_cost.rs
---

## Decided
Slint 1.18's dirty region holds three boxes. When a fourth came, it was merged into whichever held box grew least. Once the chain column's level bars took all three, the top bar's CPU figure joined a bar box, and the frame repainted the rectangle between them: 213-284 kpx a frame on Part Edit, against about 30 kpx for what really changed. Now the two of the four boxes that grow least together are merged, so the far box keeps its own. i-slint-core is vendored with that one change, as the renderer and KMS backend already were.

## Tried and ruled out
Blaming the Play screen's params_changed, or the params page's show(): with one changing value only that row repaints. Big repaints for many values are real rows plus the merge.

## Watch out
Print the region's rectangles with RenderingRotation::NoRotation to read them as screen coordinates; rotated ones are easy to misread. Eight changing full-width rows still repaint about 460 kpx; that is the rows themselves.

In the code: ui/vendor/i-slint-core-1.18.1/partial_renderer.rs DirtyRegion::add_box, ui/vendor/dirty-region.patch, patch entries in ui/Cargo.toml and core/Cargo.toml, test ui/src/tests/fm_cost.rs part_edit_while_playing_costs (meters+cpu < window/20).
