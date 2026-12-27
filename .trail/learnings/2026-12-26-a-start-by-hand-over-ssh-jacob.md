---
title: "A start by hand over SSH dies when the USB network adapter is pulled, so the start moves itself into a systemd scope of its own"
author: Jacob
date: 2026-12-26
branch: opus-940-usb-eth-unplug-crash
cost: { minutes: 1, tokens: 1593 }
id: l-6d5322ed
scope: repo
status: active
src: agent
touches:
  - devices/roland-fantom0/tests/fantom_start.sh
---

## Decided
The FANTOM's SSH service is a systemd unit bound to the USB network interface. Everything started from an SSH shell lives in that unit's control group, and pulling the adapter makes systemd stop the unit and kill the whole group. setsid, nohup and an ignored HUP do not leave a control group, so the engine, the UI, the keeper and the panel holder all died, and the splash on fb0 stayed on screen (#940). oscairn-fantom-start now runs itself again with `systemd-run --scope` when it finds itself in any unit except the boot's own two (weston-term, oscairn-takeover). Those two are kept because there Oscairn is meant to end with the unit, and the boot supervisor relies on that.

## Watch out
A test runner on Linux CI lives in a service unit of its own, so fantom_start.sh points the script at a cgroup stand-in file (OSCAIRN_CGROUP). Without it, the real start tests would call the real systemd-run as non-root and fail.
The power button hanging afterwards is inferred, not measured: with mi078 stopped and Oscairn killed, nothing of ours or Roland's answers it.

In the code: devices/roland-fantom0/bundle/oscairn-fantom-start (step 0), devices/roland-fantom0/tests/fantom_start.sh; the unit's `oscairn-ssh@.service` has `BindsTo=sys-subsystem-net-devices-%i.device`; systemd 239 there runs `systemd-run --scope --collect` and passes the exit status through.
