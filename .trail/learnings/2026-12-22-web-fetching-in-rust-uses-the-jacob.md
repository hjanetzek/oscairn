---
title: "Web fetching in Rust uses the system's HTTPS through hand-written bindings, with no new crates"
author: Jacob
date: 2026-12-22
branch: opus-23-web-transport
cost: { minutes: 18, tokens: 215929 }
id: l-df3459d4
scope: repo
status: active
src: agent
touches:
  - hosts/audio/rust/src/web_transport.rs
  - hosts/audio/rust/src/web_transport/curl.rs
  - hosts/audio/rust/src/web_transport/tests.rs
  - hosts/audio/rust/src/lib.rs
  - hosts/audio/rust/src/web_transport/mac.rs
  - hosts/audio/web_transport_oracle.cpp
---

## Decided
The Rust web transport calls libcurl (Linux) and an ephemeral NSURLSession (macOS) directly, with no crates: the crate's tests build offline, and the MIDI monitor, which device builds compile from vendored crates, depends on it too. It does not depend on the Rust control layer either, which would bring SQLite and the rest into both locks. Its transport has the same standard-library type as the control layer's, so a host with both crates joins them in one line.

Where the C++ differs by platform, the port keeps the difference: after five redirects, or when a transfer breaks after its headers, Linux gives an error and macOS a status.

## Tried and ruled out
- libcurl on macOS too: less code, but it would leave the system session the C++ uses there for HTTPS.
- Setting libcurl's redirect protocols as well as its protocols: no test could tell it was there, because the protocols option already bounds redirects.

## Watch out
- NSURLSession follows a redirect to a data: address by itself (seen with the check removed), so the delegate refuses anything but http and https. It refuses file: on its own.
- On Linux the MIDI monitor now needs libcurl to link and load, although it never fetches. The Buildroot cross link was not checked.
- Nothing calls the Rust transport yet; the engine still uses the C++ one, which is also the reference for the tests.

In the code: hosts/audio/rust/src/web_transport.rs with web_transport/{curl,mac,tests}.rs; hosts/audio/web_transport_oracle.cpp; `repository::set_transport(web_transport::transport())`; CURLOPT_PROTOCOLS; tools/midi-monitor/rust.
