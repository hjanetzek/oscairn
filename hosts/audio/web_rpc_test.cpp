// SPDX-License-Identifier: AGPL-3.0-or-later
// A control session on stdin and stdout, a JSON-RPC request per line, that fetches package
// repositories from the web as the engine does (WebTransport); no audio device. For
// control-repository-web (core/control/tests/repository.py), and with a repository snapshot's
// folder, preinstalling from it as the engine does at start (core/control/tests/preinstall.py),
// after the address and root key of the repository the device ships it from, if given.
// Built with OSCAIRN_CONTROL_RUST (engine-rust-repository-web, engine-rust-preinstall), the same on the Rust Session
// through the calls the engine makes (RustSession.h), its startup Performance from OSCAIRN_PLUGIN_DIR.
#ifdef OSCAIRN_CONTROL_RUST
#include "../engine/RustSession.h"
#else
#include "WebTransport.h"
#include "oscairn/json_rpc.h"
#include "oscairn/session.h"
#endif
#include <iostream>

int main(int argc, char** argv)
{
#ifdef OSCAIRN_CONTROL_RUST
    oscairn_host_use_web_transport();
    oscairn::host::RustSession session(48000, 64, {}, OSCAIRN_PLUGIN_DIR);
    std::vector<char> reply(8 << 20);
    auto dispatch = [&](const std::string& line) { reply[0] = 0; oscairn_session_request(session.handle(), line.c_str(), reply.data(), reply.size()); return std::string(reply.data()); };
    if(argc > 3) dispatch(std::string(R"({"jsonrpc":"2.0","id":1,"method":"packages.setDeviceRepositories","params":{"hideOfficial":false,"repositories":[{"address":")") + argv[2] + R"(","name":"Test","key":")" + argv[3] + R"("}]}})");
#else
    oscairn::host::useWebTransport();
    oscairn::Session session(48000, 64);
    oscairn::JsonRpc rpc(session);
    auto dispatch = [&](const std::string& line) { return rpc.dispatch(line).value_or(""); };
    if(argc > 3) session.setDeviceRepositories({{argv[2], "Test", argv[3], {}}}, false);
#endif
    if(argc > 1) session.preinstall(argv[1]);
    for(std::string line; std::getline(std::cin, line);) std::cout << dispatch(line) << '\n' << std::flush;
}
