// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// The engine on the Rust control layer (OSCAIRN_CONTROL=rust, RFC 0049 step 4): the audio device (AudioEngine's backends and
// channel map) plays the Rust Session, and the Rust LocalServer serves its socket, through oscairn/control_rust.h.
// shortcut: the device as the options and profile give it, no user's choice, stand-in or reopening, no audio inputs, MIDI
// devices, panel, controllers or profile session setup; AudioEngine's, moved here slice by slice (RFC 0049 step 4).
#include "../audio/AudioBackend.h"
#include "../audio/ChannelMap.h"
#include "../audio/ControlLoop.h"
#include "../audio/CpalBackend.h"
#include "../audio/NullBackend.h"
#include "oscairn/control_rust.h"
#include <chrono>
#include <csignal>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <string>

namespace oscairn::host
{
    class RustEngine : private AudioSink
    {
    public:
        RustEngine( const std::string& plugins, AudioConfiguration config, const std::string& worker, const std::string& scan ) : channelMap_( std::move( config ), maxFrames )
        {
            const auto& c = channelMap_.configuration();
            const uint32_t outputs = std::max( ChannelMap::required( c.outputs ), c.deviceChannels );
            StreamRequest request;
            request.outputChannels = outputs;
            request.rate = c.sampleRate;
            request.frames = c.bufferFrames ? c.bufferFrames : 128;
            if( c.nullDevice )
            {
                NullBackend::Device device{ "null", { c.sampleRate ? double( c.sampleRate ) : 48000.0 }, { request.frames }, outputs };
                backend_ = std::make_unique<NullBackend>( std::vector<NullBackend::Device>{ device }, std::vector<NullBackend::Device>{}, true );
                request.output = "null";
            }
            else
            {
                backend_ = makeCpalBackend();
                request.output = c.outputDevice;
            }
            std::string error;
            stream_ = backend_->open( request, *this, error );
            if( !stream_ ) throw std::runtime_error( "no audio output: " + error );
            const auto info = stream_->info();
            char why[512] = "";
            session_ = oscairn_session_new( info.rate, maxFrames, plugins.c_str(), worker.c_str(), scan.c_str(), why, sizeof why );
            if( !session_ ) throw std::runtime_error( std::string( "the session did not start: " ) + why );
            audio_ = oscairn_session_take_audio( session_ );
            server_ = oscairn_server_new();
            if( const auto e = stream_->start(); !e.empty() ) throw std::runtime_error( "the audio output did not start: " + e );
            std::cerr << "oscairn: audio output \"" << info.output << "\", " << info.rate << " Hz, " << info.frames << "-sample buffer (Rust control layer)\n";
        }
        ~RustEngine()
        {
            stream_.reset(); // waits for the callback to end
            oscairn_server_free( server_ );
            oscairn_session_audio_free( audio_ );
            oscairn_session_free( session_ );
        }
        RustEngine( const RustEngine& ) = delete;
        RustEngine& operator=( const RustEngine& ) = delete;

        void listen( const std::string& path )
        {
            char why[512] = "";
            if( !oscairn_server_listen( server_, path.c_str(), why, sizeof why ) ) throw std::runtime_error( why );
            if( !oscairn_server_watch( server_, []( void* self ) { static_cast<RustEngine*>( self )->loop_.wake(); }, this ) ) throw std::runtime_error( "the control socket is not watched" );
        }
        bool adopt( int socket ) { return oscairn_server_adopt( server_, socket ); }
        void setPlaying( bool playing ) { oscairn_session_set_playing( session_, playing ); }

        /// Until `stopping`: the requests answered as they come, and service() then what changed sent every 5 ms (Pump's and
        /// AudioEngine::run's loop). A managed engine stops when its UIs released it. Returns the exit status.
        int run( volatile std::sig_atomic_t& stopping, bool managed )
        {
            loop_.run( [&] { return stopping != 0; }, std::chrono::milliseconds( 5 ), [this] { poll(); }, [this, &stopping, managed] {
                char why[512] = "";
                if( !oscairn_session_service( session_, why, sizeof why ) && lastFailure_ != why ) std::cerr << "oscairn-engine: " << ( lastFailure_ = why ) << '\n';
                poll();
                if( managed && oscairn_server_released( server_ ) ) stopping = 1;
            } );
            return 0;
        }

    private:
        static constexpr uint32_t maxFrames = 512;
        void poll()
        {
            const auto now = std::chrono::duration_cast<std::chrono::nanoseconds>( std::chrono::steady_clock::now().time_since_epoch() ).count();
            oscairn_server_poll( server_, session_, uint64_t( now ) );
        }
        void process( const float* const* inputs, uint32_t numInputs, float* const* outputs, uint32_t numOutputs, uint32_t frames ) override
        {
            channelMap_.process( inputs, numInputs, outputs, numOutputs, frames, [this]( const float* const*, uint32_t, float* const* out, uint32_t channels, uint32_t n, uint32_t ) {
                return oscairn_session_audio_process( audio_, out, channels, n );
            } );
        }
        ChannelMap channelMap_;
        ControlLoop loop_;
        std::unique_ptr<AudioBackend> backend_;
        std::unique_ptr<AudioStream> stream_;
        OscairnSession* session_ = nullptr;
        OscairnSessionAudio* audio_ = nullptr;
        OscairnServer* server_ = nullptr;
        std::string lastFailure_;
    };
}
