---
title: "System-wide scene select sits just under the Performance's own assignments and only in Performances with scenes"
author: Jacob
date: 2026-12-22
branch: opus-15-controls-screen
cost: { minutes: 28, tokens: 16419 }
id: l-865e2015
scope: repo
status: active
src: agent
touches:
  - ui/PERFORMANCE-APP.md
  - ui/src/apps/prompt.rs
  - ui/src/knobs.rs
  - ui/src/panel.rs
  - ui/src/row.rs
  - ui/src/shell.rs
  - ui/src/tests/panel.rs
  - ui/src/tests/parts.rs
  - ui/src/tests/row.rs
  - core/control/CMakeLists.txt
---

## Decided
The control that selects scenes by value in every Performance is one system-wide setting, not a general store of system-wide assignments: nothing else needs one yet. It resolves right under the Performance's own assignments and over a part's Sound's own, because the person chose it for every Performance and it must not change with the part selected. It counts as part of the default, so a control playing it is not marked custom and Reset leaves it. It is not an edit: no undo step, nothing saved in the Performance. Apps need the system permission for it, as for the other controller setup.
In a Performance with no scenes the control keeps its default, by the same rule as an assignment whose target is gone.

## Tried and ruled out
Buttons and footswitches are refused: they have no position to select by. The Panel row also leaves out controls with a standard function or a link (wheels, lever, HOLD), so nobody loses pitch bend by turning the dial; the engine still accepts them.

## Watch out
The scene a control last chose was kept across a Performance load, so with the control at the same place the first move in the next Performance selected nothing. Both control layers now forget it at a load.
The setting is no edit, so no graph.changed follows: the shell reads the Performance again after setting it, or Play's knob row shows the old target.
A Performance can only override it with another target; it cannot say "the built-in default here".

In the code: controllers.sceneSelect, data folder file scene-select, AssignmentLayer::System, ControllerMapping::opened, transcript scene_select.txt.
