// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// The engine on the Rust control layer (OSCAIRN_CONTROL=rust, RFC 0049 step 4): AudioEngine plays the Rust Session
// (RustSession.h), and the Rust LocalServer serves its socket through oscairn/control_rust.h, as Pump serves the C++ one.
#include "RustSession.h"
#include <chrono>
#include <csignal>
#include <functional>
#include <iostream>
#include <stdexcept>
#include <string>

namespace oscairn::host
{
    class RustServer
    {
    public:
        RustServer( RustSession& session, bool managed, volatile std::sig_atomic_t& stopping ) : session_( session ), managed_( managed ), stopping_( stopping ) {}
        ~RustServer() { oscairn_server_free( server_ ); }
        RustServer( const RustServer& ) = delete;
        RustServer& operator=( const RustServer& ) = delete;

        /// Listens at `path`, `wake` called from the server's thread when a request comes (the main loop then polls).
        void listen( const std::string& path, std::function<void()> wake )
        {
            wake_ = std::move( wake );
            char why[512] = "";
            if( !oscairn_server_listen( server_, path.c_str(), why, sizeof why ) ) throw std::runtime_error( why );
            if( !oscairn_server_watch( server_, []( void* self ) { static_cast<RustServer*>( self )->wake_(); }, this ) ) throw std::runtime_error( "the control socket is not watched" );
        }
        bool adopt( OscairnSocket socket ) { return oscairn_server_adopt( server_, socket ); }
        /// Pump::poll: the requests answered and what changed sent; a managed engine stops when its UIs released it.
        void poll()
        {
            if( stopping_ ) return;
            const auto now = std::chrono::duration_cast<std::chrono::nanoseconds>( std::chrono::steady_clock::now().time_since_epoch() ).count();
            oscairn_server_poll( server_, session_.handle(), uint64_t( now ) );
            if( managed_ && oscairn_server_released( server_ ) ) stopping_ = 1;
        }

    private:
        RustSession& session_;
        bool managed_;
        volatile std::sig_atomic_t& stopping_;
        OscairnServer* server_ = oscairn_server_new();
        std::function<void()> wake_;
    };
}
