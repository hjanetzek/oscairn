// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for hosts/audio/rust/tests/cpal_live.rs: the real CpalBackend.cpp on the library OSCAIRN_AUDIO_DEVICE_LIB names,
// on the test's ALSA file devices. Each line of the input is a command, its fields parted by tabs.
#include "CpalBackend.h"

#include <atomic>
#include <chrono>
#include <cstdio>
#include <iostream>
#include <thread>

using namespace oscairn::host;

namespace
{
    /// Channel c, sample n of the stream: the pattern the Rust test's sink plays.
    struct Pattern final : AudioSink
    {
        uint32_t played = 0;
        std::atomic<uint32_t> calls { 0 };
        void process( const float* const*, uint32_t, float* const* outputs, uint32_t numOutputs, uint32_t frames ) override
        {
            for( uint32_t c = 0; c < numOutputs; ++c )
                for( uint32_t f = 0; f < frames; ++f ) outputs[c][f] = float( ( played + f ) % 1000 ) / 1024.f + float( c );
            played += frames;
            calls.fetch_add( 1 );
        }
    };
}

int main()
{
    const auto backend = makeCpalBackend();
    for( std::string line; std::getline( std::cin, line ); )
    {
        std::vector<std::string> f;
        for( size_t at = 0; at != std::string::npos; )
        {
            const auto tab = line.find( '\t', at );
            f.push_back( line.substr( at, tab == std::string::npos ? tab : tab - at ) );
            at = tab == std::string::npos ? tab : tab + 1;
        }
        const auto number = [&]( size_t i ) { return uint32_t( std::stoul( f.at( i ) ) ); };
        if( f[0] == "list" )
        {
            std::printf( "list" );
            for( const auto& name : backend->list( f.at( 1 ) == "1" ) ) std::printf( "\t%s", name.c_str() );
            std::printf( "\n" );
        }
        else if( f[0] == "describe" )
        {
            const auto caps = backend->describe( f.at( 2 ), f.at( 1 ) == "1" );
            if( !caps ) { std::printf( "none\n" ); continue; }
            std::printf( "caps %u", caps->channels );
            for( const auto rate : caps->rates ) std::printf( " r%.17g", rate );
            for( const auto size : caps->bufferSizes ) std::printf( " b%u", size );
            std::printf( "\n" );
        }
        else if( f[0] == "open" )
        {
            StreamRequest r;
            r.output = f.at( 1 ); r.input = f.at( 2 );
            r.outputChannels = number( 3 ); r.inputChannels = number( 4 ); r.exactChannels = f.at( 5 ) == "1";
            r.rate = std::stod( f.at( 6 ) ); r.frames = number( 7 );
            Pattern sink;
            std::string error;
            auto stream = backend->open( r, sink, error );
            if( !stream ) { std::printf( "error %s\n", error.c_str() ); continue; }
            const auto i = stream->info();
            std::printf( "open\t%s\t%s\t%u\t%u\t%.17g\t%u", i.output.c_str(), i.input.c_str(), i.outputChannels, i.inputChannels, i.rate, i.frames );
            const auto idle = stream->stats();
            std::printf( "\t%d %lld %d", int( idle.callbacks ), (long long) idle.xruns, int( idle.lost ) );
            if( f.at( 8 ) == "1" ) // played: at least three callbacks, then closed
            {
                std::printf( "\tstart '%s'", stream->start().c_str() );
                for( int wait = 0; sink.calls.load() < 3 && wait < 5000; ++wait ) std::this_thread::sleep_for( std::chrono::milliseconds( 1 ) );
                std::printf( "\tplayed %d '%s'", int( sink.calls.load() >= 3 ), stream->lastError().c_str() );
            }
            std::printf( "\n" );
        }
    }
    return 0;
}
