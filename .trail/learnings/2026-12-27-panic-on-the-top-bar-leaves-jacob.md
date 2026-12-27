---
title: "Panic on the top bar leaves the FANTOM's bar no room for wider icon spacing without folding the Setlist's Play"
author: Jacob
date: 2026-12-27
branch: opus-958-960-961-ui-polish
cost: { minutes: 39, tokens: 272361 }
id: l-64ad1886
scope: repo
status: active
src: agent
touches:
  - ui/src/shell.rs
  - ui/src/shell/quick_glue.rs
  - ui/slint/topbar.slint
  - ui/src/profile.rs
  - hosts/common/profiles/fantom-07.json
  - ui/slint/theme.slint
---

## Decided
The owner asked for both a Panic icon on the top bar (#960) and wider icon spacing on the FANTOM's touchscreen (#961). Panic sits after the actions and the recording mark, just left of the tempo, never folded into More, and is one dial stop (the one before the tempo). It works through the touch lock, as Back does. The FANTOM-07 profile asks for 16 units between the bar's icons (the bar's own gap is 8).

## Tried and ruled out
Keeping the Setlist's Play a button at the FANTOM's scale and widening the spacing as well. Measured at 1280x720, scale 1.55: with Panic in, the title has about 7 units above its least room, so any spacing above 9 folds Play, Edit, Record and Capture into More on the Setlist. Without Panic, about 21 would fit. So with these two asks on that screen, one of them has to give. 16 was shipped as asked; `the_setlists_play_stays_a_button_beside_the_icon` checks Play at the bar's own spacing only. The owner can set `iconSpacing` to 9 or less in the FANTOM's profile to get Play back.

## Watch out
Every test that walks the bar from its end, or stops when the cursor leaves the actions, has to count Panic (`leave_bar`, `on_the_bar`, the tempo test). Moving up out of a screen enters the bar on the last action, which is now `panic_stop() - 1`, not the stop before the tempo.

In the code: `panic_stop`, `bar_enter` and `bar_do` in ui/src/shell.rs, `panic` in ui/src/shell/quick_glue.rs, `icon-gap` and `Bar.icon-spacing` in ui/slint/topbar.slint, `bar_spacing` in ui/src/profile.rs, `screens[].topBar.iconSpacing` in hosts/common/profiles/fantom-07.json.
