---
title: "The shared profile and session setup port sits in the core workspace and shares the audio host's profile reader"
author: Jacob
date: 2026-12-22
branch: opus-23-hosts-common
cost: { minutes: 84, tokens: 538366 }
id: l-30d55655
scope: repo
status: active
src: agent
touches:
  - hosts/common/rust/src/profile.rs
  - hosts/common/rust/src/session_setup.rs
  - core/Cargo.toml
  - hosts/common/Profile.cpp
  - hosts/common/Profile.h
  - hosts/common/SessionSetup.cpp
---

## Decided
The Rust port of hosts/common sets up the real Session, so it needs the control layer's crates. It is a member of the core
Cargo workspace, so the device build's crate list, made from that workspace's lock, does not change. The controls and ports of
a profile are read by the audio host's reader, which already matched them, so there is one reader and not two.

## Tried and ruled out
A crate with its own lock: a second list of crates.io crates to vendor for the device.

## Watch out
The profile tests compare against the untouched C++, built against a small stand-in for the control header that prints each
call. When the C++ goes, these tests go or need recorded answers.
The test over every changed field found a check the audio host's reader lacked (a control's `sensing`): compare outcomes on
mutated files, not only on the built-in profiles.
Each limit needs a case exactly one past it: three planted breaks passed until those were added.

In the code: hosts/common/rust/tests/profile_differential.rs, tests/shim/oscairn/control.h, core/Cargo.toml.
