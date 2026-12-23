// SPDX-License-Identifier: AGPL-3.0-or-later
//
// A Mackie Control surface driven by the engine (ControllerSurfaces) on a session, with no MIDI
// device: messages from a bound input play on the parts (fader, mute, solo; the transport's state
// is the audio thread's, so Play and Stop are covered by control_surface.cpp's mapping only),
// those from another input are left alone, and what changed goes back through `send`, a knob's
// value to a controller that takes it too. Built with OSCAIRN_CONTROL_RUST (engine-rust-surfaces),
// the same on the Rust Session (RustSession.h), whose first part is the startup Performance's.
#ifdef OSCAIRN_CONTROL_RUST
#include "../common/Json.h"
#include "../engine/RustSession.h"
#endif
#include "ControllerSurfaces.h"
#include <algorithm>
#include <cmath>
#include <cstdio>

using namespace oscairn;

int main()
{
    int failures = 0;
    auto check = [&](bool ok, const std::string& what) { std::fprintf(stderr, "%s: %s\n", ok ? "ok" : "FAIL", what.c_str()); if(!ok) ++failures; };

#ifdef OSCAIRN_CONTROL_RUST
    host::RustSession session(48000, 128, {}, OSCAIRN_PLUGIN_DIR);
    host::RustSurfaces surfaces(session);
    std::vector<char> reply(1 << 20);
    auto state = [&] {
        oscairn_session_request(session.handle(), R"({"jsonrpc":"2.0","id":1,"method":"graph.get"})", reply.data(), reply.size());
        standalone::json::Value v;
        check(standalone::json::parse(reply.data(), v), "graph.get answers");
        const auto& p = v["result"]["parts"][size_t(0)];
        Part out;
        out.level = double(p["level"]); out.mute = bool(p["mute"]); out.solo = bool(p["solo"]);
        return out;
    };
#else
    Session session(48000, 128);
    const auto part = session.addPart("A");
    session.commit();
    host::ControllerSurfaces surfaces(session);
    auto state = [&] { for(const auto& p : session.graphState().parts) if(p.id == part) return p; return Part{}; };
#endif
    ControlGroup box; // a controller's fader, on the first part's level, that takes its value back
    box.role = ControlGroup::Role::Assign; box.kind = "faders"; box.count = 1;
    box.midi.device = "box"; box.midi.numbers = {20}; box.midi.feedback = true;
    session.setControllers({box}, {});
    const host::ControllerSurfaces::Key port{"mcu", 1};
    surfaces.bind({{5, port}}, {{port, true}}, true);
    std::vector<std::vector<uint8_t>> sent, knobs;
    auto service = [&] { surfaces.service([&](const host::ControllerSurfaces::Key& to, const uint8_t* bytes, size_t size) {
        check((to.device == "mcu" || to.device == "box") && to.port == 1, "feedback goes to a surface's or a controller's port");
        (to.device == "box" ? knobs : sent).emplace_back(bytes, bytes + size); }); };
    auto send = [&](uint8_t source, std::vector<uint8_t> bytes) { surfaces.midi(source, bytes.data(), bytes.size()); service(); };

    send(6, {0x90, 0x10, 127});
    check(!state().mute, "a message from an input that is not a bound port plays nothing");
    send(5, {0xE0, 0x00, 0x40});
    check(std::abs(state().level - 8192.0 / 16383) < 0.01, "the first fader sets the first part's level");
    check(std::count(knobs.begin(), knobs.end(), std::vector<uint8_t>{0xB0, 20, 64}) == 1, "the level goes back to the controller's fader, once");
    send(5, {0x90, 0x10, 127});
    check(state().mute, "Mute on the first strip mutes it");
    send(5, {0x90, 0x08, 127});
    check(state().solo, "Solo on the first strip solos it");
    check(!sent.empty(), "LEDs and faders go back to the surface");
    surfaces.bind({}, {}, false);
    sent.clear();
    send(5, {0x90, 0x10, 127});
    check(state().mute && sent.empty(), "unbound, the surface plays nothing and sends nothing");

    std::fprintf(stderr, "%d failures\n", failures);
    return failures ? 1 : 0;
}
