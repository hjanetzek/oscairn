---
title: "Item pickers: the host's mode rule waits for a played block, and every PluginHost wrapper must forward set_item"
author: Jacob
date: 2026-12-21
branch: opus-rfc52s10
cost: { minutes: 43, tokens: 680718 }
id: l-ce38bcdc
scope: repo
status: active
src: agent
touches:
  - core/control/src/item_choice.cpp
  - core/control/rust/src/session/item_choice.rs
  - docs/plugin-porting.md
  - core/control/src/layout.cpp
---

## Decided
- The mode rule (RFC 0052, models for some modes) runs at a control tick after an audio block has played the new filter value: the control layer notes the value when it sends it (host-side cached parameterValue) with the frames processed then, and acts once framesProcessed has moved on. A plugin checks set_item against the mode it is playing, which only changes in process(), so a set_item in the same tick as the params.set is refused ("does not fit the current mode"). The same rule covers params.set, scenes, controls and the plugin's own changes, since all reach the cached value.
- The control layer reads a node's item-picker elements straight from its plugin's layout files (layoutPickers / layout_pickers), cached per host instance, not through the full layout check, which needs the plugin's parameters.
- itemChoices lives in the undo Model (so removing and restoring a node keeps it), and a choice is its own step type (ChoiceStep) that calls set_item; the baseline is reset after the choice so record() does not make a second step of the map change.
- A node's itemChoices is written only when not empty, so recorded vectors and transcripts of Performances without pickers did not change.

## Watch out
- Nodes in a session are usually wrapped (PreparedInstrument, the instrument pool; SoundContext for shared instances). A new PluginHost call must be forwarded by each wrapper, C++ and the Rust pool.rs Host enum, or the plugin looks as if it lacks the extension ("Plugin does not support item choice").
- The Rust versions.move refuses every node with a state (no plugin worker wired yet), so only the C++ move drops itemChoices of pickers the new layout lacks (tested in control-moves-review). Port the filter with the Rust move's worker.
- A model item installed from an archive into the user's own storage gets a fresh 16-digit ID; the Rust install made 32 digits until this slice, which only replay of item-picker.txt showed.

In the code: core/control/src/item_choice.cpp, core/control/rust/src/session/item_choice.rs, layoutPickers in core/control/src/layout.cpp, watchModes after sendParameters in Session::service, core/control/tests/transcripts/item-picker.txt, fixtures in core/control/tests/fixtures/item-picker.
