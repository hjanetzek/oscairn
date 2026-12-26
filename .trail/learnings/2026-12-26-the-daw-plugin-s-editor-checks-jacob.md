---
title: "The DAW plugin's editor checks widgets with a checker that ships beside the plugin, never with the program it runs in"
author: Jacob
date: 2026-12-26
branch: opus-627-daw-widgets
cost: { minutes: 58, tokens: 228638 }
id: l-e6e58ca9
scope: repo
status: active
src: agent
touches:
  - ui/src/widgets.rs
  - hosts/plugin-clap/CMakeLists.txt
  - ui/src/embed.rs
  - tools/release-daw-plugins.sh
---

## Decided
The DAW plugin is built with widgets. Its editor's install check runs `oscairn-widget-check`, a small program built from the plugin's own crate and placed beside the plugin's binary. In a DAW the running program is the DAW, so starting "this program" with --check-widgets would start the DAW. With no checker beside the plugin (Windows for now), nothing is checked and every widget shows its fallback. A checker built from the plugin's crate has the same Slint build as the editor, so its verdicts match what the editor compiles.

## Tried and ruled out
Shipping oscairn-ui beside the plugin (considered, not tried): it is the whole desktop app, once per format.

## Watch out
A checker built with the core workspace's release profile (panic = abort) refuses every widget ("this build cannot contain a widget's fault"). CMake builds it with CARGO_PROFILE_RELEASE_PANIC=unwind, as it does the plugin; a hand-run cargo build needs that variable too.
The checker setting is process-wide and set once, by the first editor.

In the code: ui/src/embed.rs checker_beside, ui/src/widgets.rs set_checker/checker, hosts/plugin-clap/rust/src/bin/widget_check.rs, hosts/plugin-clap/CMakeLists.txt (ctest plugin-widget-check, plugin-widget-check-refused), tools/release-daw-plugins.sh.
