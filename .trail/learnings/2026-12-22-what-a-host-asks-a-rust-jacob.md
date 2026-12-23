---
title: "What a host asks a Rust plugin while a block runs is answered beside the plugin's lock, never through it"
author: Jacob
date: 2026-12-22
branch: opus-403-rust-sdk
cost: { minutes: 3, tokens: 370740 }
id: l-89e52879
scope: repo
status: active
src: agent
touches:
  - core/clap-ext/include/oscairn-clap/voice-budget-plugin.hpp
---

## Decided
- The Rust SDK keeps a plugin behind one flag: the audio thread tries it and outputs silence when it is taken. So a main-thread call that takes the plugin during a block either waits for the block or costs the next one its audio. Item choice, value texts that depend on the instance, and preparing, selecting and discarding sounds may all come while a block runs, so the plugin gives out a shared object for them once, when it is made, and shares with its audio side by atomics or a queue.
- A sound context slot has two pins: claims (channels playing it and queued selections) and voices. Only the main thread raises claims from 0, and a voice only starts in a claimed slot, so once claims reads 0 the voice count can only fall. That is why discard needs no lock with the audio thread. The selection is pinned before it is queued.
- The voice order is a plain module over the plugin's own list of voices. It matched the C++ header bit for bit on 200,000 random cases (a throwaway comparison, not kept in the tree); compare again when either side changes.

In the code: `Beside`, `MainThread` and `contexts.rs` in `sdk/rust/oscairn-plugin/src`; `voices.rs` against `core/clap-ext/include/oscairn-clap/voice-budget-plugin.hpp`.

## Tried and ruled out
- `&mut self` methods on the plugin for the item choice, as the other extensions have: a test holds a block open while the item is chosen, and it never ends that way.
- Moving the Rust Basic Synth onto the voice module in the same change: separable, and it changes a plugin nobody asked to change.

## Watch out
- An event kind added to the SDK broke a plugin that matched every kind. The event type is now non-exhaustive, so a match needs a fallback arm. Run the plugin ports' own tests after any SDK change: they are separate cargo workspaces that the SDK's tests do not build.
- A state load replaces every sound, so the plugin must end its own voices when the restore succeeds.
