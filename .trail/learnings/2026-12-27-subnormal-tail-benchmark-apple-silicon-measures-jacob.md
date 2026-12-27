---
title: "Subnormal tail benchmark: Apple Silicon measures 1.0x, confirming ARM handles them at full speed"
author: Jacob
date: 2026-12-27
branch: opus-852-denormals
cost: { minutes: 8, tokens: 88362 }
id: l-d263ae00
scope: repo
status: active
src: agent
touches:
  - core/engine/rust/src/flush.rs
  - core/engine/rust/src/bench/measure.rs
  - core/engine/rust/src/bench/rest.rs
  - core/control/rust/tests/graph_audio_routing.rs
  - core/control/rust/tests/worker_host.rs
  - core/engine/rust/src/lib.rs
  - core/engine/rust/src/bench.rs
---

## Decided
A reproducible benchmark in flush.rs measures one-pole, biquad (f32 and f64), comb and gain tail workloads with and without FTZ/DAZ. On Apple M5 all ratios are within noise of 1.0x (2.9–4.5 ns/sample either way, release build). ARM's hardware processes subnormals at full speed, consistent with the FANTOM Cortex-A53 measurement.

The benchmark lives as tests in core/engine/rust/src/flush.rs: `sets_and_restores` and `subnormals_become_zero_under_flush` verify the RAII guard, and `subnormal_tail_cost` prints the timing table (run with --nocapture). All work on both aarch64 (FPCR.FZ) and x86-64 (MXCSR FTZ+DAZ).

In the code: core/engine/rust/src/flush.rs tests module.

## Tried and ruled out
Measuring on x86-64 from Apple Silicon: Rosetta's emulation says nothing about real Intel timing. The published figure (arXiv 1506.03997) of ~100x overhead on Sandy Bridge through Haswell is cited instead.

## Watch out
The benchmark uses `black_box` to prevent optimization but runs in-process (not on a real audio thread). The existing plugin-loading tests in graph_audio_routing.rs and worker_host.rs cover the production paths.
