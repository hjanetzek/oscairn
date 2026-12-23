---
title: "Plugin widgets compile alike in every process: the host sets what Slint's compiler would read from the environment"
author: Jacob
date: 2026-12-22
branch: opus-627-rfc51-step7
cost: { minutes: 1, tokens: 0 }
id: l-ef0446f9
scope: repo
status: active
src: agent
touches:
  - ui/src/widgets.rs
  - ui/src/tests/widget_windows.rs
---

## Decided
- The host sets the widget compiler's style, scale factor, experimental syntax, inlining and resource embedding itself, because in a DAW the environment is the DAW's and the compiler takes its defaults from it.
- One widget runtime serves every window of the process, with waiting widgets and themes kept per window, because otherwise a page opened in one window dropped the widgets another waited for.

## Watch out
- Resource embedding must stay off, because with it on Slint's compiler reads images itself from any folder, without the host's loader, and the audit no longer sees their paths. A new Slint version may add environment variables: read CompilerConfiguration::new at each upgrade.
- An invalid SLINT_EMBED_RESOURCES value makes Slint panic; the runtime catches it and the widget shows its fallback.
- The install check runs the current program. In a DAW that is the DAW, so the embedded editor must name oscairn-ui.

In the code: ui/src/widgets.rs compiler(), same_window(), page_opened(); ui/src/tests/widget_windows.rs (issue 627).
