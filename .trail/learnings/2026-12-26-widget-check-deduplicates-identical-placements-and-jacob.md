---
title: Widget check deduplicates identical placements and the contract has an optional names property
author: Jacob
date: 2026-12-26
branch: opus-951-widget-check-dedup-names
cost: { minutes: 27, tokens: 188402 }
id: l-d6c248fa
scope: repo
status: active
src: agent
touches:
  - ui/src/widgets.rs
  - ui/src/params.rs
  - docs/layout-widgets.md
  - docs/rfcs/0051-layout-widgets-and-tabs.md
  - ui/src/tests/widget_check.rs
  - hosts/plugin-clap/rust/src/bin/widget_check.rs
  - ui/src/lib.rs
---

## Decided
The widget check (`check_layout`) caches the full outcome (compile + audit + trial + repaints_whole) by `(file, component, params, size, feeds, choices)`. Identical placements reuse the cached result, so classical-organ's 16 division pages of the same `StopTabs` widget compile and check once instead of 16 times.

The OscairnWidget contract (API 1) has an optional `in property <[string]> names` input, populated with the bound CLAP parameters' names in `parameters` order. The host sets it once at bind time (the names don't change). The check's trial sets sample names ("Parameter 1", "Parameter 2", ...). Widgets that don't declare `names` keep working unchanged.

In the code:
- `ui/src/widgets.rs`: `INPUTS` is now 8 elements (names between data and focused); `Contract` has a `names` model; `bind` zips 6 models; `Live::new` takes `names: Vec<String>`; `check_layout` has a `HashMap<CheckKey, CheckResult>` cache; `trial` and `repaints_whole` set sample names.
- `ui/src/params.rs`: `feed_widgets`'s `Live::new` call passes `widget.params.iter().map(|&i| self.params[i].name.clone())`.
- Docs: `names` row added to the In table in both `docs/layout-widgets.md` and `docs/rfcs/0051-layout-widgets-and-tabs.md`.
- The DAW plugin's checker (`hosts/plugin-clap/rust/src/bin/widget_check.rs`) calls `oscairn_ui::check_widgets`, which calls `check_layout`, so it gets both fixes automatically.

## Watch out
- The cache key includes `params`, `size`, `feeds` and `choices` because the trial and repaints_whole depend on them. Two placements of the same widget with different parameter counts get separate checks.
- `repaints_whole` modifies the shared `left` time budget. With the cache, `left` is consumed only the first time a unique widget is checked. Subsequent identical placements reuse the cached result without consuming `left`.
