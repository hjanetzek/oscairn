// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ side of the MIDI stream differential test (hosts/audio/rust/tests/midi_stream.rs): the same
// byte streams through hosts/audio/MidiStream.h, printed as lines the Rust test compares with its own.
// stdin is records of a 4-byte big-endian length and that many bytes of stream; argv[1] is the chunk size
// (default 4096). Each stream is fed in chunks, every message is printed in hex, then "end". Nothing here
// touches a device.
#include "MidiStream.h"

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

using namespace oscairn::host;

static void hex( const uint8_t* data, size_t size )
{
    for( size_t i = 0; i < size; ++i ) std::printf( "%02x", data[i] );
}

int main( int argc, char** argv )
{
    const size_t chunk = argc > 1 ? size_t( std::strtoul( argv[1], nullptr, 0 ) ) : 4096;
    if( chunk == 0 ) return 2;
    for( ;; )
    {
        uint8_t size[4];
        if( std::fread( size, 1, 4, stdin ) != 4 ) break;
        const size_t n = ( size_t( size[0] ) << 24 ) | ( size_t( size[1] ) << 16 ) | ( size_t( size[2] ) << 8 ) | size[3];
        std::vector<uint8_t> stream( n );
        if( n && std::fread( stream.data(), 1, n, stdin ) != n ) return 4;
        MidiStream parser;
        for( size_t at = 0; at < stream.size(); at += chunk )
        {
            const size_t take = std::min( chunk, stream.size() - at );
            parser.feed( stream.data() + at, take, []( const uint8_t* bytes, size_t length ) {
                hex( bytes, length );
                std::printf( "\n" );
            } );
        }
        std::printf( "end\n" );
    }
    return 0;
}
