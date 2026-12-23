// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// What of the engine's shell is Rust already, for the C++ engine on the Rust Session (OSCAIRN_CONTROL=rust, RFC 0049 step 4):
// hosts/engine/rust/src/lib.rs, in the same staticlib as control_rust.h's calls. A call that can fail gives false with why
// in `error`. Threads: the control thread's, but oscairn_surfaces_midi.
#include "oscairn/control_rust.h"

#ifdef __cplusplus
extern "C" {
#endif
/// useWebTransport: package repositories on the web (RFC 0031), for every session of this process.
void oscairn_host_use_web_transport( void );
/// setUpSession: the budget, memory classes, always-available apps, repositories and capture bounds of `profile`, a name or a file.
bool oscairn_host_set_up_session( OscairnSession* session, const char* profile, char* error, size_t size );
/// Session::preinstall: the packages of the snapshot in `folder`, one job at a time, moved on by oscairn_session_service.
bool oscairn_host_preinstall( OscairnSession* session, const char* folder, char* error, size_t size );

/// ControllerSurfaces (hosts/audio/ControllerSurfaces.h) on the Rust Session.
typedef struct OscairnSurfaces OscairnSurfaces;
/// A Mackie port: the source number of its input (-1: it has none now), and whether it has a display.
typedef struct OscairnSurfacePort { const char* device; uint32_t port; int32_t source; bool display; } OscairnSurfacePort;
typedef void ( *OscairnSurfaceSend )( void* context, const char* device, uint32_t port, const uint8_t* bytes, size_t size );
OscairnSurfaces* oscairn_surfaces_new( void );
void oscairn_surfaces_free( OscairnSurfaces* surfaces );
void oscairn_surfaces_bind( const OscairnSurfaces* surfaces, const OscairnSurfacePort* ports, size_t count, bool feedback );
/// Any MIDI input thread.
void oscairn_surfaces_midi( const OscairnSurfaces* surfaces, uint8_t source, const uint8_t* bytes, size_t size );
void oscairn_surfaces_service( const OscairnSurfaces* surfaces, OscairnSession* session, OscairnSurfaceSend send, void* context );
#ifdef __cplusplus
}
#endif
