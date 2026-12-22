---
title: "A loaded plugin build is matched to the plugin store by real paths, never by comparing path text"
author: Jacob
date: 2026-12-22
branch: opus-win-plugin-check
cost: { minutes: 22, tokens: 276451 }
id: l-3a56ac0d
scope: repo
status: active
src: agent
touches:
  - core/control/CMakeLists.txt
  - core/control/rust/src/files.rs
  - core/control/rust/src/files/library.rs
  - core/control/rust/src/session/assets.rs
  - core/control/rust/src/session/packages_read.rs
  - core/control/rust/src/session/packages_uninstall.rs
  - core/control/rust/src/session/performance/load.rs
  - core/control/rust/src/session/performance/prepare.rs
  - core/control/rust/src/session/plugins.rs
  - core/control/rust/src/session/sharing.rs
---

## Decided
A plugin host names its build by its canonical path. On Windows Rust writes that with the extended-length prefix, and on any system the data folder may be reached through a link, a short name or in another case. So whether a loaded build is in the store is decided by making both paths plain and real, then comparing them part by part. The C++ and the Rust control layers each have one helper for it.

In the code: core/control/src/build_paths.h (plainPath, written, realFolder, inside) and core/control/rust/src/files.rs (plain_path, written, real_folder, build_inside). Used by plugins.list, plugins.remove, the package dependents check and oscairn-plugin-check.

## Tried and ruled out
Stripping the prefix in oscairn-plugin-check alone: the store's own check had the same fault, and there it was worse than a wrong label. plugins.remove deleted a build the open Performance was playing.

## Watch out
The fault shows on macOS and Linux too, with the data folder behind a symlink, so it can be tested without Windows. The tests' temporary folder is already canonical, which hid it. The old text comparison also ended the folder with a forward slash, which a Windows path never has there, so removing the prefix alone would not have fixed it.
