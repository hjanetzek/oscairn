---
title: "Windows sockets shared by two threads must be created overlapped, or one thread's wait stops the other"
author: Jacob
date: 2026-12-22
branch: opus-584-win-startup
cost: { minutes: 39, tokens: 183506 }
id: l-e9e7be2c
scope: repo
status: active
src: agent
touches:
  - core/control/src/local_transport.cpp
---

## Decided
The Windows control socket is created with the overlapped flag. Without it Windows runs one operation at a time on the handle, across all threads, nonblocking or not. The server's watcher waits in an endless poll on the same sockets the control thread accepts, reads and writes, so the control thread could stop. Accepted sockets inherit the attribute from the listener. This is the cause found for the engine that stopped answering in its first second on Windows (#584); it was found by reading the code and Microsoft's documentation, not by thread stacks from a stuck engine.
In the code: newSocket() in core/control/src/local_transport.cpp, WSASocketW with WSA_FLAG_OVERLAPPED; socket() sets it by itself, WSASocketW does not. The Rust worker's sockets and uds_windows already had it.

## Tried and ruled out
Session::measure, the first suspect, was not disproved: no log named the phase the loop stopped in. The one failing run with request logging answered every request of the shell's, then never answered memory.state on a new connection, which fits the socket.

## Watch out
Not yet proven on Windows: wait for 20 passing runs there before closing #584. The transport test polls each socket alone from one thread while another uses it; on macOS and Linux it can only fail with the serialization emulated.
