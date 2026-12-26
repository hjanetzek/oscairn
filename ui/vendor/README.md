# Vendored crates

## i-slint-backend-linuxkms 1.18.1

Slint's backend that draws straight to the display (DRM dumb buffers, else `/dev/fbN`) and reads
touch and keys through libinput, with no X server or Wayland compositor. Oscairn's Rust UI uses it
on devices (`ui/Cargo.toml`'s feature `kms`, through `[patch.crates-io]`).

- **Origin:** crates.io, `i-slint-backend-linuxkms` 1.18.1
  (`https://static.crates.io/crates/i-slint-backend-linuxkms/i-slint-backend-linuxkms-1.18.1.crate`,
  SHA-256 `0f519a8611a4982921e46e391015e5e40ceac5cc63813333ef91ada77df180d8`), from Slint's
  repository `https://github.com/slint-ui/slint` at commit
  `372cf0ee5577c3dfec309a45e7b778ba4e81b734`, `internal/backends/linuxkms`
  (`.cargo_vcs_info.json`). Every file is as published except the six the two patches change and
  the two they add.
- **License:** `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`
  (its `Cargo.toml`; the texts in `LICENSES/`, kept as they are). Oscairn, AGPL-3.0-or-later,
  uses it, as all of Slint, under its GPLv3 option (the Setlist prototype's README, branch
  `experiment/rust-setlist`, on combining the two).
- **The patch:** `frame-cap.patch` (apply with `patch -p1` inside the crate's folder), in
  `fullscreenwindowadapter.rs` and `renderer/sw.rs`, and one line in `display/swdisplay.rs`:
  - A first-frame watch (`fullscreenwindowadapter.rs`): with no frame presented within
    `OSCAIRN_FIRST_FRAME_SECS` seconds (8; 0 turns it off) the UI exits with status 4, and the
    start script's keeper starts it again. At a cold start on the FANTOM-07 the UI once opened the
    display and never got a frame on it (the console stayed on the screen); started again it drew.
  - `SLINT_KMS_MAX_FPS=N`: frames start at least 1/N s (less 2 ms, so a frame lands on every
    n-th vblank instead of slipping to the next) after the one before; a redraw asked sooner
    waits on a single-shot timer. Upstream renders on every request, at up to the display's
    rate (about 58 a second on a FANTOM-07). Measured there with the Setlist prototype
    scrolling: 92% of a core uncapped, 57% at 30. `oscairn-ui` sets it from the profile
    (`screens[].frameRate`, docs/rust-ui.md), so it is a setting, not only a variable.
  - `SLINT_KMS_FRAME_STATS` (any value): after each burst of frames (400 ms without one), one
    line on stderr: the frames, their rate, the gaps between them, the time each took to
    render and present, and the pixels each repainted (`renderer/sw.rs` notes the software
    renderer's region), with the box round the largest repaint in the buffer's coordinates. For
    measuring on a unit; nothing is kept when it is unset.
  - Not taken over from the experiment: a shadow buffer in cached memory (`SLINT_KMS_SHADOW`),
    which measured slower frames and brought the audio misses back on the unit.
  - `display/swdisplay.rs`: `is_write_combined_memory` allowed to be unused without the Skia
    renderer, its only caller, so the software-renderer build has no warning.
  - `display/swdisplay/dumbbuffer.rs` and the new `display/swdisplay/age.rs`: two dumb buffers,
    not three. Upstream's three come back three frames old, which the software renderer treats
    as a new buffer, so every frame was painted whole: measured on a FANTOM-07 at rest,
    13.5 ms of CPU a frame, 1.5 frames a second for the top bar's meters (2% of a core;
    41 frames and 553 ms in 28 s). With two, a buffer comes back two frames old
    (`SwappedBuffers`) and a frame repaints what it and the one before changed. The price:
    a frame waits for the flip before it to finish before it draws (upstream drew during it),
    at most one refresh and only when frames follow closer than a refresh after a present.
    `ui/src/tests.rs` renders by `age.rs` on any computer; the rest is compiled only for Linux.
- **The second patch:** `gpu-only.patch` (#911; applied the same way), in `lib.rs`, `renderer/femtovg.rs`
  and the new `renderer/software_gl.rs`: the OpenGL renderer (`ui/Cargo.toml`'s feature `gpu`) refuses
  an OpenGL that Mesa draws on the CPU (llvmpipe, softpipe), which Mesa gives where the display has no
  GPU driver; upstream takes it. `ui/src/tests.rs` checks the names on any computer. And where OpenGL fails it lets go
  of the display (DRM master), which EGL would hold on to: without that the software renderer that
  comes next could show nothing ("Permission denied", seen in a virtual machine).

## i-slint-renderer-software 1.18.1

Slint's software renderer, which draws every window of the UI, on a computer and on a device.

- **Origin:** crates.io, `i-slint-renderer-software` 1.18.1
  (`https://static.crates.io/crates/i-slint-renderer-software/i-slint-renderer-software-1.18.1.crate`,
  SHA-256 `2f8c641e138a2cc96537cac4481f5c7c8bb8dcc66d09acaed269329c8738628a`), from the same commit as
  the backend, `internal/renderers/software`. Every file is as published except `lib.rs`.
- **License:** as the backend's (its `Cargo.toml`; the texts in `LICENSES/`).
- **The patch:** `text-repaint.patch` (apply with `patch -p1` inside the crate's folder), in `lib.rs`'s
  `draw_text`: the renderer reads the text and its link color itself (#829). Upstream's 1.18 depends on
  them only through the text's entry in the store of shaped texts, and past 1,024 entries that store
  drops those not used in the last two frames, the dependency with them: a text of a fixed size that had stood
  still then kept its old words on the screen until something else repainted its place. Slint 1.19 keeps
  the dependency when it sweeps, so this crate can go once the UI moves there.

## i-slint-core 1.18.1

Slint's core: the item tree, properties and the dirty region the software renderer repaints.

- **Origin:** crates.io, `i-slint-core` 1.18.1
  (`https://static.crates.io/crates/i-slint-core/i-slint-core-1.18.1.crate`,
  SHA-256 `ed2ea15059d70bc31b1a8b1eb4c34f2c5df04cb7e53f36179b43c0261231d646`), from the same commit as
  the backend, `internal/core`. Every file is as published except `partial_renderer.rs`.
- **License:** as the backend's (its `Cargo.toml`; the texts in `LICENSES/`).
- **The patch:** `dirty-region.patch` (apply with `patch -p1` inside the crate's folder), in
  `partial_renderer.rs`'s `DirtyRegion::add_box` (#733). A frame's dirty region holds three boxes; a fourth
  is merged. Upstream merges the new box into the held one it grows least, so once three boxes from one place
  (a column of level bars) are held, a box far away (the top bar's CPU figure) joins one of them and the
  frame repaints the rectangle spanning both. Here the two of the four that grow least together are merged,
  so the far box keeps a box of its own. Measured with Part Edit's cost test (`ui/src/tests/fm_cost.rs`,
  the FANTOM's screen at scale 1.55, drawn as the device draws): the level bars with the CPU figure repainted
  213-284 kpx a frame before, about 30 kpx after.

To move to a newer Slint: vendor the new release's three crates the same way, apply their patches (or
redo them by hand), update the version, hash and commit above and the `=` versions in
`ui/Cargo.toml`.
</content>
