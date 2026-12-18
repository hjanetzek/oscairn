// SPDX-License-Identifier: AGPL-3.0-or-later
// Minimal ALSA declarations for raw_midi_oracle.cpp: the oracle only calls sequencerPortName (a pure string
// function), but RawMidi_linux.cpp includes <alsa/asoundlib.h> and defines the ALSA enumeration and reader.
// These stubs let that translation unit build without libasound on every platform; nothing here is called.
#pragma once

#include <cstddef>

struct pollfd;

typedef struct snd_seq_t snd_seq_t;
typedef struct snd_rawmidi_info_t snd_rawmidi_info_t;
typedef struct snd_ctl_t snd_ctl_t;
typedef struct snd_rawmidi_t snd_rawmidi_t;

typedef enum snd_rawmidi_stream_t {
    SND_RAWMIDI_STREAM_OUTPUT = 0,
    SND_RAWMIDI_STREAM_INPUT = 1
} snd_rawmidi_stream_t;

enum {
    SND_SEQ_OPEN_INPUT = 1,
    SND_SEQ_NONBLOCK = 2,
    SND_CTL_NONBLOCK = 4,
    SND_RAWMIDI_NONBLOCK = 8
};

static inline int snd_seq_open( snd_seq_t**, const char*, int, int ) { return -1; }
static inline int snd_seq_close( snd_seq_t* ) { return 0; }
static inline int snd_rawmidi_info_malloc( snd_rawmidi_info_t** info ) { *info = nullptr; return -1; }
static inline void snd_rawmidi_info_free( snd_rawmidi_info_t* ) {}
static inline void snd_rawmidi_info_set_device( snd_rawmidi_info_t*, unsigned ) {}
static inline void snd_rawmidi_info_set_stream( snd_rawmidi_info_t*, snd_rawmidi_stream_t ) {}
static inline void snd_rawmidi_info_set_subdevice( snd_rawmidi_info_t*, unsigned ) {}
static inline unsigned snd_rawmidi_info_get_subdevices_count( const snd_rawmidi_info_t* ) { return 0; }
static inline const char* snd_rawmidi_info_get_subdevice_name( const snd_rawmidi_info_t* ) { return ""; }
static inline const char* snd_rawmidi_info_get_name( const snd_rawmidi_info_t* ) { return ""; }
static inline int snd_card_next( int* ) { return -1; }
static inline int snd_ctl_open( snd_ctl_t**, const char*, int ) { return -1; }
static inline int snd_ctl_close( snd_ctl_t* ) { return 0; }
static inline int snd_ctl_rawmidi_next_device( snd_ctl_t*, int* ) { return -1; }
static inline int snd_ctl_rawmidi_info( snd_ctl_t*, snd_rawmidi_info_t* ) { return -1; }
static inline int snd_rawmidi_open( snd_rawmidi_t**, snd_rawmidi_t**, const char*, int ) { return -1; }
static inline int snd_rawmidi_close( snd_rawmidi_t* ) { return 0; }
static inline int snd_rawmidi_poll_descriptors( snd_rawmidi_t*, struct pollfd*, unsigned ) { return -1; }
