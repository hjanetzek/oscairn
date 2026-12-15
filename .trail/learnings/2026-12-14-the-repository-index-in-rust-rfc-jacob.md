---
title: "The repository index in Rust (RFC 0049 step 2): scenarios that build a signed repository on both sides"
author: Jacob
date: 2026-12-14
branch: rust-files-repository
cost: { minutes: 28, tokens: 15081 }
id: l-c699be4b
scope: repo
status: active
src: agent
touches:
  - core/control/tests/files_vectors.cpp
  - core/control/rust/tests/files_vectors.rs
---

files::repository ports repository.cpp function by function: Folder and Web sources (the host's Transport is a global Arc<dyn Fn> as the C++'s std::function), revocations, pieces, older (assets::older), gunzip over miniz_oxide's core decompress with the same 32 KiB ring and flags as tinfl, and open with the kept index and deltas. A delta's records are written by sheredom's json_write_minified (only " \\ \\b \\f \\n \\r \\t escaped, other control bytes raw) and kept as C strings, so write_minified mirrors that and record_text cuts at the first NUL.

The vectors are scenarios (ops repository and web): one JSON naming the root, index, revocation list, delta, kept index, keys and web answers, with placeholders ($ROOTKEY, $INDEX_SHA, "$INDEX_SIZE" as a number, $PLATFORM...) filled after the parts are written, so a mutation of any value is re-signed and re-hashed and reaches the check it aims at. Watch out: anything the recorder does must be done the same by the Rust test, or the differences are the recorder's: the C++ helper wrote values as C strings (cut at NUL), parsed scenarios without the preflight, and kept the last web log for folder cases. Outputs must not depend on the runner: this build's platform is written $PLATFORM and the seed's second platform is $OTHERPLATFORM, one this runner is not, since a literal windows-x86_64 would be counted twice on a Windows runner.
