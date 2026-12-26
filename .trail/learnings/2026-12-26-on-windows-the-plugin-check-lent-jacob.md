---
title: "On Windows the plugin check lent its plugins no sample store, so a Sampler state was refused with no reason given"
author: Jacob
date: 2026-12-26
branch: opus-938-win-plugin-check
cost: { minutes: 11, tokens: 162609 }
id: l-4d6455ff
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/bin/oscairn-plugin-check.rs
  - core/control/rust/tests/plugin_check.rs
---

## Decided
The plugin check gives its session the data folder's own asset store on every platform, as the engine and the DAW plugin already did. It had been gated to Unix, so on Windows the Sampler found no oscairn.assets, could not build its Init sound and refused the state.

## Tried and ruled out
Looking for path faults first: the extended-length Windows prefix from canonicalize on the check's temporary folder, slashes joined to it, MAX_PATH and file locks. None of them was the cause. The Sampler resolves waveforms and opens packs with plain File::open, which takes the prefix.

## Watch out
"Plugin rejected state" with no reason means the plugin logged nothing. The Sampler drops the reason when a sound fails to build, so a missing asset store looks the same as a bad state. The plugin check's content test (tests/plugin_check.rs) is Unix-only, and the sample fixture is built only for a POSIX host, so Windows CI never runs it. It catches this fault on the Mac only when the call is taken out.

In the code: new_session in core/control/rust/src/bin/oscairn-plugin-check.rs calls Session::use_own_assets; content_makes_the_sample_fixture_play in core/control/rust/tests/plugin_check.rs.
