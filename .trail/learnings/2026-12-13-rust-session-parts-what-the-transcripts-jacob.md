---
title: "Rust Session parts: what the transcripts cannot see, and the regex choice (#23)"
author: Jacob
date: 2026-12-13
branch: rust-session-parts-move
cost: { minutes: 10109, tokens: 65333080 }
id: l-7ff1e83f
scope: repo
status: active
src: agent
touches:
  - core/control/rust/src/session/parts.rs
  - core/control/rust/tests/parts_live_gains.rs
---

Decided: parts were ported straight from parts.cpp (removeFromPart, movePartNode, buildPart for plain chains, assignSlots, compileWires) into core/control/rust/src/session/parts.rs, a child module of session.rs so it reaches the Session's private fields. DeviceRule's regex uses the regex crate in bytes mode with Unicode off and ASCII case folding, the nearest to std::regex(ECMAScript|icase) on a std::string; backreferences and lookarounds are refused there and the crate's inline flags accepted, which device-name patterns never need. Watch out: graph.get prints audio routes without their live slots, so a transcript passes even when a part's fader or pan slot is missing or wrong (a planted 'no pan slots' break replayed equal); parts_live_gains.rs reads Graph::audio_routes' live field for that. Watch out: a planted-break loop that restores with git checkout discards uncommitted work, so commit before planting. parts.insert's arguments are read in an order the C++ leaves to the compiler (clang and GCC differ), so a transcript call must never have two bad arguments.
