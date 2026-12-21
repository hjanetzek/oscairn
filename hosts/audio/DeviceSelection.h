// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// Pure device-selection rules used by AudioEngine. Keeping them here lets the
// Rust port and its C++ oracle call the same statements without opening a device.

#include "AudioBackend.h"
#include "AudioConfiguration.h"
#include "ChannelMap.h"
#include "oscairn/control.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <stdexcept>
#include <string>
#include <vector>

namespace oscairn::host
{
    struct DeviceCandidate
    {
        std::string output, input, source;
    };

    inline bool deviceFixed( const AudioConfiguration& config )
    {
        return config.explicitOutputs || config.nullDevice;
    }

    // AudioEngine.cpp's constructor: user, profile, then default; a fixed or
    // null profile replaces the list with its one device.
    inline std::vector<DeviceCandidate> deviceCandidates( const AudioConfiguration& config, const Control::AudioSetting& choice )
    {
        const auto inputs = config.inputs.empty() ? 0 : std::max( ChannelMap::required( config.inputs ), config.deviceChannels );
        const bool fixed = deviceFixed( config );
        std::vector<DeviceCandidate> candidates;
        if( choice.output || ( choice.input && inputs ) )
            candidates.push_back( { choice.output.value_or( config.outputDevice ), inputs ? choice.input.value_or( config.inputDevice ) : std::string(), "user" } );
        if( !config.outputDevice.empty() || !config.inputDevice.empty() )
            candidates.push_back( { config.outputDevice, config.inputDevice, "profile" } );
        if( !fixed || candidates.empty() ) candidates.push_back( { { }, { }, "default" } );
        if( config.nullDevice ) candidates = { { "null", inputs ? "null" : "", "null" } };
        return candidates;
    }

    // AudioEngine::openStream's StreamRequest construction.
    inline StreamRequest makeStreamRequest( const AudioConfiguration& config, const std::string& output, const std::string& input, double rate, uint32_t frames )
    {
        StreamRequest request;
        request.output = output;
        request.input = input;
        request.inputChannels = config.inputs.empty() ? 0 : std::max( ChannelMap::required( config.inputs ), config.deviceChannels );
        request.outputChannels = std::max( ChannelMap::required( config.outputs ), config.deviceChannels );
        request.exactChannels = config.explicitOutputs || config.deviceChannels > 0;
        request.rate = rate;
        request.frames = frames;
        return request;
    }

    inline const Control::AudioDevice& findDevice( const std::vector<Control::AudioDevice>& list, const std::string& name, const char* what )
    {
        const auto at = std::find_if( list.begin(), list.end(), [&]( const auto& device ) { return device.name == name; } );
        if( at == list.end() ) throw std::invalid_argument( std::string( "No audio " ) + what + " is named " + name );
        return *at;
    }

    // AudioEngine::setDevice's validation, before it tries to open anything.
    inline void validateDeviceSetting( const Control::AudioDevices& now, const Control::AudioSetting& setting,
                                       const AudioConfiguration& config, bool fixed )
    {
        if( fixed && ( ( setting.output && *setting.output != now.output ) || ( setting.input && *setting.input != now.input ) ) )
            throw std::invalid_argument( ( config.nullDevice ? "--audio null fixes the audio device: " : "The device profile fixes the audio device: " ) + now.output );
        if( setting.input && config.inputs.empty() ) throw std::invalid_argument( "This engine opens no audio input" );
        const auto& output = findDevice( now.outputs, setting.output.value_or( now.output ), "output" );
        if( setting.input ) findDevice( now.inputs, *setting.input, "input" );
        auto offered = []( const auto& values ) {
            std::string out;
            for( auto value : values ) out += ( out.empty() ? "" : ", " ) + std::to_string( int64_t( value ) );
            return out;
        };
        if( setting.sampleRate && std::none_of( output.sampleRates.begin(), output.sampleRates.end(),
                                                [&]( double rate ) { return std::abs( rate - *setting.sampleRate ) < .5; } ) )
            throw std::invalid_argument( std::to_string( int64_t( *setting.sampleRate ) ) + " Hz is not a sample rate " + output.name + " offers (" + offered( output.sampleRates ) + ")" );
        if( setting.bufferSize && std::find( output.bufferSizes.begin(), output.bufferSizes.end(), *setting.bufferSize ) == output.bufferSizes.end() )
            throw std::invalid_argument( std::to_string( *setting.bufferSize ) + " is not a buffer size " + output.name + " offers (" + offered( output.bufferSizes ) + ")" );
    }
}
