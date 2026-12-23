---
title: "The Rust Session gives a switch up in steps and holds every add to the budget, as the C++ does"
author: Jacob
date: 2026-12-23
branch: opus-819-rust-budget
cost: { minutes: 138, tokens: 1130611 }
id: l-3be96d5c
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/budget.rs
  - core/control/src/budget.cpp
  - core/control/src/performance.cpp
  - core/control/rust/src/session/performance/load.rs
---

## Decided
The Rust Session now decides a switch short of memory or CPU as the C++ does: the silent plugins go first, then the least missed sounding ones fade out, then all of it. An added plugin, effect context, import or Sound past the budget is dropped again. Uncertain figures open a Performance but never add to one.
An imported part or a Sound is not remembered as opened from a file, so a later Performance does not take its plugin over or prepare sounds beside it. The C++ never did this; the Rust did, unseen, because its ring-out counters were fixed at zero. Real counters made the replay show it.
Two items of issue 819 were already done: recording memory was counted, and a sample pack torn by a stopped append is repaired.

In the code: `core/control/rust/src/session/budget.rs` (`sharing`, `give_up`), `performance/load.rs` (`open_performance`, `fade_out`), `performance/import.rs`, `sharing.rs` (`within_budget`); tests `switch_steps.rs`, `admission.rs`, `import_nodes.rs`, `shared_parts.rs`; the replay case is `load_rule.txt`.

## Tried and ruled out
Checking an imported shared part's ports against its shared plugin's: it was saved with its own sound's ports, so every such import was refused. Only a part saved alone that joins a plugin here is checked against that plugin.
Expecting a silent playing plugin to be kept while the next Performance loads its own: a playing one is taken over before a new one is loaded. The middle rule only decides which is taken first.

## Watch out
A counter or status field fixed at zero hides a difference from the C++ in the replay. Fill it in and run the replay.
A shared copy is counted cheaper only for a plugin that declares its memory.
A plugin host started earlier in a test does not see an environment variable set later.
A CPU fade steps with the service ticks, so it is a little shorter than 150 ms.
The code size of a worker is counted on Linux only, and that count has only been type-checked there.
