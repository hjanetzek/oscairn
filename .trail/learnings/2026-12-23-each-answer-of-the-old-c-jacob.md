---
title: "Each answer of the old C++ is recorded per question, with what belongs to one computer taken out"
author: Jacob
date: 2026-12-23
branch: opus-23-cpp-vectors-record
cost: { minutes: 1, tokens: 44153 }
id: l-16bc03af
scope: repo
status: active
src: agent
touches:
  - core/test-support/recorded.rs
  - core/control/tests/replay.py
  - core/control/tests/envelope_fuzz.py
---

## Decided
The tests that compare Rust with the C++ now replay recorded C++ answers, so they keep comparing every value after the C++ is deleted. While the C++ exists it can still be asked, and must then equal the record, so a record cannot drift unnoticed.
Each question keeps its own answer rather than one digest for the whole test, because a digest says only that something changed, not which question or value.
In the code: core/test-support/recorded.rs, files in each crate's tests/recorded, core/control/tests/vectors/answers.txt; OSCAIRN_ORACLE=live asks the C++, OSCAIRN_ORACLE=record rewrites.
## Tried and ruled out
One record from one computer: it failed on the next one. Core count, memory, folders and platform names got in, so tests now mark or mask them. In the control answers a value that differs by machine is struck out, and an error text that differs keeps both forms; striking out more would have weakened the test.
One record for JSON numbers: arm64 and x86_64 turn a number too big for an int into different ints, so there is one record per architecture.
Letting Windows replay the same records: nothing was recorded there, so Windows still asks the C++ and needs its own records before the C++ goes.
## Watch out
Search a new record for home folders and names before committing it, in hex too: one had the private path of the checkout in it. Fuzz messages may hold a carriage return, so split the record on newlines only.
