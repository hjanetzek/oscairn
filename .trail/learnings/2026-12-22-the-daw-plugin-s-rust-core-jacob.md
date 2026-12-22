---
title: "The DAW plugin's Rust core and shell grow beside the C++ until the control layer flips"
author: Jacob
date: 2026-12-22
branch: opus-23-plugin-shells
cost: { minutes: 92, tokens: 817272 }
id: l-6e192cae
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/ci.yml"
  - core/CMakeLists.txt
  - core/Cargo.lock
  - core/Cargo.toml
  - docs/rfcs/0049-control-layer-in-rust.md
  - hosts/README.md
  - hosts/plugin-clap/CMakeLists.txt
  - hosts/plugin-clap/rust/Cargo.toml
  - hosts/plugin-clap/rust/src/lib.rs
  - hosts/plugin-clap/tests/clap_shell.cpp
---

## Decided
- The Rust plugin core and CLAP shell are built and tested in every native build, and OSCAIRN_CONTROL=rust ships them; the C++ ones stay the default and the reference. The Rust Session still refuses Performances the C++ opens (shared engines, a part's MIDI out, LV2), and RFC 0049 changes nothing for users before the flip.
- The Session is made, used and destroyed on the control thread, so the audio half is dropped first: the plugins' last owner is then the Session, on the thread that made them.
- The plugin is built with panics unwinding (the workspace's release profile aborts), so a panic in the engine ends one call and not the DAW.
- A process with no C++ in it had no sound asset store for its plugins: a Sampler would have been silent. The store's calls are Rust now, asked for with Session::use_own_assets.
## Tried and ruled out
- Whole-run bit comparison of the C++ and Rust plugin: the C++ does not equal itself, because a parameter plays at the control thread's next 5 ms tick. Compare up to the first parameter move, over many runs: under load both give the same few variants at the same rate.
- The static library's exports hidden with --exclude-libs on Linux: that hides clap_entry too, as it is in the library. A version script exports it alone.
## Watch out
- A test's Performance loads plugins only from the bundled folder or the store (#646): anywhere else the plugin is "missing" and silent, and the load still says Ready. Check the missing list.
- The Asset Synth fixture calls the first host its module ever had. A test that also builds its library with the fixture must load another copy of the file, or that host is freed memory.
- A sample pack torn by a stopped append is refused by the Rust store; the C++ one cuts it back.
In the code: hosts/plugin-core/rust, hosts/plugin-clap/rust, core/control/rust/src/asset_store.rs, hosts/plugin-clap/CMakeLists.txt.
