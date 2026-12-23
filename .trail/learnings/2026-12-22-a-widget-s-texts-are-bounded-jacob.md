---
title: "A widget's texts are bounded before it runs, and the cursor follows a moving stop's parameter, not its place"
author: Jacob
date: 2026-12-22
branch: opus-624-rfc51-step4
cost: { minutes: 30, tokens: 235182 }
id: l-2cc9387b
scope: repo
status: active
src: agent
touches:
  - ui/src/widgets/texts.rs
  - ui/src/widgets.rs
  - ui/src/params.rs
  - ui/src/theme.rs
  - sdk/rust/oscairn-plugin/src/lib.rs
  - sdk/rust/oscairn-plugin/src/ffi.rs
---

## Decided
- A runtime widget's texts are bounded statically, on the compiled object tree, not by a cap while it runs. Each name that can hold a text gets the longest text any source puts in it, raised until it settles; one fed by its own longer self never settles and is refused.
- When a widget's stops change, the cursor follows the parameter it was on first, then the place in the list, and an open gesture or edit ends when the parameter under it is another one.
- A layout's palette sets only the accent, positive and danger colors of its widgets, at 3:1 or better on the theme's background and surface. Inks, surfaces and the cursor's color stay the theme's, so the theme's own 4.5:1 text rule holds.

## Tried and ruled out
- Finding text growth in the trial: a text can double only at one value the trial never gives (`values[0] == 0.123 ? t29 : ""`).
- Telling properties apart by name alone: `component Tag { in property <string> text; Text { text: root.text + " Hz"; } }` then looks like a text feeding itself. A name is the element that declares it plus the property.
- Following a moved stop by its place in the list: a stop added before it left the knob on another parameter.

## Watch out
- A refusal can happen while the page is feeding or calling the widget, so laying the page out again must wait for the event to end (it panicked on a second borrow before).
- In a debug build on a loaded machine the 33 ms frame limit refuses honest widgets, so widget tests fail at random; judge them in release, as CI runs them.
- The page ignores an engine value for a moment after its own knob set that parameter: a test that turns a knob and then sends a value for it tests nothing.

In the code: ui/src/widgets/texts.rs (`bounded`), ui/src/widgets.rs (`Live::restop`, `relayout`), ui/src/params.rs (`relayout_in_place`), ui/src/theme.rs (`palette_color`).
