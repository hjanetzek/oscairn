---
title: "Files in Rust (RFC 0049 step 2): readers in oscairn-control, checked by recorded vectors"
author: Jacob
date: 2026-12-14
branch: rust-files-signing
cost: { minutes: 9899, tokens: 64797284 }
id: l-676fc7ac
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/files/info.rs
  - core/control/rust/src/files/setlist.rs
  - core/control/rust/src/files/item_types.rs
  - core/control/rust/src/files/signing.rs
  - core/control/tests/files_vectors.cpp
  - core/control/rust/tests/files_vectors.rs
---

Decided: the step 2 file readers live in core/control/rust/src/files/ (the oscairn-control crate), not core/package/rust. They must read JSON exactly as sheredom does: the first of two keys wins, and number text is kept. Only control's json.rs does that; the package crate's serde reader refuses a key given twice. The engine crate (where rust_package_call lives) cannot depend on control, so these readers have no C seam. The C++ Session keeps its own readers until step 5, and the Rust Session calls these directly. Signing's crypto stays in oscairn_package::signing; control re-exports it.

The differential is a recorded vector file, not a live seam. core/control/tests/files_vectors.cpp writes core/control/tests/vectors/files.txt (--record), and ctest control-files-vectors checks the C++ still gives it. rust/tests/files_vectors.rs replays it. Mutated cases are stored as seed, target and change, not text, and both sides make them with the same JSON writer. Storing the text whole made the file 1.9 MB; this way it is about 0.7 MB.

Watch out: the C++ error text reaches callers through what(), a C string, so a message holding a NUL from the input ends there. The Rust keeps the whole message; the vector test cuts it at the NUL. Monocypher's crypto_ed25519_check accepts a small-order key (the identity point) for any message; ed25519-dalek's verify_strict refuses it. That is a listed difference. In version 1 setlists, setlistFromVersion1 cuts names at byte 256 and can split a character; the Rust cuts at a whole character (also listed). Writing test docs through a Python heredoc ate the backslashes in the C++ raw strings.
