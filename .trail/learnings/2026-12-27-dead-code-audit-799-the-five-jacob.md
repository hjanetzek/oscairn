---
title: "Dead code audit #799: the five areas are already clean"
author: Jacob
date: 2026-12-27
branch: opus-799-dead-code-audit
cost: { minutes: 1, tokens: 1030 }
id: l-0e530d6f
scope: repo
status: active
src: agent
---

## Decided
The five areas of dead code listed in #799 are already clean. The C++ control layer (format 3 paths, staging extern "C" shims) was fully removed with the Rust port (#23). The oscairn.sample placeholder was removed in #798. CLAP extension draft backward-compat IDs are intentional ABI compatibility for published plugins. No dead RPC methods, config flags, or demo scaffolding was found.

## Tried and ruled out
- Full pub-narrowing scan: expensive and unnecessary here, since the specific areas called out in the issue are all already resolved. The earlier learning on the technique still stands for future work.
- Removing graph.audio-routing and sounds.presets from the HELLO capabilities string: these are capability flags the UI checks, not callable methods. Removing them changes the protocol handshake.
- Removing the CLAP extension draft backward-compat IDs: published plugin binaries still request older drafts.

## Watch out
- The grid.rs VSlider variant is planned for RFC 0042 draft 6; it carries an allow(dead_code) comment explaining why. Not an audit finding.
- The core/control/src/ C++ directory is gone, so any reference to format 3 C++ code paths in earlier learnings is now historical.
