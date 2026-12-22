---
title: "The macOS menu bar's items are added again each time a window takes the focus, and a window's place is kept by its content corner"
author: Jacob
date: 2026-12-22
branch: opus-25-desktop-window
cost: { minutes: 1, tokens: 4791 }
id: l-222b00cf
scope: repo
status: active
src: agent
touches:
  - ui/src/macos.rs
  - ui/src/windows.rs
  - ui/src/places.rs
---

## Decided
- Our menu items are added to whatever menu bar is up every time one of our windows takes the focus, and adding is skipped when they are already there. The UI toolkit makes a default menu bar for each window and puts that one up on focus, so items added once, at start, were gone as soon as a second window opened. This shipped unnoticed because the headless tests have no menu bar.
- A window's place is put back by us each time it is shown, also when it was only hidden. The toolkit destroys a hidden window and makes it again from the frame's corner, while the window library places a new window by its content's corner, so on macOS it would come back a title bar higher each time.
- On macOS the place kept is the content's corner in points; elsewhere it is the frame's corner in pixels, because on Windows only pixels are one coordinate space across displays of different scales.
- The Edit menu runs the same undo as the key, in the window with the focus, and is dimmed from what that window's top bar offers, so the two cannot disagree.

## Tried and ruled out
- Reading or pressing the menus from a script through the system's accessibility service: it times out on the build Mac (no permission). A temporary timer inside the program that prints the menu bar and performs items worked, with a small fake engine on a socket so that no audio or MIDI device is opened.

## Watch out
- Any change to the menus needs a real run with two windows open; no test sees AppKit.
- macOS itself moved a window placed past every display back on screen, so our own bringing back was not seen to act there; its arithmetic is tested.

In the code: `follow_window`, `put`, `place_of` and `bring_back` in `ui/src/windows.rs`, `install_menu` in `ui/src/macos.rs`, `ui/src/places.rs`; the file is `windows.json` in the configuration folder; `--socket` starts no engine; Slint 1.18.1 `MudaAdapter::setup_default_menu_bar`, `WinitWindowAdapter::suspend`, winit 0.30.13.
