// SPDX-License-Identifier: AGPL-3.0-or-later
// RawMidi_linux.cpp uses Linux's pipe2(fds, O_CLOEXEC). On non-Linux hosts the oracle supplies a POSIX
// pipe() equivalent so the same translation unit builds; on Linux it calls the real pipe2.
#pragma once

#include <unistd.h>

static inline int oscairn_pipe2( int fds[2], int flags )
{
#if defined(__linux__)
    return ::pipe2( fds, flags );
#else
    (void)flags;
    return ::pipe( fds );
#endif
}
#define pipe2 oscairn_pipe2
