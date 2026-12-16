// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The Basic Synth's stepped parameters read as names: Output bus is "Main", "Bus 1" to "Bus 8", and
// the names read back to their values (a plain number still does too); a name past the list or a
// fraction is refused. Loads the plugin directly and calls its clap.params.

#include <clap/clap.h>

#ifdef _WIN32
#define NOMINMAX
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#include <cstdio>
#include <cstring>
#include <string>

namespace
{
    int failures = 0;
    void expect( bool ok, const std::string& what )
    {
        if( !ok ) { std::fprintf( stderr, "FAIL: %s\n", what.c_str() ); ++failures; }
    }
}

int main( int argc, char** argv )
{
    if( argc < 2 ) return 2;
#ifdef _WIN32
    HMODULE lib = LoadLibraryA( argv[1] );
    if( !lib ) return std::fprintf( stderr, "FAIL: cannot load %s\n", argv[1] ), 1;
    auto* entry = reinterpret_cast<const clap_plugin_entry_t*>( GetProcAddress( lib, "clap_entry" ) );
#else
    void* lib = dlopen( argv[1], RTLD_NOW );
    if( !lib ) return std::fprintf( stderr, "FAIL: cannot load %s\n", argv[1] ), 1;
    auto* entry = static_cast<const clap_plugin_entry_t*>( dlsym( lib, "clap_entry" ) );
#endif
    if( !entry || !entry->init( argv[1] ) ) return std::fprintf( stderr, "FAIL: no entry\n" ), 1;
    auto* factory = static_cast<const clap_plugin_factory_t*>( entry->get_factory( CLAP_PLUGIN_FACTORY_ID ) );
    clap_host_t host{ CLAP_VERSION_INIT, nullptr, "test", "Oscairn", "", "0", nullptr, nullptr, nullptr, nullptr };
    const clap_plugin_t* plugin = factory->create_plugin( factory, &host, factory->get_plugin_descriptor( factory, 0 )->id );
    plugin->init( plugin );
    auto* params = static_cast<const clap_plugin_params_t*>( plugin->get_extension( plugin, CLAP_EXT_PARAMS ) );

    const clap_id bus = 8;
    char text[64];
    const char* names[] = { "Main", "Bus 1", "Bus 2", "Bus 3", "Bus 4", "Bus 5", "Bus 6", "Bus 7", "Bus 8" };
    for( int i = 0; i <= 8; ++i )
    {
        expect( params->value_to_text( plugin, bus, i, text, sizeof text ) && std::string( text ) == names[i],
                std::string( "value " ) + std::to_string( i ) + " reads as " + names[i] + ", got " + text );
        double v = -1;
        expect( params->text_to_value( plugin, bus, names[i], &v ) && v == i, std::string( names[i] ) + " reads back" );
        expect( params->text_to_value( plugin, bus, std::to_string( i ).c_str(), &v ) && v == i, std::to_string( i ) + " still reads as a number" );
    }
    double v = 0;
    expect( !params->text_to_value( plugin, bus, "Bus 9", &v ), "Bus 9 is refused" );
    expect( !params->text_to_value( plugin, bus, "Bus 0", &v ), "Bus 0 is refused" );
    expect( !params->text_to_value( plugin, bus, "Bus 1x", &v ), "Bus 1x is refused" );
    expect( !params->text_to_value( plugin, bus, "1.5", &v ), "1.5 is refused" );

    plugin->destroy( plugin );
    entry->deinit();
    if( failures ) return 1;
    std::puts( "PASSED" );
    return 0;
}
