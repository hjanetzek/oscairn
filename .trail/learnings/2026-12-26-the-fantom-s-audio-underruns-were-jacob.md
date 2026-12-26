---
title: "The FANTOM's audio underruns were the capture thread at normal priority, not the Performance switch"
author: Jacob
date: 2026-12-26
branch: opus-937-rapid-switch-xruns
cost: { minutes: 32, tokens: 194005 }
id: l-58ea9511
scope: repo
status: active
src: agent
touches:
  - hosts/audio-device/src/host.rs
  - hosts/audio-device/src/lib.rs
  - hosts/audio/rust/src/audio_host/callback.rs
  - hosts/audio/rust/src/audio_host/usb.rs
  - hosts/audio/rust/src/cpal_backend.rs
  - hosts/audio/rust/src/null_backend.rs
  - hosts/audio/rust/tests/cpal_live.rs
---

## Decided
- session.status's audioUnderruns is the ALSA xrun count of both the output and the input stream, not the workers' late or silent blocks. On the FANTOM-07 (bundle d185d534) it rose with no switch at all: idle on "# Empty" 2 to 6 in 48 s, holding Space Song 2 and playing chords 176 in 49 s, about the same rate as switching every 1.6 s (12 a switch). So issue 937 is not the cost of switching.
- cpal's capture thread (cpal_alsa_in) ran SCHED_OTHER with tens of thousands of involuntary switches, while the output thread ran at FIFO 80; the capture buffer is only two periods (5.3 ms). The capture stream had been restarted long after playback, which is the overrun recovery. Each input stream now calls a hook once on its own thread that raises it to the engine's audio priority, the main stream's through the sink, USB audio's input the same way.

## Tried and ruled out
- Looking for the loss in the open: open.lost was 0 on most switches and the audio callback's longest block stayed under the 2.67 ms period, with lateness mostly under 0.5 ms, while xruns still came.

## Watch out
- The unit rebooted into Roland's firmware before the fixed bundle (a2a57bda) could be installed, so the drop in underruns is not yet measured on the device. Run the per-switch probe and the no-switch baseline again on the new bundle.
- The counter does not say which stream overran. If underruns remain once the input is real-time, they are the output's.

In the code: hosts/audio-device/src/host.rs (Join, build_input, open, open_input), hosts/audio/rust/src/null_backend.rs (AudioSink::input_thread), hosts/audio/rust/src/audio_host/callback.rs (Player::input_thread), hosts/audio/rust/src/audio_host/usb.rs (realtime), hosts/audio/rust/tests/cpal_live.rs.
