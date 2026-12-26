---
title: "The Library's status line shows only while there is a message, so layout tests must drive a real message, not set it"
author: Jacob
date: 2026-12-26
branch: opus-933-library-statusbar
cost: { minutes: 27, tokens: 94516 }
id: l-2922cbe4
scope: repo
status: active
src: agent
touches:
  - ui/LIBRARY-APP.md
  - ui/slint/library.slint
  - ui/slint/part.slint
  - ui/slint/shell.slint
  - ui/slint/theme.slint
  - ui/src/tests/library_compact.rs
  - ui/src/tests/library_layout.rs
  - ui/src/tests/scroll.rs
---

## Decided
The status line under the Library's list (#933) is about half a touch target tall and takes no room when there is no message, so the list is taller at rest. Tests that count rows or pick a window height to cut a row midway depend on this.

## Tried and ruled out
Setting PartState's message straight from a test: the Library writes its own message again every time it redraws, so the value never holds. Open a row (Confirm on the list) and serve the fake engine so the Library itself says something.

## Watch out
At rest at 1280x720 (scale 1.55), Normal and Compact both fit 9 whole rows. Compare the view in thousandths of a row (rows_view), not whole rows per view. The scroll test's window height (685) was picked so the view ends 0.3 to 0.7 into a row; if the status line or a row height changes, pick it again.

In the code: ui/slint/part.slint (footer, list-height), Theme.status-line in ui/slint/theme.slint, ui/src/tests/library_layout.rs the_status_line_is_slim_and_folds_away_at_rest, ui/src/tests/library_compact.rs, ui/src/tests/scroll.rs a_finger_scrolls_the_shared_list_from_the_row_cut_at_its_foot.
