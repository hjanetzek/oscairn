// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ side of the message link reader's differential test (../rust/tests/reader.rs): the real
// BmcLinkReader (devices/roland-fantom0/src/BmcLink.cpp) on a pty in place of /dev/ttyGS0, printed
// as lines the Rust reader's test compares with its own. Nothing here touches a device.
//
// argv[1] is the mode:
//   readerx <settle_ms> <local_off> <cold|none> <open_delay_ms> <between_ms>
//          stdin is records of a 4-byte big-endian length and that many bytes, each written to the
//          master as it is read (the first after open_delay_ms, the rest after between_ms). Prints
//          the slave's raw-mode masks as "raw <lflag> <iflag>", what the reader wrote at open as
//          "wrote <hex>", then after the device is closed and the held notes ended, every message
//          ("message <input> <hex>"), the log lines captured before the close ("log <text>") and the
//          reader's counts ("counts <opened> <frames> <messages> <stale> <unknown> <skipped> <lost>").
//   readerfail <path>
//          opens a reader on <path> with Local Switch off and cold start 7, waits 300 ms, and prints
//          its log lines and "counts <opened>".
//   readersend
//          stdin is one frame record; waits for the pty reader to open, calls send() once and prints
//          "ok <0|1>" and the bytes the master received as "sent <hex>".
//   readersendfail <path>
//          constructs a reader on <path> and calls send() at once, printing "ok <0|1>".
#include "BmcLink.h"

#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <mutex>
#include <string>
#include <termios.h>
#include <thread>
#include <unistd.h>
#include <vector>

using namespace oscairn::host;
using namespace std::chrono_literals;
using Bytes = std::vector<uint8_t>;

namespace
{
    void hex( const uint8_t* data, size_t size )
    {
        for( size_t i = 0; i < size; ++i ) std::printf( "%02x", data[i] );
    }

    int readRecord( Bytes& out )
    {
        uint8_t size[4];
        const size_t got = std::fread( size, 1, 4, stdin );
        if( got == 0 ) return 0;
        if( got != 4 ) return -1;
        const size_t n = ( size_t( size[0] ) << 24 ) | ( size_t( size[1] ) << 16 ) | ( size_t( size[2] ) << 8 ) | size[3];
        out.resize( n );
        if( n && std::fread( out.data(), 1, n, stdin ) != n ) return -1;
        return 1;
    }

    int openPty( std::string& path )
    {
        const int master = ::posix_openpt( O_RDWR | O_NOCTTY );
        if( master < 0 || ::grantpt( master ) != 0 || ::unlockpt( master ) != 0 ) return -1;
        const char* name = ::ptsname( master );
        if( !name ) return -1;
        path = name;
        return master;
    }

    bool writeAll( int fd, const Bytes& bytes )
    {
        size_t at = 0;
        while( at < bytes.size() )
        {
            const ssize_t n = ::write( fd, bytes.data() + at, bytes.size() - at );
            if( n < 0 )
            {
                if( errno == EINTR ) continue;
                return false;
            }
            at += size_t( n );
        }
        return true;
    }

    void makeMasterRaw( int master )
    {
        termios m{};
        if( ::tcgetattr( master, &m ) == 0 )
        {
            ::cfmakeraw( &m );
            m.c_lflag &= ~( ECHO | ECHOE | ECHOK | ECHONL | ICANON );
            ::tcsetattr( master, TCSANOW, &m );
        }
    }

    void printRaw( int master )
    {
        termios t{};
        const bool ok = ::tcgetattr( master, &t ) == 0;
        const unsigned long lf = ok ? static_cast<unsigned long>( t.c_lflag & ( ECHO | ECHOE | ECHOK | ECHONL | ICANON ) ) : ~0ul;
        const unsigned long ifl = ok ? static_cast<unsigned long>( t.c_iflag & ( IXON | IXOFF | IXANY ) ) : ~0ul;
        std::printf( "raw %lx %lx\n", lf, ifl );
    }

    Bytes drainMaster( int master )
    {
        Bytes out;
        const int flags = ::fcntl( master, F_GETFL );
        if( flags < 0 || ::fcntl( master, F_SETFL, flags | O_NONBLOCK ) != 0 ) return out;
        for( ;; )
        {
            uint8_t chunk[256];
            const ssize_t n = ::read( master, chunk, sizeof chunk );
            if( n > 0 ) { out.insert( out.end(), chunk, chunk + n ); continue; }
            if( n < 0 && errno == EINTR ) continue;
            break;
        }
        ::fcntl( master, F_SETFL, flags );
        return out;
    }

    int readerx( int argc, char** argv )
    {
        const long settle_ms = argc > 2 ? std::strtol( argv[2], nullptr, 0 ) : 0;
        const bool localOff = argc > 3 && std::atoi( argv[3] ) != 0;
        std::optional<uint32_t> cold;
        if( argc > 4 && std::string( argv[4] ) != "none" ) cold = uint32_t( std::strtoul( argv[4], nullptr, 0 ) );
        const long open_delay = argc > 5 ? std::strtol( argv[5], nullptr, 0 ) : 0;
        const long between = argc > 6 ? std::strtol( argv[6], nullptr, 0 ) : 0;
        std::string path;
        const int master = openPty( path );
        if( master < 0 ) { std::fprintf( stderr, "no pty\n" ); return 3; }
        std::mutex lock;
        std::vector<Bytes> heard;
        std::vector<size_t> inputs;
        std::vector<std::string> logged;
        {
            BmcLinkReader reader( path, [&]( size_t input, const uint8_t* b, size_t n ) { std::lock_guard l( lock ); heard.emplace_back( b, b + n ); inputs.push_back( input ); },
                                  [&]( const std::string& line ) { std::lock_guard l( lock ); logged.push_back( line ); }, std::chrono::milliseconds( settle_ms ), localOff, cold );
            bool opened = false;
            for( auto until = std::chrono::steady_clock::now() + 5s; std::chrono::steady_clock::now() < until; std::this_thread::sleep_for( 5ms ) )
            {
                std::lock_guard l( lock );
                if( reader.stats().opened == 1 ) { opened = true; break; }
            }
            if( !opened ) { std::fprintf( stderr, "the reader does not open the pty\n" ); return 3; }
            printRaw( master );
            const Bytes wrote = drainMaster( master );
            std::printf( "wrote " );
            hex( wrote.data(), wrote.size() );
            std::printf( "\n" );
            makeMasterRaw( master );
            std::this_thread::sleep_for( std::chrono::milliseconds( open_delay ) );
            Bytes first;
            const int r = readRecord( first );
            if( r < 0 ) return 4;
            if( r == 1 && !writeAll( master, first ) ) return 2;
            std::this_thread::sleep_for( std::chrono::milliseconds( between ) );
            if( r == 1 )
            {
                for( ;; )
                {
                    Bytes rec;
                    const int q = readRecord( rec );
                    if( q < 0 ) return 4;
                    if( q == 0 ) break;
                    if( !writeAll( master, rec ) ) return 2;
                }
            }
            auto quiet = [&] { std::lock_guard l( lock ); const auto s = reader.stats(); return s.frames + s.messages + s.stale + s.unknown; };
            auto waitQuiet = [&] {
                uint64_t last = quiet();
                auto quietSince = std::chrono::steady_clock::now();
                for( auto until = std::chrono::steady_clock::now() + 5s; std::chrono::steady_clock::now() < until; std::this_thread::sleep_for( 5ms ) )
                {
                    const uint64_t n = quiet();
                    if( n == last ) { if( std::chrono::steady_clock::now() - quietSince >= 150ms ) return; }
                    else { last = n; quietSince = std::chrono::steady_clock::now(); }
                }
            };
            waitQuiet();
            std::vector<std::string> lines;
            {
                std::lock_guard l( lock );
                lines = logged;
            }
            ::close( master ); // the device ends: the notes and the pedal passed on are ended
            waitQuiet();
            std::vector<Bytes> messages;
            std::vector<size_t> messageInputs;
            {
                std::lock_guard l( lock );
                messages = heard;
                messageInputs = inputs;
            }
            for( size_t i = 0; i < messages.size(); ++i )
            {
                std::printf( "message %zu ", messageInputs[i] );
                hex( messages[i].data(), messages[i].size() );
                std::printf( "\n" );
            }
            for( auto line : lines )
            {
                for( size_t at = 0; ( at = line.find( path, at ) ) != std::string::npos; at += 6 ) line.replace( at, path.size(), "<pty>" );
                std::printf( "log %s\n", line.c_str() );
            }
            const auto s = reader.stats();
            std::printf( "counts %llu %llu %llu %llu %llu %llu %llu\n", (unsigned long long)s.opened, (unsigned long long)s.frames, (unsigned long long)s.messages,
                         (unsigned long long)s.stale, (unsigned long long)s.unknown, (unsigned long long)s.skipped, (unsigned long long)s.lost );
        }
        return 0;
    }

    int readerfail( int argc, char** argv )
    {
        if( argc < 3 ) { std::fprintf( stderr, "readerfail needs a path\n" ); return 2; }
        const std::string path = argv[2];
        std::mutex lock;
        std::vector<std::string> logged;
        BmcLinkReader::Stats stats{};
        {
            BmcLinkReader reader( path, {}, [&]( const std::string& line ) { std::lock_guard l( lock ); logged.push_back( line ); }, 0ms, true, 7u );
            std::this_thread::sleep_for( 300ms );
            stats = reader.stats();
        }
        for( const auto& line : logged ) std::printf( "log %s\n", line.c_str() );
        std::printf( "counts %llu\n", (unsigned long long)stats.opened );
        return 0;
    }

    int readersend()
    {
        Bytes frame;
        if( readRecord( frame ) != 1 ) return 4;
        std::string path;
        const int master = openPty( path );
        if( master < 0 ) { std::fprintf( stderr, "no pty\n" ); return 3; }
        {
            BmcLinkReader reader( path, {}, {}, 0ms );
            bool opened = false;
            for( auto until = std::chrono::steady_clock::now() + 5s; std::chrono::steady_clock::now() < until; std::this_thread::sleep_for( 5ms ) )
                if( reader.stats().opened == 1 ) { opened = true; break; }
            if( !opened ) { std::fprintf( stderr, "the reader does not open the pty\n" ); return 3; }
            makeMasterRaw( master );
            const bool ok = reader.send( frame.data(), frame.size() );
            std::printf( "ok %d\n", ok ? 1 : 0 );
            Bytes got;
            for( auto until = std::chrono::steady_clock::now() + 1s; got.size() < frame.size() && std::chrono::steady_clock::now() < until; std::this_thread::sleep_for( 5ms ) )
            {
                const Bytes chunk = drainMaster( master );
                got.insert( got.end(), chunk.begin(), chunk.end() );
            }
            std::printf( "sent " );
            hex( got.data(), got.size() );
            std::printf( "\n" );
        }
        ::close( master );
        return 0;
    }

    int readersendfail( int argc, char** argv )
    {
        if( argc < 3 ) { std::fprintf( stderr, "readersendfail needs a path\n" ); return 2; }
        Bytes frame;
        if( readRecord( frame ) != 1 ) return 4;
        BmcLinkReader reader( argv[2], {}, {}, 0ms );
        const bool ok = reader.send( frame.data(), frame.size() );
        std::printf( "ok %d\n", ok ? 1 : 0 );
        return 0;
    }
}

int main( int argc, char** argv )
{
    if( argc < 2 ) { std::fprintf( stderr, "usage: %s readerx|readerfail|readersend|readersendfail ...\n", argv[0] ); return 2; }
    const std::string mode = argv[1];
    if( mode == "readerx" ) return readerx( argc, argv );
    if( mode == "readerfail" ) return readerfail( argc, argv );
    if( mode == "readersend" ) return readersend();
    if( mode == "readersendfail" ) return readersendfail( argc, argv );
    std::fprintf( stderr, "unknown mode %s\n", mode.c_str() );
    return 2;
}
