---
title: "App install consent: grant from the trusted client, asked through the refusal"
author: Jacob
date: 2026-12-15
branch: apps-prompt-710
cost: { minutes: 11984, tokens: 68969473 }
id: l-3acfb99e
scope: repo
status: active
src: agent
touches:
  - "core/control/src/performance.cpp#Session::installParts"
  - core/control/src/json_rpc.cpp
  - ui/src/client.rs
---

Decided: the install prompt (#710) is driven by the engine's refusal, not by library.contents, because an app's permissions live in its app.json inside the part and archiveContents reads only the manifest (extracting at contents time would unpack whole libraries). installParts throws CodeRefused with 'confirm what it may do' and the app signers (id, permissions, granted) before anything goes in; library.install now carries them in the error's data {code}, so ui/src/client.rs Error gained a data field, and packages.job carries them in installed.code. The yes travels as 'grant' and reaches Session through confirmApps, a setter the transport sets and clears around the call, because packages.install is a job that runs on a later packages.job and copies it into PackageWork. Order matters: the consent refusal comes before the unknown-code refusal only when no plugin build of an unknown source waits, so an unknown app alone is asked once (its yes also sets acceptUnsignedCode) while unknown plugins still get the code question first. Watch out: permitted() refuses grant from any restricted client before its path check, so the C++ test can show it with a library.install that names a file.
