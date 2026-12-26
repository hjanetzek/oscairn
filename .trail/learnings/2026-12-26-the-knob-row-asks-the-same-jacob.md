---
title: "The knob row asks the same params.get and params.text as the control popup, so a popup test answers every one until the popup shows it"
author: Jacob
date: 2026-12-26
branch: opus-945-play-control-text
cost: { minutes: 13, tokens: 112829 }
id: l-eb03d2ad
scope: repo
status: active
src: agent
touches:
  - docs/rust-ui.md
  - ui/src/row.rs
  - ui/src/tests/popup.rs
---

## Decided
Play's knob row (and so the controls panel and the screen knob bar) shows a control on one parameter as that parameter, asking params.get on every controls.changed of a shown control, as the popup does. It does not wait for params.changed: whether the engine reports a parameter moved by a control there was not confirmed.

## Watch out
On a profile whose Performance knobs show the control (fantom-07), every move now brings two identical params.get requests and two params.text, in no promised order. A test that takes the first one as the popup's answers the row's and leaves the popup's waiting. Answer each matching request the same until the popup state shows the answer.

In the code: ui/src/row.rs `lone`, `shown_as`, `controls`; ui/src/tests/popup.rs `answered`.
