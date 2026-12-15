---
title: "Batch #643 CI: four test causes, none in the product"
author: Jacob
date: 2026-12-14
branch: fix-643-ci
cost: { minutes: 30, tokens: 14288 }
id: l-2c027fd9
scope: repo
status: active
src: agent
touches:
  - core/control/tests/package_parts.py
  - docs/library-archive.md
  - docs/package.schema.json
  - docs/rfcs/0006-packages-and-portability.md
  - core/package/rust/src/bin/oscairn-sign.rs
  - core/package/rust/src/manifest.rs
  - core/package/rust/src/signing.rs
  - core/package/rust/src/tests.rs
  - docs/rfcs/0022-apps-and-requests.md
  - ui/src/apps/mod.rs
---

## Found
control-local-stream 'the trusted client's control is answered during the flood': a library.save from the flood running past takeover (25 ms, local_socket.cpp) on a slow runner makes the helper answer the host's params.set with -32009 busy (it did not run); reproduced in Linux by a 40 ms sleep in 1 of 8 saves. Not the apps.connect connection number.
ui-rust the_child_and_its_workers_are_killed_with_the_harness (Linux): apps_host.rs reap_orphans sets PR_SET_CHILD_SUBREAPER on the whole test process, so the killed worker became our unreaped zombie and kill(p, 0) still said alive; reproduced in Docker with --test-threads=1.
Windows every_process_is_started_through_spawn: CRLF checkout, so main.rs did not contain the "#[cfg(test)]\nmod tests;" text.
macOS: Python keeps a freed 120 MB block in its footprint after del (here), so the memory test's spike was never let go; the CI runner's failure (no report in 15 s) was not reproduced.
## Decided
The flood test asks again on -32009 like the UI's client (patiently), inside the same 200 ms bound. The harness's alive check reaps with waitpid WNOHANG first, as gone() does. The spike runs in a child process of the app's group that ends.
