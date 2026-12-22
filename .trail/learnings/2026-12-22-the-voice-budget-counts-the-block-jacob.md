---
title: "The voice budget counts the block's cost at rest, so a slow machine left too little for the test's notes"
author: Jacob
date: 2026-12-22
branch: opus-331-811-stability
cost: { minutes: 1, tokens: 4258 }
id: l-4ee1c5b7
scope: repo
status: active
src: agent
touches:
  - core/engine/tests/voice_extension.cpp
  - docs/developer-guide.md
---

## Decided
The test measures what a block costs with no voices and adds that to the budget, so the voices' share is the same on every machine. The lane's limit is 85 % of the budget and includes the trip to the worker and back. With the old fixed 600 us, about 140 us at rest left too little for eight notes, and every attempt failed the same way, so trying three times could not help.
In the code: voice_extension.cpp, OSCAIRN_FIXTURE_BLOCK_US raises the cost at rest and reproduces it (280 us failed 12 of 12 under ThreadSanitizer).
## Tried and ruled out
Running it as it was: at this Mac's own cost at rest (8 us) it passed 12 of 12 under ThreadSanitizer. A larger fixed budget was not tried: it would only move the machine speed where the test fails.
## Watch out
CI's own cost at rest was never seen; the match is by the failure's signature. The test prints it now.
