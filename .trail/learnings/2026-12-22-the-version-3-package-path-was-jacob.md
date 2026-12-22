---
title: "The version 3 package path was kept only until the official repository was rebuilt, and it now is"
author: Jacob
date: 2026-12-22
branch: opus-799-sweep
cost: { minutes: 30, tokens: 317600 }
id: l-a8927667
scope: repo
status: active
src: agent
touches:
  - core/control/include/oscairn/control_rust.h
  - core/control/rust/src/capi.rs
  - core/control/rust/src/session/audition.rs
  - core/control/rust/src/session/budget.rs
  - core/lv2-host/rust/src/clap.rs
  - core/engine/include/oscairn/graph.h
  - core/engine/include/oscairn/sound_context.h
  - core/engine/rust/src/bindings.rs
  - core/engine/rust/src/lib.rs
  - core/engine/src/engine_core.h
---

## Decided
The version 3 package path still works in the C++ control layer: a version 3 archive installs from a file, and a version 1 repository index installs from pieces. The Rust control layer refuses both. The 2026-12-12 learning kept it on purpose until the official repository was rebuilt. On 2026-12-22 every published package was format 4, so that reason is gone. It was not removed in the #799 sweep, because removing it stops old files from installing, and that is the owner's call.

Keep the older extension drafts that published packages still ask for. Search the published binaries, not only plugin sources: old releases stay installable.

## Watch out
readPackage is not dead as a whole. It is also the version 3 view of a format 4 package, which plugin check and the tests read. installUnpacked is shared too: format 4 parts install through it.

Clippy over the whole core workspace fails on the vendored clap-sys crate, before any change. CI names the packages instead.

In the code: package.cpp readPackage and writePackage, packages.cpp restore and visit, repository.cpp pieces, RFC 0050 "The version 3 reader and writers are removed".
