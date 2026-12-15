---
title: "Apps install into a versioned store; the host decides an update's trial"
author: Jacob
date: 2026-12-15
branch: apps-156
cost: { minutes: 11892, tokens: 68885879 }
id: l-cd974153
scope: repo
status: active
src: agent
touches:
  - "core/control/src/performance.cpp#Session::installParts"
  - "core/control/src/performance.cpp#Session::appFailed"
  - ui/src/apps/host.rs
  - ui/src/apps/mod.rs
---

Decided: apps install side by side as Apps/<id>@<version>/<platform>/ with installed.json written last, not into one Apps/<id>/ swapped in place, because an update must not touch the files of the version that may be running and RFC 0022 keeps the old version until the new one starts once. The newest complete version is the app (ui/src/apps/mod.rs installed); more than one means the newest is on trial. The engine cannot tell when an app has started cleanly, so the host reports it: apps.started after CLEAN_START (5 s) or an exit 0, apps.failed when it ends otherwise first; the engine then deletes versions and, on failure, rewrites the package record's app part from the kept version's installed.json (listing, name, installed), which is why that file exists. Removal while running is checked in Session through a hook the LocalServer sets (onAppRunning: a peer with that app ID still open), as onAppLetGo is; over --stdio there is no transport, so control-app-install cannot test it and the end-to-end ui test (apps_host.rs) does. Watch out: package format 4 keeps no file modes, so the installer makes only the program app.json names for this platform executable. A key trusted for plugins only is unknown for an app (judge scope apps).
