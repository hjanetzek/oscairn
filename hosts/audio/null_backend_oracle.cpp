// SPDX-License-Identifier: AGPL-3.0-or-later
//
// C++ oracle for hosts/audio/rust/tests/null_backend.rs. It uses only NullBackend.h and an in-memory
// sink; no audio or MIDI device is opened. Floating-point values are printed as their exact bits.
#include "NullBackend.h"

#include <cstdint>
#include <cstring>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

using namespace oscairn::host;
using Device = NullBackend::Device;

namespace
{
    std::string hexEncode( const std::string& text )
    {
        if( text.empty() ) return "-";
        static const char digits[] = "0123456789abcdef";
        std::string result;
        for( const unsigned char byte : text )
        {
            result.push_back( digits[byte >> 4] );
            result.push_back( digits[byte & 15] );
        }
        return result;
    }

    std::string hexBytes( const std::vector<uint8_t>& bytes )
    {
        static const char digits[] = "0123456789abcdef";
        std::string result;
        for( const auto byte : bytes )
        {
            result.push_back( digits[byte >> 4] );
            result.push_back( digits[byte & 15] );
        }
        return result.empty() ? "-" : result;
    }

    uint32_t floatBits( float value )
    {
        uint32_t bits;
        std::memcpy( &bits, &value, sizeof bits );
        return bits;
    }

    uint64_t doubleBits( double value )
    {
        uint64_t bits;
        std::memcpy( &bits, &value, sizeof bits );
        return bits;
    }

    void printInfo( const StreamInfo& info )
    {
        std::cout << "info " << hexEncode( info.output ) << ' ' << hexEncode( info.input ) << ' ' << info.outputChannels << ' '
                  << info.inputChannels << ' ' << doubleBits( info.rate ) << ' ' << info.frames << '\n';
    }

    void printCaps( const std::optional<AudioCaps>& caps )
    {
        if( !caps )
        {
            std::cout << "caps none\n";
            return;
        }
        std::cout << "caps " << caps->channels << ' ' << caps->rates.size();
        for( const auto rate : caps->rates ) std::cout << ' ' << doubleBits( rate );
        std::cout << ' ' << caps->bufferSizes.size();
        for( const auto size : caps->bufferSizes ) std::cout << ' ' << size;
        std::cout << '\n';
    }

    void printList( NullBackend& backend, bool input )
    {
        const auto names = backend.list( input );
        std::cout << "list " << input << ' ' << names.size();
        for( const auto& name : names ) std::cout << ' ' << hexEncode( name );
        std::cout << '\n';
    }

    void printStats( const StreamStats& stats )
    {
        std::cout << "stats " << stats.callbacks << ' ' << stats.xruns << ' ' << stats.errors << ' ' << doubleBits( stats.latencyMs )
                  << ' ' << stats.lost << '\n';
    }

    void printRender( NullStream& stream )
    {
        const auto info = stream.info();
        stream.render();
        for( uint32_t channel = 0; channel < info.outputChannels; ++channel )
        {
            std::cout << "out " << channel;
            const float* output = stream.output( channel );
            for( uint32_t frame = 0; frame < info.frames; ++frame ) std::cout << ' ' << floatBits( output[frame] );
            std::cout << '\n';
        }
        printStats( stream.stats() );
    }

    std::unique_ptr<AudioStream> open( NullBackend& backend, const StreamRequest& request, AudioSink& sink )
    {
        std::string error;
        auto stream = backend.open( request, sink, error );
        if( !stream )
        {
            std::cout << "open err " << hexEncode( error ) << '\n';
            return {};
        }
        std::cout << "open ok\n";
        printInfo( stream->info() );
        return stream;
    }

    struct Sink final : AudioSink
    {
        void process( const float* const* inputs, uint32_t numInputs, float* const* outputs, uint32_t numOutputs, uint32_t frames ) override
        {
            for( uint32_t channel = 0; channel < numOutputs; ++channel )
            {
                for( uint32_t frame = 0; frame < frames; ++frame )
                {
                    const float input = numInputs ? inputs[0][frame] : 0.f;
                    outputs[channel][frame] = float( channel * 100 + frame ) + input;
                }
            }
        }
    };
}

int main()
{
    Sink sink;
    const Device out{ "Out", { 44100, 48000, 96000 }, { 64, 128, 256, 512 }, 2 };
    const Device in{ "In", { 48000, 96000 }, { 128, 256 }, 4 };
    NullBackend backend( std::vector<Device>{ out }, std::vector<Device>{ in } );
    printList( backend, false );
    printList( backend, true );
    for( const auto& [name, input] : std::vector<std::pair<std::string, bool>>{ { "Out", false }, { "", false }, { "out", false }, { "missing", false }, { "In", true } } )
    {
        std::cout << "describe " << input << ' ' << hexEncode( name ) << ' ';
        printCaps( backend.describe( name, input ) );
    }

    StreamRequest request;
    auto stream = open( backend, request, sink );
    if( stream )
    {
        auto* null = dynamic_cast<NullStream*>( stream.get() );
        std::cout << "start " << hexEncode( null->start() ) << ' ' << ( backend.playing() != nullptr ) << '\n';
        printRender( *backend.playing() );
        printRender( *backend.playing() );
        stream.reset();
        std::cout << "playing " << ( backend.playing() != nullptr ) << '\n';
    }

    request.output = "Out";
    request.input = "In";
    request.outputChannels = 1;
    request.inputChannels = 3;
    request.rate = 96000;
    request.frames = 256;
    auto second = open( backend, request, sink );
    if( second )
    {
        printRender( *dynamic_cast<NullStream*>( second.get() ) );
    }

    request = StreamRequest{};
    request.outputChannels = 3;
    request.exactChannels = true;
    open( backend, request, sink );
    request = StreamRequest{};
    request.output = "missing";
    open( backend, request, sink );
    request = StreamRequest{};
    request.inputChannels = 1;
    request.input = "missing";
    open( backend, request, sink );
    backend.refuse = []( const std::string& name ) { return name == "Out" ? "refused " + name : std::string(); };
    request = StreamRequest{};
    open( backend, request, sink );
    backend.refuse = nullptr;

    std::cout << "generation " << backend.generation() << '\n';
    backend.change( std::vector<Device>{ { "New", { 96000 }, { 256 }, 1 } } );
    std::cout << "generation " << backend.generation() << '\n';
    printList( backend, false );
    std::cout << "describe " << 0 << ' ' << hexEncode( "Out" ) << ' ';
    printCaps( backend.describe( "Out", false ) );
    std::cout << "describe " << 0 << ' ' << hexEncode( "New" ) << ' ';
    printCaps( backend.describe( "New", false ) );

    backend.setMidi( std::vector<MidiPortInfo>{ { "in-id", "In MIDI" } }, std::vector<MidiPortInfo>{ { "out-id", "Out MIDI" } } );
    std::cout << "midi-generation " << backend.midiGeneration() << '\n';
    std::cout << "midi-ports " << backend.midiPorts( true ).size() << ' ' << backend.midiPorts( false ).size() << '\n';
    std::vector<uint8_t> received;
    std::string midiError;
    auto input = backend.openMidiInput( "in-id", [&]( const uint8_t* bytes, size_t size ) { received.insert( received.end(), bytes, bytes + size ); }, midiError );
    auto output = backend.openMidiOutput( "out-id", midiError );
    backend.feed( "in-id", { 0x90, 0x3c, 0x40 } );
    backend.feed( "unknown", { 0xff } );
    output->send( std::vector<uint8_t>{ 0xf8, 0x00 }.data(), 2 );
    std::cout << "received " << hexBytes( received ) << '\n';
    const auto sent = backend.sent();
    std::cout << "sent " << sent.size();
    for( const auto& message : sent ) std::cout << ' ' << hexEncode( message.identifier ) << ' ' << hexBytes( message.bytes );
    std::cout << '\n';
    input.reset();
    backend.feed( "in-id", { 0x80 } );
    std::cout << "received-after-close " << hexBytes( received ) << '\n';

    NullBackend emptyName( std::vector<Device>{ { "", { 48000 }, { 128 }, 1 } } );
    request = StreamRequest{};
    auto empty = open( emptyName, request, sink );
    if( empty ) printRender( *dynamic_cast<NullStream*>( empty.get() ) );

    NullBackend degenerate( std::vector<Device>{ { "ZeroRate", { 0.0 }, { 128 }, 1 }, { "NoChannels", { 48000 }, { 128 }, 0 } } );
    request = StreamRequest{};
    request.output = "ZeroRate";
    auto zeroRate = open( degenerate, request, sink );
    if( zeroRate ) printRender( *dynamic_cast<NullStream*>( zeroRate.get() ) );
    request.output = "NoChannels";
    open( degenerate, request, sink );
    NullBackend paced( std::vector<Device>{ { "Paced", { 48000 }, { 2 }, 1 } }, std::vector<Device>{}, true );
    request = StreamRequest{};
    request.output = "Paced";
    std::string pacedError;
    auto pacedStream = paced.open( request, sink, pacedError );
    if( pacedStream )
    {
        auto* pacedNull = dynamic_cast<NullStream*>( pacedStream.get() );
        pacedNull->start();
        auto* playing = paced.playing();
        playing->freeze();
        playing->render();
        std::cout << "paced-freeze";
        for( uint32_t frame = 0; frame < playing->info().frames; ++frame )
            std::cout << ' ' << floatBits( playing->output( 0 )[frame] );
        std::cout << '\n';
    }
    return 0;
}
