---
title: "Back, Home and the open apps are fixed icons on every top bar, and the Performance and Library shortcuts fit because Back's word became an arrow; SINGLE TONE s…"
author: Jacob
date: 2026-12-26
branch: opus-941-942-topbar-shortcuts
cost: { minutes: 46, tokens: 268164 }
id: l-91d07636
scope: repo
status: active
replaces: l-e849f166
src: agent
touches:
  - CREDITS.md
  - docs/rust-ui.md
  - hosts/standalone/icons/arrow-left.svg
  - ui/SETTINGS-APP.md
  - ui/slint/shell.slint
  - ui/slint/topbar.slint
  - ui/src/home.rs
  - ui/src/settings.rs
  - ui/src/settings_app.rs
  - ui/src/settings_look.rs
---

## Decided
- The owner asked (#941) for Back, Home and the open apps in fixed places, as on a phone: all three are on every screen's bar, side by side, each at the open apps' icon width. Back where there is nowhere to go back to and Home on Home are dimmed, never left out, so nothing moves. A dimmed icon is no cursor stop, so on Home the dial still enters the bar at the open apps.
- The owner asked (#942) for shortcuts after the open apps, Performance and Library unless the person chose others in Settings' Top bar page. They live in the same top-bar.json as the meters (`shortcuts`, app ids in order; left out while default, `[]` for none), so no new settings file and no new entry in the reset and restore lists.
- Every icon of the bar is bare (#941): More, Record, Capture and folded Undo and Redo lost the button box around them.
- The panel button between the Library and the Performance app is still the device's, in its panel map: SINGLE TONE on the FANTOM, and MENU opens the open apps. The agent chose both and the owner can move either.

## Tried and ruled out
- The Dec 25 view that the bar has no room for an icon of its own no longer holds. Back's word ("Back" plus button padding, about 60 px) became an arrow (32 px), and Home went from a touch target (44 px) to the icon width. That pays for the two shortcuts at 1.55, and the Setlist's Play stays a button (test `the_setlists_play_stays_a_button_beside_the_icon`). A third shortcut the person adds may fold it into More: that is their choice.

## Watch out
- Every test that walks the bar by a fixed count of moves had to count Home and the two default shortcuts (the tests' config folder has no top-bar.json, so the defaults are shown).
- A shortcut chosen in Settings is set on every window's shell from a zero timer: the window whose Settings changed is borrowed while its page runs, and `with_app` on it then would panic.
- A shortcut, like the panel's Library button, does nothing while a question or the text keyboard is open. `go` would close the question without its answer.

In the code: `BarIcon` and `BarShortcut` in ui/slint/topbar.slint, `bar_icons`, `bar_shortcuts` and `bar_do` in ui/src/shell.rs, `open_shortcut` and `bar_home` in ui/src/shell/switcher_glue.rs, `settings::shortcuts`, `TopBarPage` in ui/src/settings_look.rs, `navigate` action `library` in docs/panel-map.schema.json, `switch_library`, `function_button` in core/control/rust/src/session/controller_input.rs.
