---
title: "Desktop installers: one script per system over the finished release folder; removing a macOS format needs its own uninstaller"
author: Jacob
date: 2026-12-22
branch: opus-292-desktop-installer
cost: { minutes: 10, tokens: 219471 }
id: l-49b44b67
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/ci.yml"
  - ".github/workflows/release.yml"
  - docs/README.md
  - docs/desktop-installer.md
  - docs/releasing.md
  - docs/rfcs/0047-daw-plugin.md
  - hosts/CMakeLists.txt
  - tools/installer/Uninstall Oscairn.command
  - tools/installer/linux.sh
  - tools/installer/macos.sh
---

## Decided
- Each installer takes a folder of finished release files and packs what is there, so it needs no build of its own and offers a plugin format only when the build made it (Windows has none yet).
- macOS installs for the whole Mac into /Library, not per user: the app and the plugins then come from one administrator prompt.
- Linux gets an install script inside the tarball, not deb or rpm packages: per user, no root, and it copies itself along so formats can be changed when the tarball is gone. The app goes to ~/.local/opt/oscairn because ~/.local/share/oscairn is the user's data.
- Windows uses Inno Setup, which the GitHub Windows runner already has.
## Tried and ruled out
- Removing a format by deselecting it in the macOS Installer: it only skips what is not selected and removes nothing, so the pkg brings an uninstaller. Inno Setup also leaves deselected files, but its script can delete them first.
## Watch out
- pkgbuild's defaults let the Installer update a copy of the app it finds elsewhere (a build tree) in place of installing, and skip a bundle that is not newer (alpha.1 and alpha.2 are both 0.1.0). Both are switched off, and the test checks it.
- The pkg is signed with a Developer ID Installer certificate, a different one from the app's Developer ID Application.
- `ls a/*.dmg a/*.tar.gz` under set -e stops when one pattern matches nothing; that broke every publish run's tag check.
In the code: tools/installer/, docs/desktop-installer.md, .github/workflows/release.yml.
