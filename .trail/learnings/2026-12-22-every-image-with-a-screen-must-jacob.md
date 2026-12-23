---
title: "Every image with a screen must build the Rust UI; X stays in the images, unused, as separate work"
author: Jacob
date: 2026-12-22
branch: opus-28-remove-juce-device
cost: { minutes: 7, tokens: 157378 }
id: l-56a71a51
scope: repo
status: active
src: agent
touches:
  - docs/kick.md
  - os/README.md
  - os/buildroot/board/common/post-build.sh
  - os/buildroot/configs/experiments/bluetooth_baseline_defconfig
  - os/buildroot/configs/experiments/bluetooth_bluealsa_defconfig
  - os/buildroot/configs/experiments/bluetooth_pipewire_defconfig
  - os/scripts/check-image-profile.py
  - os/scripts/test_image_profile.py
---

## Decided
The issue said several device images still start the JUCE UI. They no longer did: the shared session already ran only the Rust UI. The gap left was images that use that session without building the UI it starts, which would restart it forever. The image check now requires the Rust UI for any profile with a screen, so such an image fails its build.

## Tried and ruled out
Removing X.org from the images in the same change: it is separable, it also touches the FANTOM bundle, and the keymap files the Rust UI reads must keep coming from somewhere once X is gone. Not tried.

## Watch out
- The KICK, Ignite and MODX have profiles only, no image, so there is nothing to build-check for them.
- The BlueALSA and PipeWire experiment images fail the image check on Bluetooth, before and after this change: they use the QEMU profile, which declares none. Only the baseline experiment passes.
- The product test does not look in the experiments folder by itself; a separate assertion covers their display.

In the code: os/scripts/check-image-profile.py (display feature, BR2_PACKAGE_OSCAIRN_UI), os/scripts/test_image_profile.py, os/buildroot/configs/experiments/, XKB_CONFIG_ROOT=/usr/share/X11/xkb in board/common/session/usr/libexec/oscairn-session.
