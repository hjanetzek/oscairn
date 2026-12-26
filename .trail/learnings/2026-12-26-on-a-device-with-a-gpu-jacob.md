---
title: "On a device with a GPU the compositor draws on it, and the UI and apps draw on the GPU under it; the session no longer runs the UI straight on the display"
author: Jacob
date: 2026-12-26
branch: opus-915-gpu-compositor
cost: { minutes: 22, tokens: 239770 }
id: l-da6c816f
scope: repo
status: active
replaces: l-670965ea
src: agent
touches:
  - ui/compositor/src/gpu.rs
  - ui/compositor/src/screen.rs
  - ui/compositor/src/server.rs
---

## Decided
With a profile that has a GPU (#915) the session starts the compositor with --gpu: it draws every frame with OpenGL ES into GBM buffers the display scans out, and offers clients linux-dmabuf, so the UI (winit-femtovg) and apps stay on the GPU and are never read back by the CPU. This replaces #911's UI straight on the display, which left apps no place. Where the display has no GPU driver, or Mesa's OpenGL draws on the CPU (llvmpipe), the compositor paints dumb buffers by itself, in the same process (it already holds the card, so nothing is left locked). Any unclean end of the GPU compositor still sends the session to the software compositor for good.

## Tried and ruled out
Reading the offscreen test buffer back and flipping its rows when the mapping says "flipped": Smithay turns every framebuffer it draws into the same way, so the buffer's memory order is already the order the display scans; flipping showed the picture upside down against the CPU path.
A linux-dmabuf global of version 3 alone: Mesa's EGL on Wayland learns which device to open only from wl_drm or version 4's feedback, and without it falls back to software drawing into shared memory.

## Watch out
Nothing of this has run on a board: the tests draw with Mesa's software EGL device (EGL_MESA_device_software), and no client in them sends a dmabuf (no /dev/dri or udmabuf in a container). The first board run must check a dmabuf client, the turn on the real panel and the frame time.
An OpenGL context belongs to the thread that made it, so the tests make the GPU screen on the compositor's own thread (Running::start_on takes a closure).
In the code: ui/compositor/src/gpu.rs, ui/compositor/src/screen.rs (open_gpu, gpu_memory), ui/compositor/src/server.rs (draw_gpu, DmabufHandler), os/buildroot/board/common/session/usr/libexec/oscairn-session; tests with `cargo test --features gpu` in a Linux container with libegl-mesa0 and libgl1-mesa-dri.
