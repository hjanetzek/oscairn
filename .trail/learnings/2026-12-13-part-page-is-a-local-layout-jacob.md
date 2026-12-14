---
title: "PART page is a local layout page, not the Part list (#531)"
author: Jacob
date: 2026-12-13
branch: part-page-531
cost: { minutes: 10259, tokens: 65614948 }
id: l-0157b6fb
scope: repo
status: active
src: agent
touches:
  - "ui/src/params.rs#local"
  - "ui/src/shell.rs#part_page"
---

## Decided
- PART chosen in Part Edit opens Screen::Params with params::Screen::open_local and the host layout ui/layouts/part.json; Screen::Part (the old Part settings list) is no longer reached from Part Edit. part::Screen stays the model: page() gives params.list-shaped parameters, values and every value's text; page_set() maps a set value to the same requests the list sent.
- The page asks the engine nothing: on_params drops a local page's requests and turns its params.set into part edits; on_part pushes a fresh snapshot (part_page) after every part change, so graph.changed, controls.changed and refusals show.
- Actions (Rename, Load sound, Save as sound, Insert effects, screen keys, Remove part) are two-valued parameters drawn by the layout format's `button` element (added for this page, generic): a press sets 1, page_set does the action, the next snapshot puts 0 back. One tile per parameter per page (split_placed), so each action is its own parameter.
## Watch out
- A layout's visibility rule needs its parameter in the list: hidden facts are read-only parameters (not FLAG_HIDDEN, which editor_parameters drops).
- With tabs at the bottom, params at_top() is tile 0, and the dial reaches the tabs after the last tile; arrow keys still go the old way.
- Shell tests that walked the Part list to Insert effects or Sound now use tests/part_page.rs choose(ui, "Insert effects…", "") (an empty choice presses the tile).
- Octave and Transpose are two steppers over one transpose: part::Screen.octave remembers the octave shown when either was pressed, else a mixed-sign value reads wrong (−1 then Octave + showed 0 / +11).
- Placed rows that do not fit the view become one-line tiles (grid::LINE); trailing unused grid rows no longer pad a page; spare height is capped at TILE/5 except for drawbar/upright rows (the organ test needs them long).
