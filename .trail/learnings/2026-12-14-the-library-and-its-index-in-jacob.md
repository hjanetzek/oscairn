---
title: "The library and its index in Rust (RFC 0049 step 2): rusqlite beside the vendored SQLite, vectors that drive a data folder"
author: Jacob
date: 2026-12-14
branch: rust-files-library
cost: { minutes: 10775, tokens: 66090465 }
id: l-e165f2d7
scope: repo
status: active
src: agent
touches:
  - core/control/tests/files_vectors.cpp
  - core/control/rust/tests/files_vectors.rs
---

Decided: files::library::Library owns its item types (pub types), since the C++ Library constructor is what adds a data folder's declared types to the global list. The vendored core/control/third_party/sqlite stays until step 5: library.cpp still needs it, and the oscairn-control crate (rusqlite, bundled) is not linked into the engine, so the C++ cannot use the Rust copy.

The library's vectors are scenarios, not documents: op "library" whose input names files, file times, a planted index (SQL text, so both sides plant the same rows) and steps (open, query, favorite, rescan, index dump...). Watch out, each dump must not depend on readdir order, which differs between APFS and ext4 and so between the recorded file and the Linux C++ check: items sorted by path, types sorted, installed libraries given distinct folder times, and no two items with one ID in one folder (the first found wins). Fixture IDs padded as "r4"+"0..." and "r40"+"0..." collided this way and made a planted break go unseen; they end in "x" now. File times are dumped as "file" when they match the file, since std::filesystem counts from 1970 on libc++, 2174 on libstdc++ and 1601 on MSVC; library.rs's stamp follows each so an index the C++ wrote stays good, but only round trips are checked.

Watch out: an index row whose text is a blob reads as text in the C++ (sqlite3_column_text converts it before the type check), and text that is not UTF-8 is kept as bytes. The Rust refuses both rows and reads the files again; that is the listed difference, in its own case. A planted break of the staging prefix "== 99" proved nothing (prefix 0 still skipped): a break must disable the code, not move a value the code never sees.
