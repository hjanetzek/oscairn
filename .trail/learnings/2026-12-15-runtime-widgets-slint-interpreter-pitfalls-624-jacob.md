---
title: "Runtime widgets: Slint interpreter pitfalls (#624)"
author: Jacob
date: 2026-12-15
branch: widgets-624
cost: { minutes: 20, tokens: 29918 }
id: l-31e84d12
scope: repo
status: active
src: agent
touches:
  - ui/src/widgets.rs
  - ui/slint/widgets/widget-1.slint
---

A widget root that is not a Window is wrapped by the Slint compiler (passes/windows.rs ensure_window) in a Window whose background is the style's opaque one, so an embedded widget drew a white page: OscairnWidget inherits Window with background transparent, which stops the wrapping. An embedded instance's globals are its own and only an exported global can be set, so compile_widget compiles a host file that re-exports Theme and the component. The software renderer has no rendering notifier, so the 33 ms frame limit is a trial render in a MinimalSoftwareWindow (create_with_existing_window) at the widget's size. i_slint_backend_testing's ElementHandle needs SLINT_EMIT_DEBUG_INFO; the tests walk i_slint_core ItemRc for accessible nodes instead. Dropped ComponentDefinitions are freed (allocator in-use returns to baseline) but glibc keeps the pages until malloc_trim(0), which the cache calls on eviction.
