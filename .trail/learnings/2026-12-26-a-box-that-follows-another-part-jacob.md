---
title: "A box that follows another part or the A/D input is a control of the Performance, and a file is now held to that"
author: Jacob
date: 2026-12-26
branch: opus-16-env-follower
cost: { minutes: 72, tokens: 186313 }
id: l-d2dc6048
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/performance/load.rs
  - core/control/rust/tests/control_source.rs
  - docs/performance-format.md
---

## Decided
Converted envelope-follower boxes need no new field. The follower plugin goes in the followed part's chain. The A/D input's follower goes in a part whose input is audio from the graph input. A box on the followed part itself is that part's control. A box on any other part is a Performance control (part 0), because a part's control takes only its own part's plugins as its source. The Master's follower is not built.

## Watch out
Before this, only the `controls.source` edit refused a part's control driven by another part's plugin. A loaded file was not checked, so such a file read without complaint and then could not be edited back. Load now refuses it with the same message. Load also has no check that a part's control's parameter targets are inside the part; that was left as it was.
The follower sits before the part's fader. The converter adds the fader's dB to Gain, so a fader moved live is not followed.

In the code: read_sections in core/control/rust/src/session/performance/load.rs (part_nodes check on mc.source_node), a_follower_hears_the_audio_input and only_a_performance_control_follows_another_part in core/control/rust/tests/control_source.rs, docs/performance-format.md "Envelope followers".
