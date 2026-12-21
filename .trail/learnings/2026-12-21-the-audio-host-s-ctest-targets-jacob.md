---
title: "The audio host's CTest targets only exist when the engine build option is on"
author: Jacob
date: 2026-12-21
branch: batch-1221a
cost: { minutes: 7, tokens: 18920 }
id: l-c702fceb
scope: repo
status: active
src: agent
touches:
  - hosts/audio/CMakeLists.txt
---

## Watch out
A default macOS Release configure (as CI's main job does) builds no hosts/audio C++ targets, so "ctest -R engine-..." quietly matches nothing and a batch can look green while an audio host header is broken. Configure with the engine option on before running the audio host tests. In batch-1221a this is how a missing include path showed up: a header made public by one branch could not be found by a test target.

In the code: cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DOSCAIRN_ENGINE=ON; tests audio-rust, engine-audio-devices*, engine-controller-*, engine-callback-allocation, engine-preinstalled-folder, midi-monitor. hosts/audio/CMakeLists.txt (oscairn_audio_host include of hosts/audio-device/include is PUBLIC because CpalBackend.h includes oscairn_audio_device.h).
