---
title: "DAW plugin editor is a thin single-Performance wrapper with no Home, Switcher or device settings"
author: Jacob
date: 2026-12-27
branch: opus-954-daw-thin-wrapper
cost: { minutes: 15, tokens: 154307 }
id: l-f6014000
scope: repo
status: active
src: agent
touches:
  - ui/src/profile.rs
  - ui/src/embed.rs
  - ui/src/shell.rs
  - ui/slint/topbar.slint
  - ui/src/shell/library_glue.rs
  - ui/src/shell/switcher_glue.rs
  - ui/src/embed/tests.rs
  - docs/rust-ui.md
  - docs/rfcs/0047-daw-plugin.md
  - ui/src/library/mod.rs
---

## Decided
The DAW plugin's editor runs in embedded mode (#954): a thin wrapper around one Performance with
no Home screen, App Switcher, Setlist, Recorder or device Settings. The profile sets `embedded: true`
and lists only Performance and Library as apps.

The top bar shows Back (hidden on Play, the root), Performance and Library shortcut icons, the title,
and Performance actions in More (no Record/Capture). Escape on Library goes to Play; Escape on Play
stays on Play. `bar_icons`, `bar_do`, `show_bar` and `go_back` all branch on `self.embedded`.

The Slint Bar global has an `embedded` property that hides the Home and Apps icons with `if !Bar.embedded:`.

Standalone, FANTOM and desktop app modes are 100% unchanged: `embedded` defaults to false in both
`Profile::parse` and `Profile::default`.

In the code:
- `ui/src/profile.rs`: `embedded: bool` field on `Profile`, false in parse, set true only by `embed::profile()`
- `ui/src/embed.rs`: profile() lists only Performance and Library apps, sets `embedded: true`
- `ui/src/shell.rs`: `embedded` on App, gates `back_shown`, `bar_icons`, `bar_do`, `show_bar`, `go_back`
- `ui/src/shell/switcher_glue.rs`: `bar_home` and `switch_apps` are no-ops in embedded mode
- `ui/src/shell/library_glue.rs`: Library's `Outcome::Back` goes to Play instead of Home
- `ui/slint/topbar.slint`: `embedded` property hides Home and Apps icons

## Watch out
- `go_in` uses thread-local storage: in embed tests, dispatch it through the editor's task channel
  (`r.editor.ui.send(Box::new(|_| shell::go_in(0, ...)))`) or it runs on the wrong thread.
- The Windows embed test `in_a_windows_window` also had "Escape shows Home" and was updated too.
- Trail check flags false positives from "shortcut" and "top bar" in the docs: they match learnings
  about Setlist bar layout, not about embedded mode.
