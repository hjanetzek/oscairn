---
title: "The Rust audio host opens a device first and tells the Session after, in a separate step"
author: Jacob
date: 2026-12-22
branch: opus-23-audio-engine-main
cost: { minutes: 40, tokens: 237446 }
id: l-78639328
scope: repo
status: active
src: agent
touches:
  - hosts/audio/rust/src/audio_host.rs
  - hosts/audio/rust/src/audio_host/callback.rs
  - hosts/audio/rust/tests/audio_host.rs
  - hosts/audio/rust/src/audio_host/devices.rs
  - hosts/audio/AudioEngine.cpp
---

## Decided
Opening a stream and telling the Session about it are two steps in the Rust audio host. A device choice made by a client arrives from inside a Session call, so the device code cannot call back into the Session there. The stream plays silence until the second step has given the Session its rate, which runs right after the client's request.

## Tried and ruled out
Checking a MIDI message's due time by when the test output receives it: the test renders faster than real time, so removing the device latency or the block offset went unseen. The due times are read from the callback's queue instead.

## Watch out
A note played once per callback, not once per block of a long callback, is still untested: nothing in the Rust Session shows a repeated note until part MIDI out is merged there.
After changing what the control thread does with the device, look at both paths that end in the second step: the tick, and work done with the Session.

In the code: Devices::open_stream and Devices::settle (hosts/audio/rust/src/audio_host/devices.rs), AudioEngine::with_session (audio_host.rs), Player::process and midi_out_of_a_long_callback_is_due_at_its_sample (audio_host/callback.rs).
