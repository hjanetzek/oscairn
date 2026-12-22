---
title: "One package signing tool, in Rust, and the CLAP scanner and benchmark in Rust: what the ports needed"
author: Jacob
date: 2026-12-22
branch: opus-23-tools
cost: { minutes: 1, tokens: 2941 }
id: l-b3f94fd4
scope: repo
status: active
replaces: l-e35a618b
src: agent
---

## Decided

There is one oscairn-sign, the Rust one, and it takes package format 4 only; the C++ tool and the repository builder's version 3 path are deleted. The official repository's index is already version 2, so nothing published needed the old path. The plugin scanner and the benchmark are Rust programs that call the Rust CLAP host directly.

The Windows code for a key file only its owner can read lives in a crate of its own, because the package crate forbids unsafe code and the control crate depends on the package crate.

In the code: core/private-file/rust; tools/clap-host/rust; the CMake target is oscairn_package_sign, the binary build/package-cargo/release/oscairn-sign.

Still true: verify prints exactly one `part` or `absent-part` line per manifest part, and the builder requires each. Ready-made archives are written to a real file, never a pipe, since the reader refuses zip data descriptors.

## Tried and ruled out

- Making keys in tests by writing the file: on Windows it inherits access for Administrators, and the tool now refuses a key others can read. Tests run `oscairn-sign key`; one that needs a fixed seed overwrites that file, which keeps its access list.
- Running the Rust benchmark tests on many threads under ThreadSanitizer: the standard library is not instrumented, so the test harness's own channel reports races. One thread alone still reported it; it needs the suppression too.

## Watch out

- A Rust program that loads sanitized plugins must link the sanitizer's runtime. rustc passes -nodefaultlibs, which drops it on macOS; -Cdefault-linker-libraries=yes brings it back.
- The macOS ThreadSanitizer run passed where Linux failed: check on Linux.
- KICK_CLAP_SANITIZE=ON alone does not work on macOS: the C++ test programs that load the fixtures are not linked with the runtime either.
- The old benchmark took one byte from snapshot_bytes when any state save failed; the Rust one does not.
