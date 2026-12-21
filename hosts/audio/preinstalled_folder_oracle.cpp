// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for hosts/audio/rust/tests/preinstalled_folder.rs.
#include "PreinstalledFolder.h"
#include <cstdio>
#include <string>

int main(int argc, char** argv)
{
    if( argc != 2 ) return 2;
    const auto result = oscairn::host::preinstalledFolder( std::filesystem::path( argv[1] ) );
    const auto text = result.string();
    for( const unsigned char c : text ) std::printf( "%02x", c );
    std::putchar( '\n' );
    return 0;
}
