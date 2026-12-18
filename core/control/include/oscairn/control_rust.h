// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// The Rust control layer's C seam (core/control/rust/src/capi.rs) for the C++ engine host built with OSCAIRN_CONTROL=rust
// (RFC 0049 step 4): the Session and the LocalServer, only what the host calls. Every call is the control thread's but
// oscairn_session_audio_process, the audio thread's. `error` and `size`: a buffer for why a call failed.
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct OscairnSession OscairnSession;
typedef struct OscairnSessionAudio OscairnSessionAudio;
typedef struct OscairnServer OscairnServer;

/// The session with the startup Performance from the plugins in `plugins`; `worker` and `scan` the plugins' helpers
/// (empty: the environment's). Null if it fails.
OscairnSession* oscairn_session_new( double rate, uint32_t frames, const char* plugins, const char* worker, const char* scan, char* error, size_t size );
void oscairn_session_free( OscairnSession* session );
/// The audio side, once; freed after the audio thread's last process().
OscairnSessionAudio* oscairn_session_take_audio( OscairnSession* session );
void oscairn_session_audio_free( OscairnSessionAudio* audio );
bool oscairn_session_audio_process( OscairnSessionAudio* audio, float* const* outputs, uint32_t channels, uint32_t frames );
bool oscairn_session_service( OscairnSession* session, char* error, size_t size );
void oscairn_session_set_playing( OscairnSession* session, bool playing );

OscairnServer* oscairn_server_new( void );
void oscairn_server_free( OscairnServer* server );
bool oscairn_server_listen( OscairnServer* server, const char* path, char* error, size_t size );
/// The server takes `socket` (one end of a socket pair) and closes it.
bool oscairn_server_adopt( OscairnServer* server, int socket );
/// `wake(context)` from the server's thread when a request comes; the loop then calls oscairn_server_poll.
bool oscairn_server_watch( OscairnServer* server, void ( *wake )( void* ), void* context );
void oscairn_server_poll( OscairnServer* server, OscairnSession* session, uint64_t now );
bool oscairn_server_released( const OscairnServer* server );
#ifdef __cplusplus
}
#endif
