// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for Profile.cpp, DesktopProfile.cpp and SessionSetup.cpp, compiled untouched with the core's hardware reader.
// ProfileData.h comes from the Rust test, with its built-in profiles; oscairn/control.h is shim/'s, which prints each call.
#include "../../Profile.h"
#include "../../SessionSetup.h"
#include <algorithm>
#include <cstring>
#include <fstream>
#include <iterator>
#include <set>

using namespace oscairn::standalone;

namespace oscairn
{
    std::string hex(const std::string& text)
    {
        static const char digits[] = "0123456789abcdef";
        std::string out = "=";
        for(const unsigned char c : text) { out += digits[c >> 4]; out += digits[c & 15]; }
        return out;
    }
    std::string platform() { return "test"; }
    // core/control/src/parts.cpp's.
    bool validPhysicalControl(const std::string& control)
    {
        const auto colon = control.find(':');
        if(colon == std::string::npos) return false;
        const auto kind = control.substr(0, colon), number = control.substr(colon + 1);
        static const std::set<std::string> kinds{"knob", "fader", "button", "wheel", "strip", "jog", "pedal", "footswitch", "aftertouch", "breath", "lever", "joystick", "ribbon"};
        return kinds.count(kind) && !number.empty() && number.size() <= 3 && number[0] != '0' && std::all_of(number.begin(), number.end(), [](char c) { return c >= '0' && c <= '9'; });
    }
}

namespace
{
    using oscairn::hex;

    void put(const std::string& v) { std::cout << ' ' << hex(v); }
    void put(int v) { std::cout << ' ' << v; }
    void put(uint32_t v) { std::cout << ' ' << v; }
    void put(uint64_t v) { std::cout << ' ' << v; }
    void put(bool v) { std::cout << ' ' << int(v); }
    void put(double v) { uint64_t bits; std::memcpy(&bits, &v, sizeof bits); if(v != v) std::cout << " nan"; else std::cout << ' ' << std::hex << bits << std::dec; }
    void put(float v) { put(double(v)); }
    template<class T> void put(const std::optional<T>& v) { if(v) put(*v); else std::cout << " none"; }
    template<class A, class B> void put(const std::pair<A, B>& v);
    template<class T, size_t N> void put(const std::array<T, N>& v) { for(const auto& e : v) put(e); }
    template<class T> void put(const std::vector<T>& v) { std::cout << " ["; for(const auto& e : v) put(e); std::cout << " ]"; }
    template<class A, class B> void put(const std::pair<A, B>& v) { put(v.first); put(v.second); }
    template<class... T> void line(const char* label, const T&... values) { std::cout << label; (put(values), ...); std::cout << '\n'; }

    void dump(const oscairn::host::AudioConfiguration& a)
    {
        std::vector<std::pair<int, std::string>> keys;
        for(const auto& [code, function] : a.inputKeyMap) keys.push_back({code, function});
        line("options", a.inputDevice, a.outputDevice, a.inputs, a.outputs, a.explicitOutputs, a.bufferFrames, a.deviceChannels, a.sampleRate, a.panelDevice, a.panelMap,
             a.keyboardDevice, a.keyboardLocalOff, a.inputKeys, keys);
    }

    void dump(const Profile& p)
    {
        line("id", p.id, p.name);
        line("platform", p.platform.os, p.platform.cpu, p.platform.runtime, p.platform.board);
        const auto& c = p.compute;
        line("compute", c.cores, c.realtimeCores, c.memory, c.storage, c.osMemory, c.performanceMemory, c.audioThreadCores, c.workerAllowance, c.workerSpin, c.workerDeadline,
             c.deadlineSlack, c.pluginHosts, c.ownHost, c.captureSeconds, c.captureBufferMax, c.availableMemory, c.workers, c.workerExtraBlock, c.engineAudioCores,
             c.workerAudioCores, c.reservedAppMemory);
        const auto& a = p.audio;
        line("audio", a.inputs, a.outputs, a.rates, a.block, a.headphones, a.device.name, a.device.channels, a.device.rate, a.device.outputs, a.device.inputs);
        for(const auto& g : p.controls)
        {
            line("control", g.kind, g.count, g.role, g.paging, g.modes, g.functions, g.follows, g.rest, g.target);
            for(const auto& r : g.rows) line("row", r.name, r.bank);
            const auto& m = g.midi;
            if(m.channel) line("message", m.port, m.channel, m.channels, m.cc, m.notes, m.pitchBend, m.pressure, m.encodings, m.steps, m.button, m.feedback);
        }
        for(const auto& s : p.screens) line("screen", s.width, s.height, s.touch, s.surface, s.layout, s.diagonal, s.theme, s.textEntry, s.density(), s.scale());
        line("midi", p.midi.din, p.midi.usbDevice, p.midi.usbHost);
        for(const auto& o : p.midi.ports) line("port", o.name, o.index, o.protocol, o.ignore, o.display);
        line("cv", p.cv.inputs, p.cv.outputs);
        line("panel", p.panel.protocol, p.panel.device, p.panel.map);
        line("keyboard", p.keyboard.protocol, p.keyboard.device, p.keyboard.localOff);
        line("inputKeys", p.inputKeys.protocol, p.inputKeys.name, p.inputKeys.keys);
        for(const auto& h : p.hardware.accelerators)
            line("accelerator", h.id, h.kind, h.abi, h.device, h.firmware.id, h.firmware.version, h.operations, h.banks, h.regions, h.voices, h.parts, h.memory, h.clock,
                 h.pipelineFrames, h.offline, int(h.evidence));
        for(const auto& k : p.hardware.clocks) line("clock", k.id, k.rate, k.driftPpm, k.leadMicros, k.queue, k.cancel, int(k.evidence));
        line("network", p.network.ethernet, p.network.wifi, p.battery);
        line("flags", p.onScreenKeyboard, p.rolandNextBoot, p.hideOfficial);
        line("install", p.install.method, p.install.update, p.install.userData, p.install.systems);
        line("apps", p.reliability, p.apps, p.alwaysAvailable, p.estimated);
        for(const auto& r : p.repositories) line("repository", r.address, r.key, r.name);
        line("budget", p.cpuBudget(), p.memoryBudget(), p.memoryClasses(), p.memoryMargin());
        oscairn::host::AudioConfiguration audio;
        p.configureAudio(audio);
        dump(audio);
    }

    template<class F> void answer(F&& f)
    {
        try { f(); }
        catch(const std::invalid_argument& e) { std::cout << "error " << hex(e.what()) << '\n'; }
        std::cout << "end\n";
    }
}

int main(int argc, char** argv)
{
    const std::string mode = argc > 1 ? argv[1] : "";
    if(mode == "parse") // each line of standard input: a document, in hex
        for(std::string text; std::getline(std::cin, text);)
        {
            std::string json;
            for(size_t i = 0; i + 1 < text.size(); i += 2) json += char(std::stoi(text.substr(i, 2), nullptr, 16));
            answer([&] { dump(Profile::parse(json)); });
        }
    else if(mode == "load" && argc == 3) answer([&] { dump(loadProfile(argv[2])); });
    else if(mode == "read" && argc == 3) answer([&] { dump(readProfile(argv[2])); });
    else if(mode == "session" && argc == 4) // PROFILE SHELL
        answer([&] { oscairn::Control c; setUpSession(c, loadProfile(argv[2]), std::stoull(argv[3])); });
    else if(mode == "apply" && argc >= 4) // PROFILE PROGRAM [OPTION VALUE]...
        answer([&] {
            oscairn::host::AudioConfiguration audio;
            for(int i = 4; i + 1 < argc; i += 2) audio.setOption(argv[i], argv[i + 1]);
            applyDeviceProfile(audio, loadProfile(argv[2]), argv[3]);
            dump(audio);
            for(const auto* name : {"RELIABILITY", "AUDIO_THREAD_CORES", "WORKER_BUDGET_US", "WORKER_SPIN_US", "WORKER_DEADLINE", "DEADLINE_SLACK_US", "PLUGIN_HOSTS", "OWN_HOST",
                                    "WORKERS", "WORKER_EXTRA_BLOCK", "ENGINE_AUDIO_CORES", "WORKER_AUDIO_CORES"})
                if(const auto* value = std::getenv((std::string("OSCAIRN_") + name).c_str())) line(name, std::string(value));
        });
    else if(mode == "capture" && argc == 4) std::cout << readCaptureSeconds(argv[2], loadProfile(argv[3])) << '\n'; // FOLDER PROFILE
    else if(mode == "keep" && argc == 4) writeCaptureSeconds(argv[2], std::stod(argv[3])); // FOLDER SECONDS
    else return 2;
    return 0;
}
