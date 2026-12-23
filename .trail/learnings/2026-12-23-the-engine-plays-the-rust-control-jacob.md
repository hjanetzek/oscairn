---
title: "The engine plays the Rust control layer on Windows too, and how to check that from a Mac"
author: Jacob
date: 2026-12-23
branch: opus-23-win-rust-engine
cost: { minutes: 1, tokens: 6495 }
id: l-a3c1b9b1
scope: repo
status: active
src: agent
touches:
  - hosts/engine/main.cpp
  - hosts/engine/RustEngine.h
  - hosts/engine/CMakeLists.txt
  - core/control/CMakeLists.txt
  - core/control/rust/src/capi.rs
---

## Decided
- Windows takes the Rust control layer by default like the other systems; only sanitizer builds keep the C++. This ends the Windows exception in the learning about the flip.
- The engine still asks its own server for the last Performance over a socket pair, handed over as the system's raw socket. Winsock's local sockets already serve every connection there, so a named pipe or TCP would have been a second transport with its own rules on who may connect.
- One function makes that request for both control layers on every system, on the transport's own socket pair. The separate POSIX and Windows copies were why the Rust branch had only the POSIX one.
- The C++ engine built beside the Rust one for comparison is left out on Windows: its only test is POSIX's, and it needs the lease, which Windows has not got.

## Tried and ruled out
- Running the socket tests under Wine as they are: Wine (10.0 and 12.0-rc2) has no local sockets and refuses them with error 10047. In a throwaway copy the socket pair was made of TCP loopback instead, which still passes a real Windows socket through the handover.
- Trusting one Wine run on Apple silicon: Rosetta itself crashes now and then with an assertion on processor state. Run it again, one test thread.

## Watch out
- The MSVC build and link were not seen when this was saved, nor real Windows local sockets: the Windows CI job is the first check of both.
- Plugin workers use local sockets too, so under Wine the engine starts only with plugins in its own process.

In the code: `reopenLast` in hosts/engine/main.cpp, `OscairnSocket` in core/control/include/oscairn/control_rust.h, `from_raw` in core/control/rust/src/sys.rs, the test `a_socket_handed_over_is_served` in core/control/rust/src/capi.rs. The cross-build: CMake with mingw-w64's posix compilers, SAMPLEPACK_RUST_TARGET=x86_64-pc-windows-gnu, OSCAIRN_POSIX_HOST=OFF, OSCAIRN_ENGINE=ON, and in the copy the .lib names, pid_t, /STACK and the audio device's and MIDI monitor's triples changed for mingw. OSCAIRN_PLUGIN_WORKER set but empty keeps plugins in the engine. (#23, #257)
