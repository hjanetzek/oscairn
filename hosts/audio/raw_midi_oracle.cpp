// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ side of the raw MIDI port name differential test (hosts/audio/rust/tests/raw_midi.rs): the same
// records through hosts/audio/RawMidi.h's sequencerPortName (RawMidi_linux.cpp), printed as lines the Rust
// test compares with its own. stdin is records of:
//   4-byte big-endian length + subdeviceName bytes,
//   4-byte big-endian length + deviceName bytes,
//   4-byte big-endian ports, 4-byte big-endian card, 4-byte big-endian device, 4-byte big-endian subdevice.
// Each output name is printed in hex, then "end". Nothing here touches a device.
#include "RawMidi.h"

#include <cstdint>
#include <cstdio>
#include <string>

using namespace oscairn::host;

static bool readU32( uint32_t& out )
{
    uint8_t b[4];
    if( std::fread( b, 1, 4, stdin ) != 4 ) return false;
    out = ( uint32_t( b[0] ) << 24 ) | ( uint32_t( b[1] ) << 16 ) | ( uint32_t( b[2] ) << 8 ) | b[3];
    return true;
}

static bool readString( std::string& out )
{
    uint32_t length = 0;
    if( !readU32( length ) ) return false;
    out.resize( length );
    if( length == 0 ) return true;
    return std::fread( &out[0], 1, length, stdin ) == length;
}

int main()
{
    for( ;; )
    {
        std::string subdeviceName, deviceName;
        uint32_t ports = 0, cardBits = 0, deviceBits = 0, subdevice = 0;
        if( !readString( subdeviceName ) || !readString( deviceName ) ) break;
        if( !readU32( ports ) || !readU32( cardBits ) || !readU32( deviceBits ) || !readU32( subdevice ) ) return 4;
        const int card = static_cast<int32_t>( cardBits ), device = static_cast<int32_t>( deviceBits );
        const std::string name = sequencerPortName( subdeviceName, deviceName, ports, card, device, subdevice );
        for( unsigned char c : name ) std::printf( "%02x", c );
        std::printf( "\n" );
    }
    return 0;
}
