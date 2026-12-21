// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for hosts/audio/rust/tests/control_loop.rs. Zero-tick scenarios make the callback
// sequence deterministic; no socket, audio device or other external service is used.
#include "ControlLoop.h"

#include <chrono>
#include <iostream>
#include <string>

using oscairn::host::ControlLoop;

namespace
{
    std::string scenario( int ticks, int wakes, std::chrono::milliseconds tick )
    {
        ControlLoop loop;
        for( int i = 0; i < wakes; ++i ) loop.wake();
        std::string trace;
        int completed = 0;
        loop.run(
            [&] { return completed >= ticks; },
            tick,
            [&] { trace.push_back( 'w' ); },
            [&] {
                trace.push_back( 't' );
                ++completed;
            }
        );
        return trace;
    }
}

int main()
{
    using namespace std::chrono_literals;
    std::cout << "idle " << scenario( 3, 0, 0ms ) << '\n';
    std::cout << "coalesced " << scenario( 2, 3, 0ms ) << '\n';
    std::cout << "positive " << scenario( 2, 0, 1ms ) << '\n';
    std::cout << "done " << scenario( 0, 0, 0ms ) << '\n';
    return 0;
}
