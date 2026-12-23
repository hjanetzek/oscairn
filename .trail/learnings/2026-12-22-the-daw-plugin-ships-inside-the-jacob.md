---
title: "The DAW plugin ships inside the desktop dmg and tarball, not as a download of its own"
author: Jacob
date: 2026-12-22
branch: opus-306-daw-ci-packaging
cost: { minutes: 29, tokens: 221049 }
id: l-b51225c3
scope: repo
status: active
src: agent
touches:
  - tools/release-macos.sh
  - ".github/workflows/ci.yml"
  - ".github/workflows/release.yml"
  - docs/releasing.md
  - docs/rfcs/0047-daw-plugin.md
  - tools/daw-plugins-README.txt
  - tools/linux/README.txt
  - tools/release-daw-plugins.sh
  - tools/release-licenses.sh
  - tools/release-linux.sh
---

## Decided
- The plugin formats go in the desktop release itself (a DAW Plugins folder in the dmg, daw-plugins in the tarballs). One build, one license folder, one notarization cover both, the plugin needs the app's packages anyway, and the installer (issue 292) takes both from one place.
- One script collects, checks and signs the bundles, called by both release scripts and by CI on every change, because the release workflow runs by hand and rarely: what only it runs breaks unseen.
- Signing secrets only pick the signature; without them the run still passes and the artifact's name says what is missing (-unsigned, -not-notarized).
## Watch out
- That is how the macOS release had broken: the audio device library (a Rust cdylib) names itself by its build path, otool -L lists that name first, and the "links outside the system" check took it for a link. otool -D gives the name to leave out.
- auval sees installed units only, so the release script does not run it; the workflow does, on its throwaway runner.
- The Audio Unit's Info.plist can be replaced by CMake's own on a second configure, which registers no unit: the script checks for the AudioComponents entry.
In the code: tools/release-daw-plugins.sh, tools/release-macos.sh, .github/workflows/release.yml, docs/releasing.md "The DAW plugin".
