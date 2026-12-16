---
title: "Widget input models must track row dirtiness per index, not via VecModel"
author: Jacob
date: 2026-12-16
branch: widget-repaint-opt
id: l-0ae7b902
scope: repo
status: active
src: agent
touches:
  - ui/slint/grid.slint
  - ui/src/params.rs
  - ui/src/tests/fm_cost.rs
  - ui/src/widgets.rs
---

## Decided
- Use `RowTrackedModel` (per-row `Pin<Box<Property<()>>>`) instead of `VecModel` for widget contract arrays (`values`, `texts`, `steps`, `waiting`, `data`) in `ui/src/widgets.rs`.
- Return early from `Live::update()` when inputs are unchanged, and guard `Cursor` in `ui/slint/grid.slint` with `if data.cursor || data.editing:` while omitting unused `norm`/`arc`/`chosen`/`on`/`ghost` fields on `Control::Stop` tiles in `ui/src/params.rs`.

## Why
- In Slint 1.18.1 (`i-slint-core/model/model_peer.rs`), `VecModel`'s `ModelNotify` has a single `model_row_data_dirty_property: Property<()>` shared across all tracked rows. Calling `set_row_data(i, v)` marks every element in the widget that reads any index of that array (`values[k]` or `texts[k]`) dirty in `PartialRenderer::compute_dirty_regions`, causing a single cell change in an 8-row widget (`operators.slint`) to repaint the entire widget (258.9 kpx vs 2.1 kpx per frame — a 123x blowup).
- Unconditional `Cursor` in `Tile` dirtied the full widget stop bounding box whenever the stop tile's `GridTile` struct updated.

## In the code
- `ui/src/widgets.rs`: `RowTrackedModel`, `Contract::update`, `Live::update`
- `ui/slint/grid.slint`: `if data.cursor || data.editing: Cursor`
- `ui/src/params.rs`: `tile_data` (`is_stop`)
- `ui/src/tests/fm_cost.rs`: `widget_repaint_costs`
