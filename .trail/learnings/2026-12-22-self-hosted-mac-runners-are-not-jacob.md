---
title: "Self-hosted Mac runners are not throwaway machines: built trees do not move between them, and they share one home folder"
author: Jacob
date: 2026-12-22
branch: opus-ci-macos-runner
cost: { minutes: 7, tokens: 147500 }
id: l-980b1fb8
scope: repo
status: active
src: agent
touches:
  - ".github/actions/tree-handoff/action.yml"
  - ".github/workflows/ci.yml"
---

## Decided
The macOS jobs choose their runner once per run, so the build and its test shards stay on the same kind of machine. A shard that gets a tree built at another workspace path drops it and builds its own, because the tree holds absolute paths: used as it is, its tests would point into the other runner's workspace, which may be empty or hold another run's build.

In the code: choose-macos-runner in .github/workflows/ci.yml; built-in.txt and the output moved in .github/actions/tree-handoff/action.yml.

## Tried and ruled out
Trusting only the event's fork flag to keep outside code off the self-hosted runners: a pull request whose fork was deleted has no head repository, so the flag is empty. The head repository's name is compared with this one instead.

## Watch out
- Runners on one machine share the home folder. Two jobs installing the same Rust release at once failed one of them (rustup: could not rename the downloaded file). Install the pinned release and the Homebrew tools on the machine beforehand.
- A cleanup hook that deletes shared temporary folders after a job also deletes those of a test still running on the other runner. Oscairn's tests use /tmp/oscairn-*.
- The recorded Darwin-arm64 worker vectors came from macos-15 runners and may not hold on another macOS release. When this was written, no Oscairn job had yet run on the self-hosted machine.
