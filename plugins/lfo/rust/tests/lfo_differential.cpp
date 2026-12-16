// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Differential test for the Rust port of plugins/lfo/lfo.cpp (issue #452).
//
// Loads the C++ and Rust builds of org.oscairn.lfo through their clap_entry and drives both with the same
// host, scripted inputs and generated hostile inputs. Every output is compared at full precision: descriptor
// and extension tables, parameter info and value texts both ways, note ports, lanes, UI hints, output events
// (header and every param-target field), audio buffers (the LFO has no audio ports, so it must leave the
// host's buffers untouched), and parameter values. LFO has no clap.state extension (both report none), so
// its saved state is the parameter values: the C++ instance's values are saved and loaded into fresh C++
// and Rust instances, which must then give identical output.

#include <clap/clap.h>
#include <oscairn-clap/param-target.h>
#include <oscairn-clap/ui.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <dlfcn.h>
#include <memory>
#include <string>
#include <vector>

namespace
{
    constexpr const char* kPluginId = "org.oscairn.lfo";
    constexpr uint32_t kParamCount = 9;

    int failures = 0;
    int checks = 0;
    int printed = 0;
    int hostile_scenarios = 0;

    struct Trace
    {
        std::vector<unsigned char> bytes;
    };

    void put_u8( Trace& t, uint8_t v ) { t.bytes.push_back( v ); }
    void put_u16( Trace& t, uint16_t v )
    {
        t.bytes.push_back( uint8_t( v ) );
        t.bytes.push_back( uint8_t( v >> 8 ) );
    }
    void put_u32( Trace& t, uint32_t v )
    {
        for( int i = 0; i < 4; ++i ) t.bytes.push_back( uint8_t( v >> ( i * 8 ) ) );
    }
    void put_u64( Trace& t, uint64_t v )
    {
        for( int i = 0; i < 8; ++i ) t.bytes.push_back( uint8_t( v >> ( i * 8 ) ) );
    }
    void put_i16( Trace& t, int16_t v ) { put_u16( t, uint16_t( v ) ); }
    void put_i32( Trace& t, int32_t v ) { put_u32( t, uint32_t( v ) ); }
    void put_f64( Trace& t, double v )
    {
        uint64_t bits = 0;
        std::memcpy( &bits, &v, sizeof bits );
        put_u64( t, bits );
    }
    void put_bytes( Trace& t, const void* p, size_t n )
    {
        const auto* b = static_cast<const unsigned char*>( p );
        t.bytes.insert( t.bytes.end(), b, b + n );
    }
    void put_cstr( Trace& t, const char* s )
    {
        if( !s )
        {
            put_u32( t, 0xffffffffu );
            return;
        }
        const auto n = uint32_t( std::strlen( s ) );
        put_u32( t, n );
        put_bytes( t, s, n );
    }

    void check_trace( const std::string& name, const Trace& cpp, const Trace& rust )
    {
        ++checks;
        if( cpp.bytes == rust.bytes ) return;
        ++failures;
        if( printed++ < 50 )
        {
            size_t at = 0;
            const auto n = std::min( cpp.bytes.size(), rust.bytes.size() );
            while( at < n && cpp.bytes[at] == rust.bytes[at] ) ++at;
            std::printf( "FAIL %s: sizes cpp=%zu rust=%zu, first difference at %zu\n", name.c_str(), cpp.bytes.size(), rust.bytes.size(), at );
            const auto from = at > 8 ? at - 8 : 0;
            const auto to = std::min<size_t>( at + 24, std::max( cpp.bytes.size(), rust.bytes.size() ) );
            std::printf( "  cpp :" );
            for( size_t i = from; i < to && i < cpp.bytes.size(); ++i ) std::printf( " %02x", cpp.bytes[i] );
            std::printf( "\n  rust:" );
            for( size_t i = from; i < to && i < rust.bytes.size(); ++i ) std::printf( " %02x", rust.bytes[i] );
            std::printf( "\n" );
        }
    }

    struct HostConfig
    {
        bool registry_available = true;
        bool query_result = true;
        uint16_t space = 0x1234;
    };

    struct Host
    {
        clap_host_t host{};
        clap_host_event_registry_t registry{};
        HostConfig config;
        uint32_t query_calls = 0;

        explicit Host( HostConfig c ) : config( c )
        {
            host.clap_version = CLAP_VERSION;
            host.host_data = this;
            host.name = "lfo differential";
            host.vendor = "Oscairn tests";
            host.url = "";
            host.version = "0.1.0";
            host.get_extension = get_extension;
            host.request_restart = noop;
            host.request_process = noop;
            host.request_callback = noop;
            registry.query = query;
        }

        static const void* CLAP_ABI get_extension( const clap_host_t* h, const char* id )
        {
            auto& self = *static_cast<Host*>( h->host_data );
            if( id && std::strcmp( id, CLAP_EXT_EVENT_REGISTRY ) == 0 && self.config.registry_available ) return &self.registry;
            return nullptr;
        }
        static bool CLAP_ABI query( const clap_host_t* h, const char* space_name, uint16_t* space_id )
        {
            auto& self = *static_cast<Host*>( h->host_data );
            ++self.query_calls;
            if( !self.config.query_result || !space_name || std::strcmp( space_name, OSCAIRN_EVENT_SPACE_PARAM_TARGET ) != 0 )
            {
                if( space_id ) *space_id = 0xffff;
                return false;
            }
            if( space_id ) *space_id = self.config.space;
            return true;
        }
        static void CLAP_ABI noop( const clap_host_t* ) {}
    };

    struct Module
    {
        void* handle = nullptr;
        const clap_plugin_entry_t* entry = nullptr;
        const clap_plugin_factory_t* factory = nullptr;
    };

    Module load_module( const char* path )
    {
        Module m;
        m.handle = dlopen( path, RTLD_NOW | RTLD_LOCAL );
        if( !m.handle )
        {
            std::fprintf( stderr, "dlopen %s: %s\n", path, dlerror() );
            std::exit( 2 );
        }
        m.entry = static_cast<const clap_plugin_entry_t*>( dlsym( m.handle, "clap_entry" ) );
        if( !m.entry )
        {
            std::fprintf( stderr, "dlsym clap_entry in %s: %s\n", path, dlerror() );
            std::exit( 2 );
        }
        if( !m.entry->init( "" ) )
        {
            std::fprintf( stderr, "%s: clap_entry.init failed\n", path );
            std::exit( 2 );
        }
        m.factory = static_cast<const clap_plugin_factory_t*>( m.entry->get_factory( CLAP_PLUGIN_FACTORY_ID ) );
        if( !m.factory )
        {
            std::fprintf( stderr, "%s: no CLAP_PLUGIN_FACTORY_ID factory\n", path );
            std::exit( 2 );
        }
        return m;
    }

    void unload_module( Module& m )
    {
        if( m.entry ) m.entry->deinit();
        if( m.handle ) dlclose( m.handle );
        m = {};
    }

    struct Instance
    {
        std::unique_ptr<Host> host;
        const clap_plugin_t* p = nullptr;
        const clap_plugin_params_t* params = nullptr;
        const clap_plugin_note_ports_t* note_ports = nullptr;
        const oscairn_plugin_param_target_lanes_t* lanes = nullptr;
        const oscairn_plugin_ui_t* ui = nullptr;
        bool init_ok = false;
    };

    const void* extension( const Instance& in, const char* id )
    {
        return in.p ? in.p->get_extension( in.p, id ) : nullptr;
    }

    Instance create_instance( Module& m, HostConfig cfg )
    {
        Instance in;
        in.host = std::make_unique<Host>( cfg );
        in.p = m.factory->create_plugin( m.factory, &in.host->host, kPluginId );
        if( !in.p )
        {
            std::fprintf( stderr, "create_plugin returned null for %s\n", kPluginId );
            std::exit( 2 );
        }
        in.init_ok = in.p->init( in.p );
        in.params = static_cast<const clap_plugin_params_t*>( extension( in, CLAP_EXT_PARAMS ) );
        in.note_ports = static_cast<const clap_plugin_note_ports_t*>( extension( in, CLAP_EXT_NOTE_PORTS ) );
        in.lanes = static_cast<const oscairn_plugin_param_target_lanes_t*>( extension( in, OSCAIRN_EXT_PARAM_TARGET_LANES ) );
        in.ui = static_cast<const oscairn_plugin_ui_t*>( extension( in, OSCAIRN_EXT_UI ) );
        return in;
    }

    void destroy_instance( Instance& in )
    {
        if( in.p )
        {
            in.p->destroy( in.p );
            in.p = nullptr;
        }
    }

    struct Pair
    {
        Instance cpp;
        Instance rust;
    };

    Pair make_pair( Module& cpp, Module& rust, HostConfig cfg = {} )
    {
        Pair p;
        p.cpp = create_instance( cpp, cfg );
        p.rust = create_instance( rust, cfg );
        return p;
    }

    void destroy_pair( Pair& p )
    {
        destroy_instance( p.cpp );
        destroy_instance( p.rust );
    }

    template <class F>
    void compare_op( const std::string& name, Pair& p, F&& f )
    {
        Trace a, b;
        f( p.cpp, a );
        f( p.rust, b );
        check_trace( name, a, b );
    }

    void trace_descriptor( Trace& t, const clap_plugin_descriptor_t* d )
    {
        if( !d )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        put_u32( t, d->clap_version.major );
        put_u32( t, d->clap_version.minor );
        put_u32( t, d->clap_version.revision );
        put_cstr( t, d->id );
        put_cstr( t, d->name );
        put_cstr( t, d->vendor );
        put_cstr( t, d->url );
        put_cstr( t, d->manual_url );
        put_cstr( t, d->support_url );
        put_cstr( t, d->version );
        put_cstr( t, d->description );
        if( !d->features )
        {
            put_u32( t, 0xffffffffu );
            return;
        }
        uint32_t n = 0;
        while( n < 64 && d->features[n] ) ++n;
        put_u32( t, n );
        for( uint32_t i = 0; i < n; ++i ) put_cstr( t, d->features[i] );
    }

    void trace_callbacks( Trace& t, const Instance& in )
    {
        put_u8( t, in.p->desc != nullptr );
        put_u8( t, in.p->plugin_data != nullptr );
        put_u8( t, in.p->init != nullptr );
        put_u8( t, in.p->destroy != nullptr );
        put_u8( t, in.p->activate != nullptr );
        put_u8( t, in.p->deactivate != nullptr );
        put_u8( t, in.p->start_processing != nullptr );
        put_u8( t, in.p->stop_processing != nullptr );
        put_u8( t, in.p->reset != nullptr );
        put_u8( t, in.p->process != nullptr );
        put_u8( t, in.p->get_extension != nullptr );
        put_u8( t, in.p->on_main_thread != nullptr );
    }

    void trace_extensions( Trace& t, const Instance& in )
    {
        static const char* const ids[] = {
            CLAP_EXT_PARAMS,
            CLAP_EXT_NOTE_PORTS,
            OSCAIRN_EXT_PARAM_TARGET_LANES,
            OSCAIRN_EXT_UI,
            CLAP_EXT_STATE,
            "clap.audio-ports",
            "clap.latency",
            "oscairn.unknown",
        };
        for( const auto* id : ids ) put_u8( t, extension( in, id ) != nullptr );
    }

    void trace_init( Trace& t, const Instance& in )
    {
        put_u8( t, in.init_ok );
        put_u32( t, in.host->query_calls );
        put_u8( t, in.params != nullptr );
        put_u8( t, in.note_ports != nullptr );
        put_u8( t, in.lanes != nullptr );
        put_u8( t, in.ui != nullptr );
        trace_callbacks( t, in );
        trace_extensions( t, in );
        trace_descriptor( t, in.p->desc );
    }

    void trace_factory( const Module& m, Trace& t )
    {
        if( !m.factory )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        put_u32( t, m.factory->get_plugin_count( m.factory ) );
        for( uint32_t i = 0; i < 3; ++i ) trace_descriptor( t, m.factory->get_plugin_descriptor( m.factory, i ) );
        Host h( HostConfig{} );
        const auto* bad = m.factory->create_plugin( m.factory, &h.host, "not.this.plugin" );
        put_u8( t, bad != nullptr );
        if( bad ) bad->destroy( bad );
    }

    // ---- Events and the host's lists -------------------------------------------------------------------------

    struct alignas( 16 ) Event
    {
        uint8_t bytes[256]{};
    };

    Event make_param( uint32_t time, uint32_t id, double value, uint32_t size = sizeof( clap_event_param_value_t ),
                      uint16_t space = CLAP_CORE_EVENT_SPACE_ID, uint16_t type = CLAP_EVENT_PARAM_VALUE, uint32_t flags = 0 )
    {
        Event e;
        clap_event_param_value_t p{};
        p.header.size = size;
        p.header.time = time;
        p.header.space_id = space;
        p.header.type = type;
        p.header.flags = flags;
        p.param_id = id;
        p.cookie = nullptr;
        p.note_id = -1;
        p.port_index = -1;
        p.channel = -1;
        p.key = -1;
        p.value = value;
        std::memcpy( e.bytes, &p, sizeof p );
        return e;
    }

    Event make_note( uint32_t time, uint16_t type, int32_t id, int16_t key, double velocity, uint32_t size = sizeof( clap_event_note_t ),
                     uint16_t space = CLAP_CORE_EVENT_SPACE_ID, uint32_t flags = 0 )
    {
        Event e;
        clap_event_note_t n{};
        n.header.size = size;
        n.header.time = time;
        n.header.space_id = space;
        n.header.type = type;
        n.header.flags = flags;
        n.note_id = id;
        n.port_index = 0;
        n.channel = 0;
        n.key = key;
        n.velocity = velocity;
        std::memcpy( e.bytes, &n, sizeof n );
        return e;
    }

    Event make_midi( uint32_t time, uint8_t a, uint8_t b, uint8_t c, uint16_t space = CLAP_CORE_EVENT_SPACE_ID, uint32_t flags = 0 )
    {
        Event e;
        clap_event_midi_t m{};
        m.header.size = sizeof m;
        m.header.time = time;
        m.header.space_id = space;
        m.header.type = CLAP_EVENT_MIDI;
        m.header.flags = flags;
        m.port_index = 0;
        m.data[0] = a;
        m.data[1] = b;
        m.data[2] = c;
        std::memcpy( e.bytes, &m, sizeof m );
        return e;
    }

    Event make_unknown( uint32_t time, uint16_t type, uint16_t space, uint32_t size, uint8_t fill )
    {
        Event e;
        clap_event_header_t h{};
        h.size = size;
        h.time = time;
        h.space_id = space;
        h.type = type;
        h.flags = 0;
        std::memcpy( e.bytes, &h, sizeof h );
        for( size_t i = sizeof h; i < sizeof e.bytes; ++i ) e.bytes[i] = fill;
        return e;
    }

    struct InputList
    {
        const std::vector<Event>* events = nullptr;
    };

    uint32_t CLAP_ABI input_size( const clap_input_events_t* list )
    {
        return uint32_t( static_cast<const InputList*>( list->ctx )->events->size() );
    }

    const clap_event_header_t* CLAP_ABI input_get( const clap_input_events_t* list, uint32_t index )
    {
        const auto& events = *static_cast<const InputList*>( list->ctx )->events;
        if( index >= events.size() ) return nullptr;
        return reinterpret_cast<const clap_event_header_t*>( events[index].bytes );
    }

    struct OutAttempt
    {
        bool accepted = false;
        uint32_t size = 0;
        std::vector<uint8_t> raw;
    };

    struct OutputList
    {
        uint32_t capacity = 1000000;
        uint32_t accepted = 0;
        std::vector<OutAttempt> attempts;
    };

    bool CLAP_ABI output_push( const clap_output_events_t* list, const clap_event_header_t* event )
    {
        auto& out = *static_cast<OutputList*>( list->ctx );
        OutAttempt a;
        a.size = event ? event->size : 0;
        a.accepted = event && out.accepted < out.capacity;
        if( a.accepted ) ++out.accepted;
        if( event && event->size <= 1024 )
        {
            const auto* bytes = reinterpret_cast<const uint8_t*>( event );
            a.raw.assign( bytes, bytes + event->size );
        }
        out.attempts.push_back( std::move( a ) );
        return out.attempts.back().accepted;
    }

    struct Block
    {
        uint32_t frames = 64;
        bool transport = false;
        clap_event_transport_t tr{};
        std::vector<Event> events;
        uint32_t out_capacity = 1000000;
        bool audio = true;
        uint32_t audio_seed = 1;
        int64_t steady_time = -1;
    };

    clap_event_transport_t make_transport( uint32_t flags, double tempo, int64_t beats )
    {
        clap_event_transport_t t{};
        t.flags = flags;
        t.tempo = tempo;
        t.song_pos_beats = beats;
        return t;
    }

    uint64_t next_rng( uint64_t& state )
    {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        return state;
    }

    void trace_output_attempt( Trace& t, const OutAttempt& a )
    {
        put_u8( t, a.accepted ? 1 : 0 );
        if( a.raw.size() < sizeof( clap_event_header_t ) )
        {
            put_u32( t, 0xffffffffu );
            put_u32( t, a.size );
            put_bytes( t, a.raw.data(), a.raw.size() );
            return;
        }
        clap_event_header_t h{};
        std::memcpy( &h, a.raw.data(), sizeof h );
        put_u32( t, h.size );
        put_u32( t, h.time );
        put_u16( t, h.space_id );
        put_u16( t, h.type );
        put_u32( t, h.flags );
        if( h.type == OSCAIRN_EVENT_PARAM_TARGET && a.raw.size() >= sizeof( oscairn_event_param_target_t ) )
        {
            oscairn_event_param_target_t e{};
            std::memcpy( &e, a.raw.data(), sizeof e );
            put_u32( t, e.lane );
            put_u32( t, e.mode );
            put_i32( t, e.note_id );
            put_i16( t, e.port_index );
            put_i16( t, e.channel );
            put_i16( t, e.key );
            put_f64( t, e.value );
        }
        else if( a.raw.size() > sizeof h )
        {
            put_u32( t, uint32_t( a.raw.size() - sizeof h ) );
            put_bytes( t, a.raw.data() + sizeof h, a.raw.size() - sizeof h );
        }
    }

    void trace_values( Trace& t, const Instance& in )
    {
        if( !in.params )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        for( uint32_t id = 0; id <= kParamCount + 1; ++id )
        {
            double v = 0;
            uint64_t sentinel = 0x5a5a5a5a5a5a5a5aULL;
            std::memcpy( &v, &sentinel, 8 );
            const bool ok = in.params->get_value( in.p, id, &v );
            put_u8( t, ok ? 1 : 0 );
            put_f64( t, v );
        }
    }

    void process_block( Instance& in, Trace& t, const Block& b )
    {
        InputList il{ &b.events };
        clap_input_events_t in_list{};
        in_list.ctx = &il;
        in_list.size = input_size;
        in_list.get = input_get;

        OutputList ol;
        ol.capacity = b.out_capacity;
        clap_output_events_t out_list{};
        out_list.ctx = &ol;
        out_list.try_push = output_push;

        std::vector<float> ich0, ich1, och0, och1;
        clap_audio_buffer_t ai{}, ao{};
        float* in_ptrs[2] = { nullptr, nullptr };
        float* out_ptrs[2] = { nullptr, nullptr };
        if( b.audio )
        {
            ich0.resize( b.frames );
            ich1.resize( b.frames );
            och0.resize( b.frames );
            och1.resize( b.frames );
            uint64_t rng = 0x9e3779b97f4a7c15ULL ^ ( uint64_t( b.audio_seed ) << 32 ) ^ b.frames;
            for( uint32_t i = 0; i < b.frames; ++i )
            {
                uint32_t bits = uint32_t( next_rng( rng ) );
                std::memcpy( &ich0[i], &bits, 4 );
                bits = uint32_t( next_rng( rng ) );
                std::memcpy( &ich1[i], &bits, 4 );
                bits = uint32_t( next_rng( rng ) );
                std::memcpy( &och0[i], &bits, 4 );
                bits = uint32_t( next_rng( rng ) );
                std::memcpy( &och1[i], &bits, 4 );
            }
            in_ptrs[0] = ich0.data();
            in_ptrs[1] = ich1.data();
            out_ptrs[0] = och0.data();
            out_ptrs[1] = och1.data();
            ai.data32 = in_ptrs;
            ai.channel_count = 2;
            ao.data32 = out_ptrs;
            ao.channel_count = 2;
        }

        clap_process_t proc{};
        proc.steady_time = b.steady_time;
        proc.frames_count = b.frames;
        proc.transport = b.transport ? &b.tr : nullptr;
        if( b.audio )
        {
            proc.audio_inputs = &ai;
            proc.audio_outputs = &ao;
            proc.audio_inputs_count = 1;
            proc.audio_outputs_count = 1;
        }
        proc.in_events = &in_list;
        proc.out_events = &out_list;

        const auto status = in.p->process( in.p, &proc );
        put_u32( t, uint32_t( status ) );
        put_u32( t, uint32_t( ol.attempts.size() ) );
        for( const auto& a : ol.attempts ) trace_output_attempt( t, a );

        put_u8( t, b.audio ? 1 : 0 );
        if( b.audio )
        {
            for( const auto* ch : { &och0, &och1 } )
                for( float f : *ch )
                {
                    uint32_t bits = 0;
                    std::memcpy( &bits, &f, 4 );
                    put_u32( t, bits );
                }
            for( const auto* ch : { &ich0, &ich1 } )
                for( float f : *ch )
                {
                    uint32_t bits = 0;
                    std::memcpy( &bits, &f, 4 );
                    put_u32( t, bits );
                }
        }
        trace_values( t, in );
    }

    void compare_block( Pair& p, const std::string& name, const Block& block )
    {
        Trace a, b;
        process_block( p.cpp, a, block );
        process_block( p.rust, b, block );
        check_trace( name, a, b );
    }

    void flush_events( Instance& in, Trace& t, const std::vector<Event>& events )
    {
        InputList il{ &events };
        clap_input_events_t in_list{};
        in_list.ctx = &il;
        in_list.size = input_size;
        in_list.get = input_get;
        OutputList ol;
        clap_output_events_t out_list{};
        out_list.ctx = &ol;
        out_list.try_push = output_push;
        in.params->flush( in.p, &in_list, &out_list );
        trace_values( t, in );
    }

    // ---- Metadata -------------------------------------------------------------------------------------------

    void trace_params_metadata( Instance& in, Trace& t )
    {
        if( !in.params )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        put_u32( t, in.params->count( in.p ) );
        for( uint32_t i = 0; i <= kParamCount + 1; ++i )
        {
            clap_param_info_t info;
            std::memset( &info, 0xa5, sizeof info );
            const bool ok = in.params->get_info( in.p, i, &info );
            put_u8( t, ok ? 1 : 0 );
            if( !ok ) continue;
            put_u32( t, info.id );
            put_u32( t, info.flags );
            put_u8( t, info.cookie == nullptr ? 1 : 0 );
            put_f64( t, info.min_value );
            put_f64( t, info.max_value );
            put_f64( t, info.default_value );
            put_bytes( t, info.name, sizeof info.name );
            put_bytes( t, info.module, sizeof info.module );
        }
    }

    void trace_params_text( Instance& in, Trace& t )
    {
        if( !in.params )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        static const double values[] = {
            0.0, 1.0, 0.5, 0.25, 0.75, 0.4, 1.5, -1.0, 2.0, 7.0, 99.0, -0.0,
            1e300, -1e300, std::nan( "" ), INFINITY, -INFINITY,
        };
        static const uint32_t capacities[] = { 0, 1, 2, 3, 4, 5, 6, 7, 8, 16, 64, 256 };
        for( uint32_t id = 0; id <= kParamCount + 1; ++id )
        {
            // C++ lfo.cpp toText (line 231) casts max(0, round(value)) to size_t for list parameters:
            // a finite value past SIZE_MAX is undefined behavior (x86_64 GCC casts it to 0, aarch64 to
            // SIZE_MAX; Rust saturates). Do not compare that input; every other value is compared.
            const bool list = id == 2 || id == 3 || id == 4 || id == 7 || id == 8 || id == 9;
            for( double v : values )
            {
                if( list && v > double( std::numeric_limits<size_t>::max() ) ) continue;
                for( uint32_t cap : capacities )
                {
                    char buffer[256];
                    std::memset( buffer, 0xa5, sizeof buffer );
                    const bool ok = in.params->value_to_text( in.p, id, v, buffer, cap );
                    put_u8( t, ok ? 1 : 0 );
                    put_bytes( t, buffer, sizeof buffer );
                }
            }
            const bool ok = in.params->value_to_text( in.p, id, 0.5, nullptr, 0 );
            put_u8( t, ok ? 1 : 0 );
        }
    }

    void trace_params_from_text( Instance& in, Trace& t )
    {
        if( !in.params )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        static const char* const strings[] = {
            "Sine", "sine", "SINE", "Triangle", "Saw", "Square", "Sample and hold", "sample and hold",
            "Free", "Synced", "Off", "On", "Bipolar", "Unipolar", "Modulate", "Set",
            "4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16", "1/32",
            "0", "0.5", "1", "-1", "2", "7", "100", "50%", " 50 ", "50 %", "+0.5", "1e2",
            "nan", "NaN", "inf", "-inf", "0x1p2", "1,5", "", " ", "Sine ", "Sine\n",
            "garbage", "12abc", "0.5abc", "  0.25  ", "-0.0", "1e309", "-1e309",
            "1 Hz", "1.00 Hz", "0.01 Hz", "1357 Hz", "0.009 Hz", "1357.1 Hz", "12.5Hz", "360°", "180 deg",
            "\t50", "50\t", "50\n", "+50%", "50 %", "  +50%", "infinity", "INF", "1e308",
        };
        for( uint32_t id = 0; id <= kParamCount + 1; ++id )
        {
            for( const char* s : strings )
            {
                double out = 0;
                uint64_t sentinel = 0x123456789abcdef0ULL;
                std::memcpy( &out, &sentinel, 8 );
                const bool ok = in.params->text_to_value( in.p, id, s, &out );
                put_u8( t, ok ? 1 : 0 );
                put_f64( t, out );
            }
        }
    }

    void trace_note_ports( Instance& in, Trace& t )
    {
        if( !in.note_ports )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        put_u32( t, in.note_ports->count( in.p, true ) );
        put_u32( t, in.note_ports->count( in.p, false ) );
        for( bool input : { true, false } )
            for( uint32_t i = 0; i < 3; ++i )
            {
                clap_note_port_info_t info;
                std::memset( &info, 0xa5, sizeof info );
                const bool ok = in.note_ports->get( in.p, i, input, &info );
                put_u8( t, ok ? 1 : 0 );
                if( !ok ) continue;
                put_u32( t, info.id );
                put_u32( t, info.supported_dialects );
                put_u32( t, info.preferred_dialect );
                put_bytes( t, info.name, sizeof info.name );
            }
    }

    void trace_lanes( Instance& in, Trace& t )
    {
        if( !in.lanes )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        put_u32( t, in.lanes->count( in.p ) );
        for( uint32_t i = 0; i < 3; ++i )
        {
            oscairn_param_target_lane_info_t info;
            std::memset( &info, 0xa5, sizeof info );
            const bool ok = in.lanes->get( in.p, i, &info );
            put_u8( t, ok ? 1 : 0 );
            if( !ok ) continue;
            put_u32( t, info.lane );
            put_bytes( t, info.name, sizeof info.name );
        }
    }

    void trace_ui( Instance& in, Trace& t )
    {
        if( !in.ui )
        {
            put_u8( t, 0 );
            return;
        }
        put_u8( t, 1 );
        put_u8( t, in.ui->param_hint != nullptr );
        put_u8( t, in.ui->algorithm != nullptr );
        put_u8( t, in.ui->seconds != nullptr );
        put_u8( t, in.ui->tab_count != nullptr );
        put_u8( t, in.ui->tab != nullptr );
        put_u8( t, in.ui->param_tab != nullptr );
        put_u8( t, in.ui->value_icon != nullptr );
        for( uint32_t id = 0; id <= kParamCount + 1; ++id )
        {
            oscairn_param_hint_t h;
            std::memset( &h, 0xa5, sizeof h );
            const bool ok = in.ui->param_hint( in.p, id, &h );
            put_u8( t, ok ? 1 : 0 );
            if( ok ) put_bytes( t, &h, sizeof h );
        }
    }

    // ---- Scripted coverage ----------------------------------------------------------------------------------

    struct Params
    {
        double rate = 0.0;
        double sync = 0.0;
        double division = 4.0;
        double shape = 0.0;
        double depth = 1.0;
        double phase = 0.0;
        double retrigger = 0.0;
        double polarity = 0.0;
        double mode = 0.0;
    };

    std::vector<Event> param_events( const Params& p, uint32_t time = 0 )
    {
        return {
            make_param( time, 1, p.rate ),
            make_param( time, 2, p.sync ),
            make_param( time, 3, p.division ),
            make_param( time, 4, p.shape ),
            make_param( time, 5, p.depth ),
            make_param( time, 6, p.phase ),
            make_param( time, 7, p.retrigger ),
            make_param( time, 8, p.polarity ),
            make_param( time, 9, p.mode ),
        };
    }

    void test_metadata( Module& cm, Module& rm )
    {
        Pair p = make_pair( cm, rm );
        compare_op( "init metadata", p, []( Instance& in, Trace& t ) { trace_init( t, in ); } );

        Trace fa, fb;
        trace_factory( cm, fa );
        trace_factory( rm, fb );
        check_trace( "factory", fa, fb );

        compare_op( "params metadata", p, []( Instance& in, Trace& t ) { trace_params_metadata( in, t ); } );
        compare_op( "params text", p, []( Instance& in, Trace& t ) { trace_params_text( in, t ); } );
        compare_op( "params from text", p, []( Instance& in, Trace& t ) { trace_params_from_text( in, t ); } );
        compare_op( "note ports", p, []( Instance& in, Trace& t ) { trace_note_ports( in, t ); } );
        compare_op( "lanes", p, []( Instance& in, Trace& t ) { trace_lanes( in, t ); } );
        compare_op( "ui", p, []( Instance& in, Trace& t ) { trace_ui( in, t ); } );

        // Flush: empty, every parameter, hostile values, malformed events, and a long list.
        std::vector<std::vector<Event>> flushes;
        flushes.push_back( {} );
        flushes.push_back( param_events( Params{ 0.5, 1.0, 7.0, 4.0, 0.25, 1.0, 1.0, 1.0, 1.0 } ) );
        flushes.push_back( {
            make_param( 0, 0, 1.0 ),
            make_param( 0, 1, -1.0 ),
            make_param( 0, 1, 2.0 ),
            make_param( 0, 1, std::nan( "" ) ),
            make_param( 0, 1, INFINITY ),
            make_param( 0, 1, -INFINITY ),
            make_param( 0, 2, 1e300 ),
            make_param( 0, 3, -1e300 ),
            make_param( 0, 4, 99.0 ),
            make_param( 0, 5, -0.0 ),
            make_param( 0, 6, 0.5 ),
            make_param( 0, 7, 1.0 ),
            make_param( 0, 8, 0.25 ),
            make_param( 0, 9, 0.75 ),
            make_param( 0, 10, 0.5 ),
            make_param( 0, 100, 0.5 ),
            make_param( 0, 1, 0.5, 0 ),
            make_param( 0, 1, 0.5, sizeof( clap_event_header_t ) ),
            make_param( 0, 1, 0.5, sizeof( clap_event_param_value_t ) - 1 ),
            make_param( 0, 1, 0.5, sizeof( clap_event_param_value_t ) + 1 ),
            make_param( 0, 1, 0.5, sizeof( clap_event_param_value_t ), 1 ),
            make_param( 0, 1, 0.5, sizeof( clap_event_param_value_t ), CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_MOD ),
            make_note( 0, CLAP_EVENT_NOTE_ON, 1, 60, 1.0 ),
            make_midi( 0, 0x90, 60, 100 ),
        } );
        {
            std::vector<Event> long_list;
            uint64_t rng = 0xfeedfacecafebeefULL;
            static const double vals[] = { 0.0, 0.5, 1.0, 7.0, -1.0, 2.0, std::nan( "" ), INFINITY, 1e300 };
            for( int i = 0; i < 1000; ++i )
            {
                const auto id = uint32_t( next_rng( rng ) % 12 );
                const auto v = vals[next_rng( rng ) % ( sizeof vals / sizeof vals[0] )];
                long_list.push_back( make_param( uint32_t( i ), id, v ) );
            }
            flushes.push_back( std::move( long_list ) );
        }
        for( size_t i = 0; i < flushes.size(); ++i )
        {
            compare_op( "flush " + std::to_string( i ), p, [&]( Instance& in, Trace& t ) { flush_events( in, t, flushes[i] ); } );
        }
        destroy_pair( p );
    }

    void test_activation( Module& cm, Module& rm )
    {
        static const double rates[] = {
            std::nan( "" ), INFINITY, -INFINITY, 0.0, 7999.999, -8000.0, 1e300, 8000.0, 44100.0, 48000.0, 96000.0,
        };
        for( double rate : rates )
        {
            Pair p = make_pair( cm, rm );
            const bool cpp_ok = p.cpp.p->activate( p.cpp.p, rate, 1, 4096 );
            const bool rust_ok = p.rust.p->activate( p.rust.p, rate, 1, 4096 );
            Trace a, b;
            put_u8( a, cpp_ok ? 1 : 0 );
            put_u8( b, rust_ok ? 1 : 0 );
            check_trace( "activate " + std::to_string( rate ), a, b );
            if( cpp_ok && rust_ok )
            {
                compare_op( "start_processing " + std::to_string( rate ), p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                Block block;
                block.frames = 64;
                block.events = param_events( Params{ 0.5, 0.0, 4.0, 2.0, 1.0, 0.25, 0.0, 0.0, 0.0 } );
                compare_block( p, "activate block " + std::to_string( rate ), block );
                p.cpp.p->stop_processing( p.cpp.p );
                p.rust.p->stop_processing( p.rust.p );
                p.cpp.p->deactivate( p.cpp.p );
                p.rust.p->deactivate( p.rust.p );
            }
            destroy_pair( p );
        }
    }

    void test_modes( Module& cm, Module& rm )
    {
        static const double rates[] = { 44100.0, 48000.0, 96000.0 };
        static const double rate_values[] = { 0.0, 0.25, 0.5, 0.75, 1.0 };
        static const double depths[] = { 0.0, 0.5, 1.0 };
        static const double phases[] = { 0.0, 0.25, 0.5, 0.75, 1.0 };
        int index = 0;
        for( double sr : rates )
            for( int shape = 0; shape < 5; ++shape )
                for( int polarity = 0; polarity < 2; ++polarity )
                    for( int mode = 0; mode < 2; ++mode )
                    {
                        Pair p = make_pair( cm, rm );
                        compare_op( "activate mode", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
                        compare_op( "start mode", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                        Params ps;
                        ps.rate = rate_values[index % 5];
                        ps.shape = shape;
                        ps.depth = depths[index % 3];
                        ps.phase = phases[index % 5];
                        ps.polarity = polarity;
                        ps.mode = mode;
                        const std::string tag = "mode " + std::to_string( index );
                        {
                            Block b;
                            b.frames = 64;
                            b.events = param_events( ps, 0 );
                            // Same-sample duplicate and late events; all processed before the next sample.
                            b.events.push_back( make_param( 0, 1, ps.rate ) );
                            b.events.push_back( make_param( 16, 5, 1.0 - ps.depth ) );
                            compare_block( p, tag + " 64", b );
                        }
                        {
                            Block b;
                            b.frames = 1;
                            compare_block( p, tag + " 1", b );
                        }
                        {
                            Block b;
                            b.frames = 17;
                            compare_block( p, tag + " 17", b );
                        }
                        {
                            Block b;
                            b.frames = 64;
                            compare_block( p, tag + " 64b", b );
                        }
                        p.cpp.p->stop_processing( p.cpp.p );
                        p.rust.p->stop_processing( p.rust.p );
                        p.cpp.p->deactivate( p.cpp.p );
                        p.rust.p->deactivate( p.rust.p );
                        destroy_pair( p );
                        ++index;
                    }

        // Synced: every division, tempo and transport state.
        static const double tempos[] = { 60.0, 120.0, 145.5, 240.0 };
        static const int64_t beat_positions[] = {
            0, CLAP_BEATTIME_FACTOR / 2, 4 * CLAP_BEATTIME_FACTOR, -2 * CLAP_BEATTIME_FACTOR,
        };
        for( double sr : rates )
            for( int division = 0; division < 8; ++division )
            {
                Pair p = make_pair( cm, rm );
                compare_op( "activate synced", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
                compare_op( "start synced", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                Params ps;
                ps.sync = 1.0;
                ps.division = double( division );
                ps.shape = double( division % 5 );
                ps.depth = 1.0;
                ps.phase = double( division ) * 0.125;
                ps.polarity = double( division % 2 );
                ps.mode = double( ( division / 2 ) % 2 );
                ps.rate = 0.5;
                const std::string tag = "synced " + std::to_string( division );
                {
                    Block b;
                    b.frames = 64;
                    b.events = param_events( ps, 0 );
                    b.transport = true;
                    b.tr = make_transport( CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING,
                                           tempos[division % 4], beat_positions[division % 4] );
                    compare_block( p, tag + " 64", b );
                }
                {
                    Block b;
                    b.frames = 17;
                    b.transport = true;
                    b.tr = make_transport( CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING,
                                           tempos[( division + 1 ) % 4], beat_positions[( division + 1 ) % 4] );
                    compare_block( p, tag + " 17", b );
                }
                {
                    Block b;
                    b.frames = 1;
                    b.transport = true;
                    b.tr = make_transport( CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE, 120.0, 0 );
                    compare_block( p, tag + " 1 stopped", b );
                }
                p.cpp.p->stop_processing( p.cpp.p );
                p.rust.p->stop_processing( p.rust.p );
                p.cpp.p->deactivate( p.cpp.p );
                p.rust.p->deactivate( p.rust.p );
                destroy_pair( p );
            }

        // Transport variants: null, flags, invalid and extreme tempo/position.
        {
            Pair p = make_pair( cm, rm );
            compare_op( "activate transport", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
            compare_op( "start transport", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
            Params ps;
            ps.sync = 1.0;
            ps.division = 3.0;
            ps.shape = 1.0;
            ps.phase = 0.3;
            Block first;
            first.frames = 64;
            first.events = param_events( ps, 0 );
            compare_block( p, "transport null", first );
            struct TV
            {
                uint32_t flags;
                double tempo;
                int64_t beats;
            };
            static const TV variants[] = {
                { 0, 120.0, 0 },
                { CLAP_TRANSPORT_HAS_TEMPO, 90.0, 0 },
                { CLAP_TRANSPORT_HAS_BEATS_TIMELINE, 90.0, 0 },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 90.0, CLAP_BEATTIME_FACTOR },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, std::nan( "" ), 0 },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, INFINITY, 0 },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 0.0, 0 },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 0.5, 0 },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 1.0, 0 },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 120.0, -CLAP_BEATTIME_FACTOR },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 120.0, INT64_MIN },
                { CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING, 120.0, INT64_MAX },
            };
            for( size_t i = 0; i < sizeof variants / sizeof variants[0]; ++i )
            {
                Block b;
                b.frames = ( i % 3 == 0 ) ? 1 : ( i % 3 == 1 ) ? 17 : 64;
                b.transport = true;
                b.tr = make_transport( variants[i].flags, variants[i].tempo, variants[i].beats );
                compare_block( p, "transport variant " + std::to_string( i ), b );
            }
            p.cpp.p->stop_processing( p.cpp.p );
            p.rust.p->stop_processing( p.rust.p );
            p.cpp.p->deactivate( p.cpp.p );
            p.rust.p->deactivate( p.rust.p );
            destroy_pair( p );
        }

        // Synced with a tempo between 0 and 1: C++ defaults any tempo below 1 to 120 (lfo.cpp line 148).
        // Long blocks reach the 32-sample points, where both the beat-derived phase and the integrated
        // rate show the tempo.
        static const double slow_tempos[] = { 0.5, 0.999999 };
        for( double sr : rates )
            for( double tempo : slow_tempos )
                for( bool playing : { false, true } )
                    for( int division = 0; division < 8; ++division )
                    {
                        Pair p = make_pair( cm, rm );
                        compare_op( "activate slow tempo", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
                        compare_op( "start slow tempo", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                        Params ps;
                        ps.sync = 1.0;
                        ps.division = double( division );
                        ps.shape = double( division % 5 );
                        ps.depth = 1.0;
                        ps.phase = 0.3;
                        ps.rate = 0.5;
                        const std::string tag = "synced tempo " + std::to_string( sr ) + " " + std::to_string( tempo ) + " " + std::to_string( playing ) + " " + std::to_string( division );
                        const uint32_t flags = CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | ( playing ? CLAP_TRANSPORT_IS_PLAYING : 0 );
                        {
                            Block b;
                            b.frames = 128;
                            b.events = param_events( ps, 0 );
                            b.transport = true;
                            b.tr = make_transport( flags, tempo, 0 );
                            compare_block( p, tag + " 128", b );
                        }
                        {
                            Block b;
                            b.frames = 64;
                            b.transport = true;
                            b.tr = make_transport( flags, tempo, CLAP_BEATTIME_FACTOR );
                            compare_block( p, tag + " 64", b );
                        }
                        p.cpp.p->stop_processing( p.cpp.p );
                        p.rust.p->stop_processing( p.rust.p );
                        p.cpp.p->deactivate( p.cpp.p );
                        p.rust.p->deactivate( p.rust.p );
                        destroy_pair( p );
                    }

        // Synced rates whose step is a dyadic fraction of a sample: with division 1/32 (0.125 beats),
        // tempo = sr * 15 / 256 gives rate = tempo * 2 / 15 = sr / 128, so the phase lands exactly on
        // 1.0 after 128 samples (lfo.cpp lines 186-190). The wrap must redraw sample and hold and
        // restart the phase at 0 rather than leave it at 1.0 for the point at sample 128.
        static const double dyadic_phases[] = { 0.0, 0.5 };
        for( double sr : rates )
            for( bool playing : { false, true } )
                for( double phase : dyadic_phases )
                    for( int shape = 0; shape < 5; ++shape )
                    {
                        Pair p = make_pair( cm, rm );
                        compare_op( "activate dyadic wrap", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
                        compare_op( "start dyadic wrap", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                        Params ps;
                        ps.sync = 1.0;
                        ps.division = 7.0;
                        ps.shape = double( shape );
                        ps.depth = 1.0;
                        ps.phase = phase;
                        const uint32_t flags = CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | ( playing ? CLAP_TRANSPORT_IS_PLAYING : 0 );
                        Block b;
                        b.frames = 160;
                        b.events = param_events( ps, 0 );
                        b.transport = true;
                        b.tr = make_transport( flags, sr * 15.0 / 256.0, 0 );
                        const std::string tag = "dyadic wrap " + std::to_string( sr ) + " " + std::to_string( playing ) + " " + std::to_string( phase ) + " " + std::to_string( shape );
                        compare_block( p, tag, b );
                        p.cpp.p->stop_processing( p.cpp.p );
                        p.rust.p->stop_processing( p.rust.p );
                        p.cpp.p->deactivate( p.cpp.p );
                        p.rust.p->deactivate( p.rust.p );
                        destroy_pair( p );
                    }

        // Rate positions whose hertz() lands just below a round sample spacing: lfo.cpp line 179 adds
        // 1e-6 so a round rate from its log position keeps its spacing (100 Hz at 48 kHz is
        // 48000 / (100 * 16) = 29.999999999999979, floor 29 without the 1e-6, 30 with it).
        static const int spacing_targets[] = { 3, 5, 10, 20, 30 };
        for( double sr : rates )
            for( int target : spacing_targets )
            {
                Pair p = make_pair( cm, rm );
                compare_op( "activate near spacing", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
                compare_op( "start near spacing", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                Params ps;
                ps.rate = std::log( sr / ( 16.0 * target ) / .01 ) / std::log( 1357.0 / .01 );
                ps.shape = 0.0;
                ps.depth = 1.0;
                ps.phase = 0.25;
                const std::string tag = "near spacing " + std::to_string( sr ) + " " + std::to_string( target );
                Block b;
                b.frames = 128;
                b.events = param_events( ps, 0 );
                compare_block( p, tag + " 128", b );
                Block b2;
                b2.frames = 64;
                compare_block( p, tag + " 64", b2 );
                p.cpp.p->stop_processing( p.cpp.p );
                p.rust.p->stop_processing( p.rust.p );
                p.cpp.p->deactivate( p.cpp.p );
                p.rust.p->deactivate( p.rust.p );
                destroy_pair( p );
            }

        // Long cycle: sample-and-hold at 20 Hz wraps and redraws over several 64-sample blocks.
        {
            Pair p = make_pair( cm, rm );
            compare_op( "activate long cycle", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
            compare_op( "start long cycle", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
            Params ps;
            ps.rate = std::log( 20.0 / .01 ) / std::log( 1357.0 / .01 );
            ps.shape = 4.0;
            ps.depth = 1.0;
            ps.phase = 0.0;
            Block first;
            first.frames = 64;
            first.events = param_events( ps, 0 );
            compare_block( p, "long cycle 0", first );
            for( int i = 1; i <= 80; ++i )
            {
                Block b;
                b.frames = 64;
                compare_block( p, "long cycle " + std::to_string( i ), b );
            }
            p.cpp.p->stop_processing( p.cpp.p );
            p.rust.p->stop_processing( p.rust.p );
            p.cpp.p->deactivate( p.cpp.p );
            p.rust.p->deactivate( p.rust.p );
            destroy_pair( p );
        }

        // Event timing, rejected values and note-off: events apply on the sample they name, bad values
        // leave the parameter unchanged, and only note-on retriggers (lfo.cpp lines 151-192, 113-125, 160-163).
        {
            Pair p = make_pair( cm, rm );
            compare_op( "activate event timing", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
            compare_op( "start event timing", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
            Block b;
            b.frames = 96;
            b.events = param_events( Params{ 0.5, 0.0, 4.0, 2.0, 1.0, 0.25, 1.0, 0.0, 0.0 }, 0 );
            b.events.push_back( make_param( 31, 1, 0.75 ) );
            b.events.push_back( make_param( 32, 1, std::nan( "" ) ) );
            b.events.push_back( make_param( 32, 1, INFINITY ) );
            b.events.push_back( make_param( 33, 0, 0.5 ) );
            b.events.push_back( make_param( 34, 10, 0.5 ) );
            b.events.push_back( make_param( 35, 1, 0.5, sizeof( clap_event_param_value_t ) - 1 ) );
            b.events.push_back( make_param( 36, 1, 0.5, sizeof( clap_event_param_value_t ), 1 ) );
            b.events.push_back( make_note( 40, CLAP_EVENT_NOTE_OFF, 1, 60, 0.0 ) );
            b.events.push_back( make_midi( 45, 0x80, 60, 0 ) );
            b.events.push_back( make_note( 50, CLAP_EVENT_NOTE_ON, 1, 60, 0.0 ) );
            b.events.push_back( make_midi( 60, 0x90, 61, 0 ) );
            b.events.push_back( make_midi( 70, 0x90, 62, 1 ) );
            b.events.push_back( make_param( 95, 1, 0.25 ) );
            compare_block( p, "event timing 96", b );
            Block b2;
            b2.frames = 17;
            compare_block( p, "event timing after", b2 );
            p.cpp.p->stop_processing( p.cpp.p );
            p.rust.p->stop_processing( p.rust.p );
            p.cpp.p->deactivate( p.cpp.p );
            p.rust.p->deactivate( p.rust.p );
            destroy_pair( p );
        }

        // Retrigger: CLAP note on/off and MIDI note on/off, both settings, all rates.
        for( double sr : rates )
            for( int retrigger = 0; retrigger < 2; ++retrigger )
            {
                Pair p = make_pair( cm, rm );
                compare_op( "activate retrigger", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
                compare_op( "start retrigger", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                Params ps;
                ps.rate = 0.5;
                ps.shape = double( ( retrigger + int( sr / 44100.0 ) ) % 5 );
                ps.depth = 1.0;
                ps.phase = 0.25;
                ps.retrigger = double( retrigger );
                ps.polarity = double( retrigger );
                ps.mode = double( retrigger );
                {
                    Block b;
                    b.frames = 64;
                    b.events = param_events( ps, 0 );
                    b.events.push_back( make_note( 5, CLAP_EVENT_NOTE_ON, 1, 60, 0.8 ) );
                    b.events.push_back( make_note( 20, CLAP_EVENT_NOTE_OFF, 1, 60, 0.0 ) );
                    b.events.push_back( make_midi( 7, 0x90, 61, 100 ) );
                    b.events.push_back( make_midi( 9, 0x90, 62, 0 ) );
                    b.events.push_back( make_midi( 11, 0x91, 63, 1 ) );
                    b.events.push_back( make_midi( 13, 0x80, 64, 0 ) );
                    b.events.push_back( make_note( 63, CLAP_EVENT_NOTE_ON, 2, 67, 0.1 ) );
                    b.events.push_back( make_note( 64, CLAP_EVENT_NOTE_ON, 3, 68, 1.0 ) );
                    compare_block( p, "retrigger " + std::to_string( sr ) + " " + std::to_string( retrigger ) + " 64", b );
                }
                {
                    Block b;
                    b.frames = 17;
                    // Same-sample order: note first, then the parameter that enables retrigger; then the reverse.
                    b.events.push_back( make_note( 3, CLAP_EVENT_NOTE_ON, 4, 70, 1.0 ) );
                    b.events.push_back( make_param( 3, 7, retrigger ? 0.0 : 1.0 ) );
                    b.events.push_back( make_param( 3, 7, double( retrigger ) ) );
                    b.events.push_back( make_midi( 3, 0x90, 71, 127 ) );
                    b.events.push_back( make_midi( 16, 0x90, 72, 0 ) );
                    compare_block( p, "retrigger same sample", b );
                }
                p.cpp.p->stop_processing( p.cpp.p );
                p.rust.p->stop_processing( p.rust.p );
                p.cpp.p->deactivate( p.cpp.p );
                p.rust.p->deactivate( p.rust.p );
                destroy_pair( p );
            }

        // Reset, deactivate and reactivate at another rate.
        for( double sr : rates )
        {
            Pair p = make_pair( cm, rm );
            compare_op( "activate reset", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr, 1, 256 ) ? 1 : 0 ); } );
            compare_op( "start reset", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
            Block b;
            b.frames = 64;
            b.events = param_events( Params{ 0.75, 0.0, 4.0, 3.0, 0.75, 0.4, 0.0, 1.0, 1.0 } );
            compare_block( p, "reset before", b );
            compare_op( "reset call", p, []( Instance& in, Trace& ) { in.p->reset( in.p ); } );
            Block b2;
            b2.frames = 17;
            compare_block( p, "reset after", b2 );
            p.cpp.p->deactivate( p.cpp.p );
            p.rust.p->deactivate( p.rust.p );
            compare_op( "reactivate", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, sr == 48000.0 ? 96000.0 : 44100.0, 1, 256 ) ? 1 : 0 ); } );
            compare_op( "restart", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
            Block b3;
            b3.frames = 64;
            compare_block( p, "reactivated block", b3 );
            p.cpp.p->stop_processing( p.cpp.p );
            p.rust.p->stop_processing( p.rust.p );
            p.cpp.p->deactivate( p.cpp.p );
            p.rust.p->deactivate( p.rust.p );
            destroy_pair( p );
        }
    }

    void test_registry_and_capacity( Module& cm, Module& rm )
    {
        static const HostConfig configs[] = {
            { false, true, 0x1234 },
            { true, false, 0x1234 },
            { true, true, 0x0000 },
            { true, true, 0xffff },
            { true, true, 0x4321 },
        };
        for( size_t i = 0; i < sizeof configs / sizeof configs[0]; ++i )
        {
            Pair p = make_pair( cm, rm, configs[i] );
            compare_op( "registry init " + std::to_string( i ), p, []( Instance& in, Trace& t ) { trace_init( t, in ); } );
            compare_op( "registry activate " + std::to_string( i ), p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
            compare_op( "registry start " + std::to_string( i ), p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
            Block b;
            b.frames = 64;
            b.events = param_events( Params{ 0.75, 0.0, 4.0, 2.0, 1.0, 0.1, 0.0, 0.0, 0.0 } );
            b.events.push_back( make_note( 4, CLAP_EVENT_NOTE_ON, 1, 60, 1.0 ) );
            compare_block( p, "registry block " + std::to_string( i ), b );
            p.cpp.p->stop_processing( p.cpp.p );
            p.rust.p->stop_processing( p.rust.p );
            p.cpp.p->deactivate( p.cpp.p );
            p.rust.p->deactivate( p.rust.p );
            destroy_pair( p );
        }

        Pair p = make_pair( cm, rm );
        compare_op( "capacity activate", p, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
        compare_op( "capacity start", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
        Block first;
        first.frames = 64;
        first.events = param_events( Params{ 1.0, 0.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0 } );
        compare_block( p, "capacity seed", first );
        static const uint32_t caps[] = { 0, 1, 2, 3, 7, 64, 1000 };
        for( uint32_t cap : caps )
        {
            Block b;
            b.frames = 64;
            b.out_capacity = cap;
            compare_block( p, "capacity " + std::to_string( cap ), b );
        }
        p.cpp.p->stop_processing( p.cpp.p );
        p.rust.p->stop_processing( p.rust.p );
        p.cpp.p->deactivate( p.cpp.p );
        p.rust.p->deactivate( p.rust.p );
        destroy_pair( p );
    }

    void test_state_snapshot( Module& cm, Module& rm )
    {
        Pair source = make_pair( cm, rm );
        compare_op( "state activate", source, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
        compare_op( "state start", source, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
        Block b;
        b.frames = 64;
        b.events = param_events( Params{ 0.6, 1.0, 5.0, 3.0, 0.8, 0.35, 1.0, 1.0, 1.0 } );
        compare_block( source, "state source block", b );
        std::vector<double> saved( kParamCount + 1, 0.0 );
        for( uint32_t id = 1; id <= kParamCount; ++id )
        {
            double v = 0;
            if( !source.cpp.params->get_value( source.cpp.p, id, &v ) )
            {
                ++failures;
                std::printf( "FAIL state: C++ get_value(%u) failed\n", id );
            }
            saved[id] = v;
        }
        source.cpp.p->stop_processing( source.cpp.p );
        source.rust.p->stop_processing( source.rust.p );
        source.cpp.p->deactivate( source.cpp.p );
        source.rust.p->deactivate( source.rust.p );
        destroy_pair( source );

        // The C++ parameter snapshot is the plugin's whole state (no clap.state extension). Load it into both.
        std::vector<Event> state_events;
        for( uint32_t id = 1; id <= kParamCount; ++id ) state_events.push_back( make_param( 0, id, saved[id] ) );
        Pair loaded = make_pair( cm, rm );
        compare_op( "state activate loaded", loaded, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
        compare_op( "state start loaded", loaded, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
        compare_op( "state load cpp into both", loaded, [&]( Instance& in, Trace& t ) { flush_events( in, t, state_events ); } );
        for( uint32_t id = 1; id <= kParamCount; ++id )
        {
            double v = 0;
            const bool ok = loaded.rust.params->get_value( loaded.rust.p, id, &v );
            if( !ok || std::memcmp( &v, &saved[id], sizeof v ) != 0 )
            {
                ++failures;
                std::printf( "FAIL state: Rust loaded parameter %u does not equal C++ saved value\n", id );
            }
        }
        // Same output from the loaded state.
        Block run;
        run.frames = 64;
        run.events = { make_note( 5, CLAP_EVENT_NOTE_ON, 1, 60, 0.8 ) };
        run.transport = true;
        run.tr = make_transport( CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING,
                                 120.0, 2 * CLAP_BEATTIME_FACTOR );
        compare_block( loaded, "state loaded block 64", run );
        Block run2;
        run2.frames = 17;
        compare_block( loaded, "state loaded block 17", run2 );
        loaded.cpp.p->stop_processing( loaded.cpp.p );
        loaded.rust.p->stop_processing( loaded.rust.p );
        loaded.cpp.p->deactivate( loaded.cpp.p );
        loaded.rust.p->deactivate( loaded.rust.p );
        destroy_pair( loaded );

        // Empty and oversized state/parameter lists.
        Pair empty = make_pair( cm, rm );
        compare_op( "empty state activate", empty, [&]( Instance& in, Trace& t ) { put_u8( t, in.p->activate( in.p, 48000.0, 1, 256 ) ? 1 : 0 ); } );
        compare_op( "empty state flush", empty, [&]( Instance& in, Trace& t ) { flush_events( in, t, {} ); } );
        std::vector<Event> oversized;
        uint64_t rng = 0x1234abcd5678ef90ULL;
        static const double vals[] = { -1e300, -1.0, 0.0, 0.5, 1.0, 7.0, 1e300, std::nan( "" ), INFINITY };
        for( int i = 0; i < 1000; ++i )
            oversized.push_back( make_param( uint32_t( i ), uint32_t( next_rng( rng ) % 12 ), vals[next_rng( rng ) % ( sizeof vals / sizeof vals[0] )] ) );
        compare_op( "oversized state flush", empty, [&]( Instance& in, Trace& t ) { flush_events( in, t, oversized ); } );
        empty.cpp.p->deactivate( empty.cpp.p );
        empty.rust.p->deactivate( empty.rust.p );
        destroy_pair( empty );
    }

    // ---- Generated hostile inputs ---------------------------------------------------------------------------

    struct Rng
    {
        uint64_t state;
        uint64_t next() { return next_rng( state ); }
        uint32_t below( uint32_t n ) { return n ? uint32_t( next() % n ) : 0; }
        double unit() { return double( next() >> 11 ) * ( 1.0 / 9007199254740992.0 ); }
    };

    void test_hostile( Module& cm, Module& rm, int count )
    {
        Rng rng{ 0x8a5cd789635d2dffULL };
        static const double extreme_vals[] = {
            -1e300, -100.0, -2.0, -1.0, -0.5, -0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 7.0, 100.0, 1e300,
            std::nan( "" ), INFINITY, -INFINITY,
        };
        static const double rates[] = { 8000.0, 44100.0, 48000.0, 96000.0, 192000.0, 44100.0 };
        static const uint32_t frames_set[] = { 0, 1, 7, 13, 17, 31, 64, 65, 127 };
        static const uint32_t caps[] = { 0, 1, 2, 5, 16, 64, 1000000 };
        static const double tempos[] = { 60.0, 120.0, 145.5, 0.0, 0.5, 1.0, 1000.0, std::nan( "" ), INFINITY, -INFINITY, 1e300 };
        static const int64_t beat_positions[] = { 0, 1, -1, CLAP_BEATTIME_FACTOR, -CLAP_BEATTIME_FACTOR, INT64_MIN, INT64_MAX, 1LL << 40 };

        for( int n = 0; n < count; ++n )
        {
            ++hostile_scenarios;
            HostConfig cfg;
            cfg.registry_available = rng.below( 10 ) != 0;
            cfg.query_result = rng.below( 8 ) != 0;
            cfg.space = uint16_t( rng.next() );
            Pair p = make_pair( cm, rm, cfg );
            compare_op( "hostile " + std::to_string( n ) + " init", p, []( Instance& in, Trace& t ) { trace_init( t, in ); } );

            double rate = rates[rng.below( uint32_t( sizeof rates / sizeof rates[0] ) )];
            if( rng.below( 12 ) == 0 )
            {
                static const double bad[] = { std::nan( "" ), INFINITY, -INFINITY, 0.0, 7999.0, -8000.0 };
                rate = bad[rng.below( uint32_t( sizeof bad / sizeof bad[0] ) )];
            }
            const bool cpp_ok = p.cpp.p->activate( p.cpp.p, rate, 1, 4096 );
            const bool rust_ok = p.rust.p->activate( p.rust.p, rate, 1, 4096 );
            {
                Trace a, b;
                put_u8( a, cpp_ok ? 1 : 0 );
                put_u8( b, rust_ok ? 1 : 0 );
                check_trace( "hostile " + std::to_string( n ) + " activate", a, b );
            }
            if( cpp_ok && rust_ok )
            {
                compare_op( "hostile " + std::to_string( n ) + " start", p, []( Instance& in, Trace& t ) { put_u8( t, in.p->start_processing( in.p ) ? 1 : 0 ); } );
                const int blocks = 1 + int( rng.below( 4 ) );
                for( int bi = 0; bi < blocks; ++bi )
                {
                    Block block;
                    block.frames = frames_set[rng.below( uint32_t( sizeof frames_set / sizeof frames_set[0] ) )];
                    block.out_capacity = caps[rng.below( uint32_t( sizeof caps / sizeof caps[0] ) )];
                    block.audio = rng.below( 3 ) != 0;
                    block.audio_seed = uint32_t( rng.next() );
                    block.steady_time = int64_t( rng.next() );
                    block.transport = rng.below( 3 ) != 0;
                    if( block.transport )
                    {
                        block.tr = make_transport( uint32_t( rng.next() & 0xff ),
                                                   tempos[rng.below( uint32_t( sizeof tempos / sizeof tempos[0] ) )],
                                                   beat_positions[rng.below( uint32_t( sizeof beat_positions / sizeof beat_positions[0] ) )] );
                        block.tr.song_pos_seconds = int64_t( rng.next() );
                        block.tr.tempo_inc = ( rng.below( 2 ) ? 1.0 : -1.0 ) * rng.unit();
                    }
                    uint32_t evcount = rng.below( 12 );
                    if( rng.below( 40 ) == 0 ) evcount = 500 + rng.below( 500 );
                    for( uint32_t ei = 0; ei < evcount; ++ei )
                    {
                        uint32_t time = 0;
                        switch( rng.below( 5 ) )
                        {
                        case 0: time = 0; break;
                        case 1: time = block.frames > 0 ? block.frames - 1 : 0; break;
                        case 2: time = block.frames; break;
                        case 3: time = block.frames + 1; break;
                        default: time = rng.below( block.frames + 5 ); break;
                        }
                        const int kind = int( rng.below( 10 ) );
                        if( kind < 4 )
                        {
                            const uint32_t id = rng.below( 12 );
                            double value = ( rng.below( 2 ) == 0 )
                                               ? extreme_vals[rng.below( uint32_t( sizeof extreme_vals / sizeof extreme_vals[0] ) )]
                                               : rng.unit() * 10.0 - 5.0;
                            uint32_t size = sizeof( clap_event_param_value_t );
                            uint16_t space = CLAP_CORE_EVENT_SPACE_ID;
                            uint16_t type = CLAP_EVENT_PARAM_VALUE;
                            if( rng.below( 8 ) == 0 )
                            {
                                static const uint32_t sizes[] = { 0, sizeof( clap_event_header_t ), sizeof( clap_event_param_value_t ) - 1, sizeof( clap_event_param_value_t ) + 1 };
                                size = sizes[rng.below( 4 )];
                            }
                            if( rng.below( 8 ) == 0 ) space = uint16_t( rng.next() );
                            if( rng.below( 8 ) == 0 ) type = uint16_t( 100 + rng.below( 20 ) );
                            block.events.push_back( make_param( time, id, value, size, space, type, uint32_t( rng.next() ) ) );
                        }
                        else if( kind < 7 )
                        {
                            const uint16_t type = rng.below( 2 ) ? CLAP_EVENT_NOTE_ON : CLAP_EVENT_NOTE_OFF;
                            const int32_t id = int32_t( rng.below( 4 ) ) - 1;
                            const int16_t key = int16_t( rng.below( 128 ) );
                            const double vel = rng.below( 3 ) == 0 ? 0.0 : rng.unit();
                            uint32_t size = sizeof( clap_event_note_t );
                            if( rng.below( 8 ) == 0 ) size = rng.below( 2 ) ? 0 : sizeof( clap_event_header_t );
                            block.events.push_back( make_note( time, type, id, key, vel, size, uint16_t( rng.below( 2 ) ? 0 : 1 ) ) );
                        }
                        else if( kind < 9 )
                        {
                            static const uint8_t statuses[] = { 0x90, 0x80, 0x91, 0xb0, 0xf0 };
                            block.events.push_back( make_midi( time, statuses[rng.below( 5 )], uint8_t( rng.below( 128 ) ), uint8_t( rng.below( 128 ) ) ) );
                        }
                        else
                        {
                            block.events.push_back( make_unknown( time, uint16_t( 100 + rng.below( 100 ) ), uint16_t( rng.below( 4 ) ), uint32_t( rng.below( 64 ) ), uint8_t( rng.next() ) ) );
                        }
                    }
                    compare_block( p, "hostile " + std::to_string( n ) + " block " + std::to_string( bi ), block );
                }
                p.cpp.p->stop_processing( p.cpp.p );
                p.rust.p->stop_processing( p.rust.p );
                p.cpp.p->deactivate( p.cpp.p );
                p.rust.p->deactivate( p.rust.p );
            }
            destroy_pair( p );
        }
    }
} // namespace

int main( int argc, char** argv )
{
    if( argc != 3 )
    {
        std::fprintf( stderr, "usage: %s CPP_LFO_CLAP RUST_LFO_CLAP\n", argv[0] );
        return 2;
    }
    Module cpp = load_module( argv[1] );
    Module rust = load_module( argv[2] );

    test_metadata( cpp, rust );
    test_activation( cpp, rust );
    test_modes( cpp, rust );
    test_registry_and_capacity( cpp, rust );
    test_state_snapshot( cpp, rust );
    test_hostile( cpp, rust, 250 );

    unload_module( cpp );
    unload_module( rust );

    std::printf( "lfo-rust-differential: %d hostile scenarios, %d checks, %d failures\n", hostile_scenarios, checks, failures );
    return failures ? 1 : 0;
}
