---
title: "Rust Session: performance.save writes scenes, controls, mappings and the master; assets and their libraries (#667 items 7, 8)"
author: Jacob
date: 2026-12-14
branch: rust-session-saves
cost: { minutes: 11020, tokens: 67433687 }
id: l-2194d95a
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/performance.rs
  - core/engine/tests/sample_fixture.cpp
  - core/control/CMakeLists.txt
---

Decided: the asset libraries a save names are read from the data folder's assets/libraries.tsv as Store::load reads it (a line is id, fingerprint, path, name split at the first three tabs; a line with an empty name is skipped; a later line for an ID replaces an earlier one). Transcripts register one with a host line, '! asset-library ID FINGERPRINT NAME', in both replay drivers, because assets.register is not ported to the Rust. The sample fixture names a library from OSCAIRN_SAMPLE_FIXTURE_LIBRARY. Transcripts that need fixtures built only with OSCAIRN_POSIX_HOST go in tests/transcripts/posix/, which control-replay's folder scan skips; CMake adds them and the sample fixture only on POSIX hosts. Watch out: (1) the C++ graph wraps an instrument with no audio input, note inputs and no note outputs in a PreparedInstrument pool, which saves nodes/node-N/0/... and a pool snapshot. The Rust graph has no pools, so such a node saves differently: performance_save_assets.txt gives the sample fixture an audio input (OSCAIRN_SAMPLE_FIXTURE_INPUT) to stay off that path. (2) writeDocument's filters for a removed plugin (control targets, scene values, wire mixes, untouched entries) cannot be reached from a transcript: graph.remove prunes those entries in both layers first, and the Rust has no leaving nodes. Planted breaks in those four filters passed.
