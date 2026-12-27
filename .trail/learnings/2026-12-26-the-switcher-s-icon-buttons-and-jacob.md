---
title: "The switcher's icon buttons and evenly spaced bar icons fit at FANTOM scale without folding the Setlist's Play"
author: Jacob
date: 2026-12-26
branch: opus-947-948-949
cost: { minutes: 36, tokens: 339560 }
id: l-f4253128
scope: repo
status: active
src: agent
touches:
  - hosts/standalone/icons/music.svg
  - ui/slint/topbar.slint
  - ui/slint/home.slint
  - ui/slint/switcher.slint
  - ui/src/shell.rs
  - ui/src/shell/switcher_glue.rs
  - ui/src/switcher.rs
  - hosts/standalone/icons/lock-open.svg
  - hosts/standalone/icons/x.svg
  - hosts/standalone/icons/trash-2.svg
---

## Decided
The app switcher's row buttons (Lock/Unlock and Close) are now icon buttons
(padlock and x) instead of text buttons, and Clear all is a trash icon in the
"Open apps" header instead of a list row. The top bar's left-side icons
(Back, Home, App Switcher, and the shortcuts) are evenly spaced at the bar's
gap instead of packed tight.

The switcher suppresses Play's params.changed subscription while it covers the
screen (self.switcher.is_some()), so the software renderer does not repaint
Play's region under the semi-transparent scrim. Only the switcher triggers
this, not the menu or other brief overlays, since those are processed in one
event cycle and do not cause visible bleed-through.

## Tried and ruled out
Using covered() (which includes the menu, keyboard, piano, question, tempo)
for the params suppression: the Play controls test opens a menu to change
the view, and covered() unsubscribes/resubscribes around the menu, adding
an extra subscribe/unsubscribe pair that broke the test.

## Watch out
The icon buttons are square (button-h x button-h) instead of compact-width
wide. The finger tap coordinates in tests changed: the Close x is narrower
and further right. The loading chip in the owner test is about 9px narrower
(from ~175 to ~166) because the even icon spacing costs 3 * gap more than
the old packed layout.

In the code:
- ui/slint/switcher.slint: Entry's Lock/Close are now Rectangles with Image + TouchArea, not Button
- ui/src/shell.rs: follow_play_params uses switcher.is_none(), not covered()
- ui/slint/topbar.slint: room-for subtracts (left-icons - 1) * gap for the merged layout
