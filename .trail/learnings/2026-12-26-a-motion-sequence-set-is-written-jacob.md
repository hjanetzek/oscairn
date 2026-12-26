---
title: "A motion sequence set is written with the format's existing nodes, controls and scenes, and the guide's examples must pass the schema"
author: Jacob
date: 2026-12-26
branch: opus-564-motion-sequences
cost: { minutes: 1, tokens: 1356 }
id: l-b5d749a6
scope: repo
status: active
src: agent
touches:
  - core/control/tests/performance.py
  - docs/performance-format.md
  - docs/performance.schema.json
---

## Decided
- A motion sequence set needs no new performance.json field, because the schema already takes everything it needs. A lane is a motion sequencer node, what it moves is a control with that lane as its `source`, the switches are controls on each lane's Switch parameter, and the other sequences are scenes. The format guide documents it the same way as the Part LFO.
- The guide's motion sequence example is checked against the schema by the Performance format test, because a writer copies the example. Otherwise a wrong example goes unnoticed, as two older ones did (#934).

## Watch out
- The schema takes only `node-N` node keys. A readable key like `part-3-lfo` fails with "does not match '^node-[0-9]{1,7}$'". The first draft of the motion example failed that way.
- On a Mac without the Python jsonschema module, the format test skips every schema check and still passes, because only Linux CI requires the module. Run it locally with jsonschema from a throwaway venv to see the checks run.
- `control-motion` saves its lanes in no part, so no test yet plays a lane inside a part's chain.

In the code: core/control/tests/performance.py (the "Motion sequences" block), docs/performance-format.md "### Motion sequences", `$defs/NodeKey` in docs/performance.schema.json.
