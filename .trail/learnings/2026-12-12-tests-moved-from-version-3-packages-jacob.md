---
title: "Tests moved from version 3 packages to format 4 tooling: what changes and what stays"
author: Jacob
date: 2026-12-12
branch: package-v4-no-v3
cost: { minutes: 9953, tokens: 61689920 }
id: l-e8e04644
scope: repo
status: active
src: agent
touches:
  - core/control/tests/library_package4.h
  - core/control/tests/repository.py
  - core/control/tests/archives.cpp
  - "core/control/src/performance.cpp#Session::heldListings"
---

Decided: tests make packages with the Rust oscairn-sign (CMake's ${package_sign}, now defined for every test, not only the Python block) or, in C++, through writePackage4 (core/control/tests/library_package4.h, writeLibrary4). The C++ tool stays only for `key` and `archive` (control-archives takes both tools). Left on version 3 on purpose: core/control/tests/package.cpp (the version 3 reader's own test), archives.cpp's bare-build case, tools/package-repository/test_build_index.py (build-index's version 3 path), and the release scripts and template workflows, which read the official repository that is still version 3 until it is rebuilt (RFC 0050 step 8).

Watch out: blobs are shared by hash, and a build part's listing names only its files, not its plugin. Two packages whose bundles are byte-identical (the same fixture under two plugin IDs) get the same build listing, so heldListings counts the second as held and never installs it, reporting success. Tests append bytes past the end of each fixture binary (it still loads) so each build is its own blob.

Watch out: with parts, every record is kind "package" (assertions on plugin/asset/library kinds change), a package is installed at one release at a time (side-by-side plugin versions need two packages), and library.uninstall does not consult "package" records (refuseDependents looks for kind "library"): uninstall packages with packages.uninstall. Asset parts are always written to .terms as dependencies (by design, RFC 0050 Holders). An unpacked format 4 folder has no .clap file to tamper; tamper a pack blob. miniz's add_mem writes data descriptors the Rust reader refuses, so edited packages are written as package folders. The pieces-list free space claim has no format 4 equivalent a test can forge (sizes come from the signed manifest and listings).
