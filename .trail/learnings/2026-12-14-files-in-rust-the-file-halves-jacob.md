---
title: "Files in Rust: the file halves of packages, preinstall and versions, through FileHalves.h"
author: Jacob
date: 2026-12-14
branch: rust-files-packages
cost: { minutes: 379, tokens: 1498477 }
id: l-67d56a21
scope: repo
status: active
src: agent
touches:
  - core/control/tests/files_vectors.cpp
  - core/package/rust/src/bin/oscairn-sign.rs
---

Decided: the file halves of packages.cpp, preinstall.cpp and versions.cpp were in anonymous namespaces, so the files vectors could not call them. They now live in namespace oscairn::files, declared in core/control/src/FileHalves.h, and each .cpp has 'using namespace files' so the Session code calls them unchanged. Session::repositories() became files::listed(shipped, hideOfficial), so the naming of repositories can be compared alone. Helpers such as str() stay anonymous: packages.cpp and preinstall.cpp each define one, and two external ones would break the one-definition rule.

The vector ops set OSCAIRN_DATA_HOME to <scratch>/Data for the case, because these functions find their files through dataHome(), and set it back afterwards. tree() prints files over 4 KiB by size only. Inlining two 4 MiB test files made files.txt 24 MB. Big inputs use a case's pad instead.

Watch out: versions.cpp's insideData uses std::filesystem's weakly_canonical and lexically_relative, and Rust has neither. versions.rs ports both by their standard algorithms, with '.' kept as an element; Rust's Path::components drops it. A journal path such as 'a/./b' must still be refused. In C++, MovesLock also holds an in-process mutex, so a second MovesLock on the same thread deadlocks. To test the lock being taken, hold the file with a separate flock or File::try_lock instead. oscairn-sign's 'key' is POSIX-only in the Rust tool: the package crate forbids unsafe code, so it cannot set a Windows DACL. Keys on Windows still come from the C++ tool.
