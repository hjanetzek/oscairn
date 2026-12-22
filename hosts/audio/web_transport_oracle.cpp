// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ side of the web transport's differential test (hosts/audio/rust/src/web_transport/tests.rs): one GET through
// the transport useWebTransport() sets (WebTransport.cpp, or WebTransport_mac.mm on macOS), printed as the test prints
// its own. Arguments: the address, the byte to start from, and "stop" for a sink that stops at the first bytes.
#include "WebTransport.h"
#include "oscairn/repository.h"
#include <cstdio>
#include <stdexcept>
#include <string>

static oscairn::repository::Transport transport;
void oscairn::repository::setTransport(Transport t) { transport = std::move(t); }

int main(int argc, char** argv)
{
    if(argc < 3) return 2;
    const bool stop = argc > 3;
    std::string body;
    int seen = -1;
    oscairn::host::useWebTransport();
    try
    {
        const int status = transport(argv[1], std::stoull(argv[2]), [&](int answer, const char* data, size_t size) {
            seen = answer;
            if(!stop) body.append(data, size);
            return !stop;
        });
        std::printf("%d seen %d body ", status, seen);
        for(const unsigned char c : body) std::printf("%02x", c);
    }
    catch(const std::runtime_error& e) { std::printf("error %s", e.what()); }
}
