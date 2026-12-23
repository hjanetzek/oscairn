---
title: "Look at the screen before trusting a plugin page's frame times on the FANTOM"
author: Jacob
date: 2026-12-23
branch: opus-fantom-rfc52
cost: { minutes: 130, tokens: 570221 }
id: l-776ea519
scope: repo
status: active
src: agent
touches:
  - ui/src/params.rs
  - ui/slint/grid.slint
  - ui/src/profile.rs
  - core/control/src/library.cpp
---

## Decided
A frame time of a plugin's page on the keyboard counts only with a screenshot from the same run. The item picker with 1000 models was measured that way at 33 to 37 ms median and 45 to 48 ms at the 90th percentile per step, over the 33 ms target; the EQ curve was refused by the shell's own check at 33.4 ms.

## Tried and ruled out
Two earlier runs gave good looking numbers for the wrong page. The UI falls back to the generated editor without a fault, for four separate reasons that hid one another: the layout places a hidden parameter (the whole file is left out), the widget does not compile, the layout's minimum height does not fit the pane, the widget is too slow on the device. The offline widget check passed the same EQ curve that the running shell refused, so near the limit it does not settle anything.

## Watch out
The FANTOM's screen is scaled by about 1.55, so Part Edit's pane is only about 649 by 350 units. A layout asking for 640 by 340 was refused there and one asking for 280 was accepted. Likely cause, not proven: the "Reading the parameters..." line takes 44 units while the layout is chosen, and the message that replaces it keeps them.
Models published as indented JSON are not listed by a host that looks for the info block by its exact bytes; the packages are fine.

In the code: `ui/src/params.rs` (`pick_layout`, `show`), `ui/slint/grid.slint` (`footer`), `ui/src/profile.rs` (`screen_scale`), `core/control/src/library.cpp` (`infoSpan`).
