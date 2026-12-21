---
title: "A dotted library ID alone does not own a package's item types: model packages are dotted too"
author: Jacob
date: 2026-12-21
branch: batch-1221a
cost: { minutes: 24, tokens: 259950 }
id: l-2abbeb69
scope: repo
status: active
src: agent
touches:
  - hosts/audio/CMakeLists.txt
  - core/control/rust/src/files/library.rs
  - core/control/rust/tests/library_orphans.rs
  - core/control/src/library.cpp
  - core/control/tests/installed_types.cpp
  - core/control/rust/src/session/performance/sounds.rs
  - core/control/tests/transcripts/sounds_parts.txt
  - core/hardware/rust/Cargo.toml
  - hosts/CMakeLists.txt
  - tools/midi-monitor/rust/src/monitor.rs
---

## Decided
A Format 4 library keeps `Types/<owner>/` alive and unlocked only when it is the owner itself, the owner's `<owner>.init` part, or a dotted part whose library.json `files` declares that type's manifest (`Types/<owner>/*.json` with the installed manifest's SHA-256). The plain rule "`l.id == owner || l.id.starts_with(owner + ".")`" was asked for in a review and not applied: RFC 0052's model packages (owner decision #785, 2026-12-20) are separate packages named under the plugin's ID, such as `org.oscairn.organ.hammond`, and their items must stay read-only until the plugin's own package is installed. The prefix rule would unlock them.

## Watch out
`packages_install.rs`'s model-package case (uninstall org.oscairn.organ while org.oscairn.organ.hammond stays: type read-only) fails under the prefix rule; it is the test that pins this. A non-init part of the plugin's own package that carries no Types/ file does not keep the type alive by itself; the required part that carries it does.

In the code: core/control/rust/src/files/library.rs owner_installed, record_type_declarations; core/control/src/library.cpp Library::installedOwns, recordTypeDeclarations. Item type IDs may be up to 128 bytes, so the declaration hash does not apply the 64-byte package ID rule to them.
