---
title: "The widget check must follow a widget's globals, and a path split in two is drawn half a stroke short"
author: Jacob
date: 2026-12-22
branch: opus-625-rfc51-step5
cost: { minutes: 55, tokens: 319997 }
id: l-7b9da68a
scope: repo
status: active
src: agent
touches:
  - ui/src/widgets.rs
  - ui/src/tests/widget_check.rs
  - sdk/rust/examples/sine/Layouts/widgets/envelope.slint
---

## Decided

- The audit of a compiled widget also walks the globals its expressions name, when a file of the widget's wrote them. A Slint `global` is no element's child or base, so its functions and bindings were never read: a widget that called `debug()` or read `animation-tick()` through a global of its own passed the allow list.
- Fixed colors are found in the source text, not in the compiled tree. The compiler replaces a constant property by its value, so the tree names the line that uses a color and not the one that writes it, and loses a global that holds only constants.
- A refusal inside one of Slint's std-widgets names the line of the plugin's file that uses it.

## Tried and ruled out

- Following every global: Slint's own style global is named by any `Text` without a color and calls `AccentColor`, so ordinary widgets were refused. The cargo tests missed it (their texts all set a color); the plugin check's memory test in ctest showed it.

## Watch out

- Slint scales a `Path` into its rectangle less the stroke, so two paths that should meet at an edge leave a gap one stroke wide. Make each a stroke wider than its half, overlapping.
- The frame limit is timed on the wall clock, so the widget tests can fail on a busy computer: in Docker on Linux 6 of 12 runs failed on main and 3 of 12 with this change, on macOS 1 run right after a compile. Compare with main before blaming a change.

In the code: `audit`, `element_place`, `fixed_colors` and `repaints_whole` in ui/src/widgets.rs; the cases in ui/src/tests/widget_check.rs; the example sdk/rust/examples/sine/Layouts/widgets/envelope.slint.
