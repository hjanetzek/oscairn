// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for the pure Mackie mapping used by ControllerSurfaces.
#include "oscairn/control_surface.h"
#include <cstdio>
#include <cstring>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

using namespace oscairn;

namespace oscairn {
std::vector<Bank> knobBanks(const AssignmentSource&, uint32_t, uint32_t) {
    Bank first; first.slots.resize(8); first.slots[0] = Assignment{Assignment::Kind::Parameter, 11, 7, 0};
    Bank second; second.slots.resize(8); second.slots[0] = Assignment{Assignment::Kind::Parameter, 12, 1, 0};
    return {first, second};
}
}

static std::string hex(const std::string& text) {
    static const char digits[] = "0123456789abcdef";
    std::string out;
    for (unsigned char c : text) { out.push_back(digits[c >> 4]); out.push_back(digits[c & 15]); }
    return out.empty() ? "-" : out;
}
static std::string hex(const std::vector<uint8_t>& bytes) { return hex(std::string(bytes.begin(), bytes.end())); }
static std::vector<uint8_t> unhex(const std::string& text) {
    if (text == "-") return {};
    std::vector<uint8_t> out;
    auto digit = [](char c) { return c <= '9' ? c - '0' : (c | 32) - 'a' + 10; };
    for (size_t i = 0; i + 1 < text.size(); i += 2) out.push_back(uint8_t((digit(text[i]) << 4) | digit(text[i + 1])));
    return out;
}
static std::string bits(double value) {
    uint64_t bits; std::memcpy(&bits, &value, sizeof bits);
    char text[17]; std::snprintf(text, sizeof text, "%016llx", static_cast<unsigned long long>(bits)); return text;
}
static Assignment parameter(uint32_t node, uint32_t param) { return Assignment{Assignment::Kind::Parameter, node, param, 0}; }
static MackieControl::State state() {
    Part keys; keys.id = 1; keys.name = "Keys"; keys.level = .5;
    Part bass; bass.id = 2; bass.name = "Bass Line"; bass.mute = true; bass.level = 1;
    Part pad; pad.id = 3; pad.name = "Pad"; pad.solo = true; pad.level = 0;
    return {{keys, bass, pad}, false};
}
static AssignmentSource source(const MackieControl::State& state) { AssignmentSource source; source.parts = state.parts; return source; }
static void actions(const std::vector<MackieControl::Action>& actions, const MackieControl& mcu) {
    for (const auto& a : actions) std::cout << "A " << int(a.kind) << ' ' << int(a.target.kind) << ' ' << a.target.node << ' ' << a.target.param << ' ' << a.target.id << ' ' << bits(a.value) << ' ' << a.part << ' ' << a.on << '\n';
    std::cout << "M " << mcu.selected() << ' ' << mcu.page() << '\n';
}

int main() {
    MackieControl mcu;
    KnobFeedback back;
    double gain = .5;
    std::string line;
    while (std::getline(std::cin, line)) {
        std::istringstream in(line); std::string command; in >> command;
        if (command == "exit") break;
        if (command == "parse") {
            std::string text; in >> text; const auto bytes = unhex(text); const auto event = mackie::parse(bytes.data(), bytes.size());
            if (!event) std::cout << "N\n";
            else std::cout << "E " << int(event->kind) << ' ' << int(event->strip) << ' ' << event->pressed << ' ' << bits(event->value) << ' ' << event->steps << ' ' << int(event->note) << '\n';
        } else if (command == "handle") {
            std::string text; in >> text; const auto bytes = unhex(text); const auto st = state();
            actions(mcu.handle(st, source(st), bytes.data(), bytes.size(), [](const Assignment&) { return .5; }), mcu);
        } else if (command == "feedback") {
            int display; in >> display; const auto st = state();
            for (const auto& message : mcu.feedback(st, display != 0)) std::cout << "F " << hex(message) << '\n';
        } else if (command == "knobs") {
            std::string text; in >> text; gain = [&] { uint64_t bits = std::stoull(text, nullptr, 16); double value; std::memcpy(&value, &bits, sizeof value); return value; }();
            ControlGroup encoders; encoders.kind = "encoders"; encoders.count = 4; encoders.rows = {{"Assign 1"}, {"Assign 2"}};
            encoders.midi.device = "modx-m-usb"; encoders.midi.numbers = {17, 18, 19, 20, 21, 22, 23, 24}; encoders.midi.feedback = true;
            ControlGroup faders; faders.kind = "faders"; faders.count = 1; faders.midi.device = "modx-m-usb"; faders.midi.numbers = {70};
            ControlGroup relative = encoders; relative.midi.device = "smk37-elite"; relative.midi.encodings = {Encoding::Steps}; relative.midi.numbers = {38, 37, 36, 35, 34, 33, 32, 31};
            const std::vector<ControlGroup> groups{encoders, faders, relative};
            ResolvedControl one; one.control = "knob:1"; one.target = parameter(11, 7); one.group = 0; one.index = 0;
            ResolvedControl two = one; two.control = "knob:2"; two.target = parameter(11, 99); two.index = 1;
            ResolvedControl blank = one; blank.control = "knob:3"; blank.target = {}; blank.index = 2;
            ResolvedControl fader = one; fader.control = "fader:1"; fader.group = 1;
            ResolvedControl stepped = one; stepped.control = "knob:5"; stepped.group = 2;
            const std::vector<ResolvedControl> resolved{one, two, blank, fader, stepped};
            for (const auto& m : back.update(groups, resolved, {1}, [&](const Assignment& a) { return a.param == 7 ? gain : 1.0; }))
                std::cout << "K " << hex(m.device) << ' ' << m.port << ' ' << hex(std::vector<uint8_t>(m.bytes.begin(), m.bytes.end())) << '\n';
        } else if (command == "reset") { mcu.reset(); back.reset(); }
    }
}
