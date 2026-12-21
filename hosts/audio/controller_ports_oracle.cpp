// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for ControllerPorts. ProfileData is supplied by the Rust test's target shim;
// the test passes every profile as a file, so no built-in profile is needed here.
#include "ControllerPorts.h"
#include "oscairn/library.h"
#include "../common/SessionSetup.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <set>
#include <sstream>
#include <string>
#include <vector>

namespace oscairn {
std::filesystem::path dataHome() { return std::getenv("OSCAIRN_DATA_HOME"); }
void writeAtomically(const std::filesystem::path& file, const std::string& text) {
    std::filesystem::create_directories(file.parent_path());
    const auto temporary = file.parent_path() / ("." + file.filename().string() + ".oracle.tmp");
    { std::ofstream out(temporary, std::ios::binary | std::ios::trunc); out << text; }
    std::filesystem::rename(temporary, file);
}
namespace hardware { Capabilities fromProfile(std::string_view) { return {}; } }
}
namespace oscairn::standalone {
std::filesystem::path configurationFolder() { return std::getenv("OSCAIRN_CONFIG_HOME"); }
}
namespace oscairn {
bool validPhysicalControl(const std::string& control) {
    const auto colon = control.find(':');
    if (colon == std::string::npos) return false;
    const auto kind = control.substr(0, colon), number = control.substr(colon + 1);
    static const std::set<std::string> kinds{"knob", "fader", "button", "wheel", "strip", "jog", "pedal", "footswitch", "aftertouch", "breath", "lever", "joystick", "ribbon"};
    return kinds.count(kind) && !number.empty() && number.size() <= 3 && number[0] != '0' && std::all_of(number.begin(), number.end(), [](char c) { return c >= '0' && c <= '9'; });
}
namespace standalone { Profile Profile::desktop() { return Profile{}; } }
}

static std::string hex(const std::string& text) {
    static const char digits[] = "0123456789abcdef";
    std::string out;
    for (unsigned char c : text) { out.push_back(digits[c >> 4]); out.push_back(digits[c & 15]); }
    return out.empty() ? "-" : out;
}
static std::string unhex(const std::string& text) {
    if (text == "-") return {};
    std::string out;
    auto digit = [](char c) { return c <= '9' ? c - '0' : (c | 32) - 'a' + 10; };
    for (size_t i = 0; i + 1 < text.size(); i += 2) out.push_back(char((digit(text[i]) << 4) | digit(text[i + 1])));
    return out;
}
static std::vector<std::string> names(std::istringstream& in) {
    std::vector<std::string> out; std::string item;
    while (in >> item) out.push_back(unhex(item));
    return out;
}
static void list(const std::vector<oscairn::Control::MidiPort>& ports) {
    for (const auto& p : ports) {
        std::cout << "L " << hex(p.name) << ' ' << p.profiles.size();
        for (const auto& profile : p.profiles) std::cout << ' ' << hex(profile.id) << ':' << hex(profile.name);
        std::cout << ' ' << p.automatic << " C";
        for (const auto& id : p.chosen) std::cout << ' ' << hex(id);
        std::cout << " P";
        for (const auto& id : p.playing) std::cout << ' ' << hex(id);
        std::cout << ' ' << hex(p.use) << ' ' << p.ignored << '\n';
    }
}

template<typename T, typename F> static std::string joined(const std::vector<T>& values, F format) {
    if(values.empty()) return "-";
    std::string out;
    for(const auto& value : values) { if(!out.empty()) out += ','; out += format(value); }
    return out;
}
static std::string bits(double value) {
    uint64_t bits;
    std::memcpy(&bits, &value, sizeof bits);
    char text[17];
    std::snprintf(text, sizeof text, "%016llx", static_cast<unsigned long long>(bits));
    return text;
}
static void group(const oscairn::ControlGroup& g) {
    using namespace oscairn;
    std::cout << "Q " << int(g.role) << ' ' << hex(g.kind) << ' ' << g.count << ' '
              << joined(g.rows, [](const auto& r) { return hex(r.name) + ':' + std::to_string(int(r.bank)); }) << '|'
              << joined(g.modes, [](const auto& m) { return hex(m); }) << '|'
              << g.scenes << g.paged << g.switches << g.panic << g.jump << '|'
              << joined(g.functions, [](const auto& f) { return hex(f); }) << '|'
              << joined(g.follows, [](const auto& f) { return hex(f); }) << '|'
              << joined(g.rest, [](double v) { return bits(v); }) << '|'
              << hex(g.midi.device) << ' ' << g.midi.port << ' ' << g.midi.channel << ' '
              << joined(g.midi.channels, [](uint32_t c) { return std::to_string(c); }) << ' '
              << int(g.midi.message) << ' '
              << joined(g.midi.numbers, [](uint8_t n) { return std::to_string(int(n)); }) << ' '
              << joined(g.midi.encodings, [](Encoding e) { return std::to_string(int(e)); }) << ' '
              << joined(g.midi.steps, [](const auto& s) { return std::to_string(int(s[0])) + ':' + std::to_string(int(s[1])); }) << ' '
              << g.midi.latch << g.midi.feedback << '\n';
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    std::vector<std::string> files;
    for (int i = 1; i < argc; ++i) files.push_back(argv[i]);
    try {
        oscairn::host::ControllerPorts ports(files);
        std::string line;
        while (std::getline(std::cin, line)) {
            std::istringstream in(line); std::string command; in >> command;
            if (command == "exit") break;
            if (command == "set") { std::string item; std::vector<std::string> inputs; while (in >> item) inputs.push_back(unhex(item)); ports.setInputs(inputs); }
            else if (command == "list") list(ports.list());
            else if (command == "changes") std::cout << "C " << ports.changes() << '\n';
            else if (command == "choose") {
                std::string input, choice; in >> input >> choice;
                try {
                    if (choice == "auto") list(ports.choose(unhex(input), std::nullopt));
                    else if (choice == "none") list(ports.choose(unhex(input), std::vector<std::string>{}));
                    else { std::vector<std::string> ids; std::stringstream rest(choice); std::string id; while (std::getline(rest, id, ',')) ids.push_back(unhex(id)); list(ports.choose(unhex(input), ids)); }
                } catch (const std::exception& e) { std::cout << "E " << hex(e.what()) << '\n'; }
            } else if (command == "ignore") {
                std::string input; int ignored; in >> input >> ignored;
                try { list(ports.ignore(unhex(input), ignored != 0)); } catch (const std::exception& e) { std::cout << "E " << hex(e.what()) << '\n'; }
            } else if (command == "surfaces") {
                for (const auto& s : ports.surfaces()) std::cout << "S " << s.input << ' ' << hex(s.device) << ' ' << s.port << ' ' << s.display << '\n';
            } else if (command == "outputs") {
                for (const auto& o : ports.outputs(names(in))) std::cout << "O " << o.output << ' ' << hex(o.device) << ' ' << o.port << '\n';
            } else if (command == "applied") {
                const auto a = ports.applied();
                for (const auto& p : a.ports) std::cout << "P " << hex(p.input) << ' ' << hex(p.device) << ' ' << p.port << '\n';
                for (const auto& name : a.ignored) std::cout << "I " << hex(name) << '\n';
                for(const auto& g : a.groups) group(g);
                std::cout << "G " << a.groups.size() << '\n';
            }
        }
    } catch (const std::exception& e) { std::cout << "X " << hex(e.what()) << '\n'; return 1; }
}
