---
title: "Windows scan helper confines itself in a Job Object; its launcher does nothing; stdin is peeked, never read"
author: Jacob
date: 2026-12-22
branch: opus-169-win-packages-ci
cost: { minutes: 39, tokens: 427954 }
id: l-fe07e21a
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/ci.yml"
  - core/CMakeLists.txt
  - core/clap-host/rust/src/host.rs
  - core/clap-host/rust/src/window.rs
  - core/clap-host/tests/Fixture.cpp
  - core/clap-host/tests/HostTests.cpp
  - docs/rfcs/0041-windows-desktop.md
  - CMakeLists.txt
  - core/clap-host/rust/src/bindings.rs
  - core/clap-host/rust/src/discovery.rs
---

## Decided
On Windows the scan helper puts itself in a kill-on-close Job Object with a memory limit before it loads any plugin, and holds the only handle. Killing the helper then ends whatever a plugin started. The launchers (the engine's and the UI's) need no job code, and there is no window between the spawn and the job in which plugin code could run.
A plugin window on Windows is per-monitor DPI aware and sized in physical pixels, as CLAP's gui.h says for win32 (RFC 0041 first said logical).

## Tried and ruled out
A job made by the launcher: it needs the child started suspended, and Rust's std gives no thread handle to resume it by.
Watching the parent with a blocking read on stdin, as on POSIX: while a read waits on a synchronous pipe, GetFileType on that handle waits too, and a C runtime calls it for stdin as a DLL loads, so a scan could hang. The pipe is peeked every 100 ms instead.

## Watch out
Wine does not enforce a job's memory limit (a plain C program shows it) and has no AF_UNIX sockets, so the memory checks and the plugin worker can only be tested on real Windows. Without a display Wine makes no window: set its Graphics driver to null and restart wineserver.
The helper's stdout must be binary, or the scan's bytes get a CR.
A sent WM_DPICHANGED does not change the window's own DPI: size the frame by GetDpiForWindow, not by the message.

In the code: core/clap-host/rust/src/isolated.rs (confine, watch_parent_pipe), core/clap-host/rust/src/window.rs, core/plugin-host/src/scan.cpp; tests kick-clap-host, control-extractors.
