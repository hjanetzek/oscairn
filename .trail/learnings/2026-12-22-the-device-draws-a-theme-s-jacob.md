---
title: "The device draws a theme's edges where the desktop does; they only move at a rounded 1.55 scale"
author: Jacob
date: 2026-12-22
branch: opus-26-rust-ui-leftovers
cost: { minutes: 31, tokens: 286398 }
id: l-7ac9aae4
scope: repo
status: active
src: agent
touches:
  - docs/rust-ui.md
  - ui/src/apps/host.rs
  - ui/src/tests/apps_host.rs
  - ui/src/tests.rs
---

## Decided
Item 6 of issue 26 (device rendering must match the desktop) needs no renderer change. The FANTOM-07 draws every screen turned a quarter, and at the profile's own scale every straight edge lands on the desktop's pixel in every theme. Only the anti-aliased pixels of round corners differ slightly.
In the code: ui/src/tests/turned.rs draws Play and Home both ways and compares them (Screen::turned in ui/src/tests.rs). The scale is 1.549664, from Profile::load("fantom-07").

## Tried and ruled out
Vendoring and patching Slint's software renderer: it would only change corner shading (under 64 of 255 on a few pixels) and move rounding ties the device does not hit.

## Watch out
The docs and most picture tests say 1.55. At exactly 1.55, 10 logical pixels are 15.5, a rounding tie, and the turned renderer rounds it the other way: whole edges land a pixel off. Use the profile's scale to judge what the device shows. Scale 1 has the same ties where a layout centers on half a pixel, so a turned panel at scale 1 would show them.
Not compared on the keyboard's own screen.
