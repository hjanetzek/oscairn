---
title: "A switched-off motion lane rests where it rests when playing: the middle when bipolar, 0 when unipolar"
author: Jacob
date: 2026-12-26
branch: opus-564-bipolar-off
cost: { minutes: 3, tokens: 62116 }
id: l-3861f301
scope: repo
status: active
src: agent
touches:
  - docs/performance-format.md
  - plugins/README.md
  - plugins/motion-sequencer/Cargo.lock
  - plugins/motion-sequencer/Cargo.toml
  - plugins/motion-sequencer/src/lib.rs
  - plugins/motion-sequencer/tests/motion.rs
---

## Decided
A Motion Sequencer lane with its Switch off sends its rest value, 0.5 for a bipolar lane and 0 for a unipolar one, as a MODX does with Motion Seq Master or the lane switched off. Sending 0 pushed bipolar boxes, pitch targets among them, to their minimum. The converter's run over 514 stock Performances found 25 such boxes (performance-converter#105).

## Watch out
The old test pinned the wrong 0 for a bipolar lane, so passing tests did not prove the behavior. Motion Seq Master is no parameter of its own: it is a Performance control on every lane's Switch, so this one rest rule covers both switches.

In the code: plugins/motion-sequencer/src/lib.rs `rest()` used by `at()` and the off branch of `point()`; tests `the_switch_rests_at_the_middle_when_bipolar_and_starts_again`, `the_switch_rests_at_zero_when_unipolar`; plugin 0.1.1.
