---
title: "The Library's list stays refused while the last Performance reopens at start; the screen shows Loading and asks again"
author: Jacob
date: 2026-12-26
branch: opus-943-library-loading
cost: { minutes: 4, tokens: 104031 }
id: l-8b5b6846
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/local_socket.rs
  - core/control/rust/src/session/library.rs
  - ui/src/library/mod.rs
  - ui/src/tests/library_list.rs
---

## Decided
While startup's performance.reopen runs, library.query is still refused as busy. It is not added to the requests the engine answers during a load. The Library screen shows a calm "Loading…" row until its first list is answered, and asks again every 500 ms while refused (#944).

## Tried and ruled out
Serving library.query during the load: it needs the whole Session mutably. It may rescan the library and open its index for the first time, it prunes the saved-items cache, and it judges missing/unfit items against hosts and a memory budget the load is still building, so its flags could be wrong mid-load. The helper thread that answers during a load also carries notes.send and notes.panic, and a slow query would delay notes. And the window only covers the plugin-load stretches, so the query would still be refused outside them.

## Watch out
Outside the picker, "Loading" means nothing answered since the list was opened, not "no items". With "no items" it would flash on every search keystroke that matches nothing.
Cold-boot timing of the first library.query on the device was not measured.

In the code: DURING_LOAD and load_window in core/control/rust/src/local_socket.rs; Session::library_query in core/control/rust/src/session/library.rs; Screen::reply, row_count and view_line in ui/src/library/mod.rs; test the_list_loads_calmly_until_the_first_answer in ui/src/tests/library_list.rs.
