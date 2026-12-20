// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ side of the channel map's differential test (hosts/audio/rust/tests/channel_map.rs): the same
// inputs through hosts/audio/ChannelMap.h, printed as lines the Rust test compares with its own. Nothing here
// touches an audio device.
//
// Commands, one per line:
//   parse <hex|->                        AudioConfiguration::parseChannels (hex bytes; `-` is empty)
//   required <n> <values...>             ChannelMap::required
//   config <in_n> <in...> <out_n> <out...> <explicit> <device_channels> <max_frames>
//                                        a new ChannelMap; prints `map err` or `map ok` and its layout
//   call <in_array> <ni> <in_present...> <out_array> <no> <out_present...> <frames> <mode>
//                                        one ChannelMap::process on the current map, printing the callback's
//                                        inputs (bits), its return, and every output buffer (bits).
//   exit                                 end of input (also EOF)
#include "ChannelMap.h"

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

using namespace oscairn::host;

namespace
{
    uint32_t bits( float value )
    {
        uint32_t out = 0;
        std::memcpy( &out, &value, sizeof out );
        return out;
    }
    std::string hexEncode( const std::string& text )
    {
        std::string out;
        static const char digits[] = "0123456789abcdef";
        for( unsigned char c : text )
        {
            out.push_back( digits[c >> 4] );
            out.push_back( digits[c & 15] );
        }
        return out;
    }
    std::string hexDecode( const std::string& text )
    {
        if( text == "-" ) return {};
        std::string out;
        auto digit = []( char c ) -> int {
            if( c >= '0' && c <= '9' ) return c - '0';
            if( c >= 'a' && c <= 'f' ) return c - 'a' + 10;
            if( c >= 'A' && c <= 'F' ) return c - 'A' + 10;
            return -1;
        };
        for( size_t i = 0; i + 1 < text.size(); i += 2 )
        {
            const int hi = digit( text[i] ), lo = digit( text[i + 1] );
            if( hi < 0 || lo < 0 ) return {};
            out.push_back( char( ( hi << 4 ) | lo ) );
        }
        return out;
    }
    float initialInput( size_t channel, size_t frame ) { return float( int( channel ) * 1000 + int( frame ) ); }
    float initialOutput( size_t channel, size_t frame ) { return -( float( int( channel ) * 1000 + int( frame ) ) + 0.5f ); }
}

int main()
{
    std::unique_ptr<ChannelMap> map;
    std::string line;
    while( std::getline( std::cin, line ) )
    {
        if( !line.empty() && line.back() == '\r' ) line.pop_back();
        if( line == "exit" ) break;
        std::istringstream in( line );
        std::string command;
        if( !( in >> command ) ) continue;
        if( command == "parse" )
        {
            std::string hex;
            in >> hex;
            const std::string text = hexDecode( hex );
            try
            {
                const auto result = AudioConfiguration::parseChannels( text );
                std::printf( "parse ok %zu", result.size() );
                for( auto v : result ) std::printf( " %u", v );
                std::printf( "\n" );
            }
            catch( const std::invalid_argument& )
            {
                std::printf( "parse err\n" );
            }
        }
        else if( command == "required" )
        {
            size_t n = 0;
            in >> n;
            std::vector<uint32_t> channels( n );
            for( auto& c : channels ) in >> c;
            std::printf( "required %u\n", ChannelMap::required( channels ) );
        }
        else if( command == "config" )
        {
            size_t ni = 0, no = 0;
            in >> ni;
            AudioConfiguration config;
            config.inputs.resize( ni );
            for( auto& c : config.inputs ) in >> c;
            in >> no;
            config.outputs.resize( no );
            for( auto& c : config.outputs ) in >> c;
            int explicitOutputs = 0;
            in >> explicitOutputs >> config.deviceChannels;
            config.explicitOutputs = explicitOutputs != 0;
            uint32_t maxFrames = 0;
            in >> maxFrames;
            map.reset();
            try
            {
                map = std::make_unique<ChannelMap>( config, maxFrames );
            }
            catch( const std::invalid_argument& )
            {
                std::printf( "map err\n" );
                continue;
            }
            std::printf( "map ok\n" );
            const auto layout = map->layout();
            for( const auto& p : layout.inputs )
                std::printf( "port in %u %s %u %u\n", p.id, hexEncode( p.name ).c_str(), p.channels, p.flags );
            for( const auto& p : layout.outputs )
                std::printf( "port out %u %s %u %u\n", p.id, hexEncode( p.name ).c_str(), p.channels, p.flags );
        }
        else if( command == "call" )
        {
            int inArrayPresent = 0, outArrayPresent = 0;
            size_t ni = 0, no = 0;
            in >> inArrayPresent >> ni;
            std::vector<int> inPresent( ni );
            for( auto& p : inPresent ) in >> p;
            in >> outArrayPresent >> no;
            std::vector<int> outPresent( no );
            for( auto& p : outPresent ) in >> p;
            uint32_t frames = 0, mode = 0;
            in >> frames >> mode;
            if( !map )
            {
                std::printf( "call no-map\n" );
                continue;
            }
            const size_t capacity = std::max<size_t>( frames, 1 );
            std::vector<std::vector<float>> inBuffers( ni ), outBuffers( no );
            std::vector<const float*> inPointers( ni, nullptr );
            std::vector<float*> outPointers( no, nullptr );
            for( size_t c = 0; c < ni; ++c )
            {
                if( !inPresent[c] ) continue;
                inBuffers[c].resize( capacity );
                for( size_t f = 0; f < capacity; ++f ) inBuffers[c][f] = initialInput( c, f );
                inPointers[c] = inBuffers[c].data();
            }
            for( size_t c = 0; c < no; ++c )
            {
                if( !outPresent[c] ) continue;
                outBuffers[c].resize( capacity );
                for( size_t f = 0; f < capacity; ++f ) outBuffers[c][f] = initialOutput( c, f );
                outPointers[c] = outBuffers[c].data();
            }
            auto render = [&]( const float* const* input, uint32_t renderIn, float* const* output, uint32_t renderOut, uint32_t n, uint32_t offset ) {
                std::printf( "render %u %u %u %u\n", renderIn, renderOut, n, offset );
                for( uint32_t k = 0; k < renderIn; ++k )
                    for( uint32_t f = 0; f < n; ++f ) std::printf( "in %u %u %08x\n", k, f, bits( input[k][f] ) );
                switch( mode )
                {
                case 0:
                    for( uint32_t k = 0; k < renderOut; ++k )
                        for( uint32_t f = 0; f < n; ++f ) output[k][f] = k < renderIn ? input[k][f] : 0.0f;
                    return true;
                case 1:
                    if( renderOut > 0 )
                        for( uint32_t f = 0; f < n; ++f ) output[0][f] = 0.5f;
                    if( renderOut > 1 )
                        for( uint32_t f = 0; f < n; ++f ) output[1][f] = 0.0f;
                    return false;
                case 2:
                    if( renderOut > 0 )
                        for( uint32_t f = 0; f < n; ++f ) output[0][f] = 0.25f;
                    if( renderOut > 1 )
                        for( uint32_t f = 0; f < n; ++f ) output[1][f] = 0.75f;
                    return true;
                case 3: return true;
                case 4:
                    for( uint32_t k = 0; k < renderOut; ++k )
                        for( uint32_t f = 0; f < n; ++f ) output[k][f] = ( float( int( k ) * 100 + int( f ) + int( offset ) ) ) * 0.25f;
                    return true;
                case 5: return false;
                case 6:
                {
                    static const uint32_t patterns[] = { 0x7fc00001u, 0x80000000u, 0x7f800000u, 0xff800000u, 0x3f800001u, 0x00000001u, 0x00000000u, 0xbf800000u };
                    for( uint32_t k = 0; k < renderOut; ++k )
                        for( uint32_t f = 0; f < n; ++f )
                        {
                            const uint32_t pattern = patterns[( k + f + offset ) % 8];
                            std::memcpy( &output[k][f], &pattern, sizeof pattern );
                        }
                    return true;
                }
                default: return false;
                }
            };
            const bool ok = map->process( inArrayPresent ? inPointers.data() : nullptr, uint32_t( ni ), outArrayPresent ? outPointers.data() : nullptr, uint32_t( no ), frames, render );
            std::printf( "result %d\n", ok ? 1 : 0 );
            for( size_t c = 0; c < no; ++c )
            {
                std::printf( "out %zu", c );
                if( outPresent[c] )
                    for( uint32_t f = 0; f < frames; ++f ) std::printf( " %08x", bits( outBuffers[c][f] ) );
                else
                    std::printf( " null" );
                std::printf( "\n" );
            }
        }
    }
    return 0;
}
