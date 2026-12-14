// SPDX-License-Identifier: AGPL-3.0-or-later
//
// A plugin worker is untrusted: what it writes into its shared block, the file under that block, its description and
// its control replies must not crash, corrupt or hold the engine. Each case runs oscairn-protocol-hostile-worker in one
// of its ways (OSCAIRN_TEST_WORKER_HOSTILE, hostile.rs) and checks the engine contains it.
//   oscairn-worker-hostile-test HOSTILE-WORKER SYSEX-FIXTURE pools|truncate|channels|parameters|flood|trickle
#include <oscairn/plugin_host.h>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

namespace
{
    int failures = 0;
    void check(bool ok, const std::string& what) { if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; } }
    constexpr uint32_t frames = 64;
    const char* echo = "org.oscairn.test.sysex-echo"; // no audio ports; SysEx in and out

    // Blocks of one SysEx message each through the echo: every message comes back whole.
    void echoes(oscairn::PluginHost& p, uint32_t blocks, const std::string& what)
    {
        for(uint32_t block = 0; block < blocks; ++block)
        {
            uint8_t bytes[]{0xF0, 0x7D, uint8_t(block & 0x7F), 0xF7};
            clap_event_midi_sysex_t x{};
            x.header = {sizeof(x), 0, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI_SYSEX, 0};
            x.buffer = bytes; x.size = sizeof bytes;
            const auto e = kick::clap::Event::from(x);
            check(p.process(nullptr, 0, nullptr, 0, frames, &e, 1, nullptr), what + ": block " + std::to_string(block));
            bool back = false; uint32_t count = 0;
            const auto* outputs = p.outputEvents(count);
            for(uint32_t i = 0; i < count; ++i)
            {
                const auto* h = outputs[i].header();
                if(h->space_id != CLAP_CORE_EVENT_SPACE_ID || h->type != CLAP_EVENT_MIDI_SYSEX) continue;
                const auto& y = *reinterpret_cast<const clap_event_midi_sysex_t*>(h);
                back = back || (y.size == sizeof bytes && std::memcmp(y.buffer, bytes, sizeof bytes) == 0);
            }
            check(back, what + ": block " + std::to_string(block) + "'s message echoed");
        }
    }

    // The block's places and its file are the engine's own: the worker's writes over the pools' offsets, and its cut of
    // the file, leave the engine running and the plugin echoing.
    void survives(const std::string& worker, const std::string& fixture, const std::string& way)
    {
        auto p = oscairn::loadPluginInWorker(worker, fixture, echo, 48000, frames, oscairn::ProcessingMode::Offline);
        echoes(*p, 20, way);
        check(p->failure().empty(), way + ": the worker kept running: " + p->failure());
    }

    // A description the block cannot be made for is refused at load.
    void refused(const std::string& worker, const std::string& fixture, const std::string& way)
    {
        std::string why;
        try { oscairn::loadPluginInWorker(worker, fixture, echo, 48000, frames, oscairn::ProcessingMode::Offline); }
        catch(const std::exception& e) { why = e.what(); }
        check(why.find("too many") != std::string::npos, way + ": the load refused: " + why);
    }

    // A request the worker never finishes answering ends within the reply timeout (1 s here), the worker failed.
    void bounded(const std::string& worker, const std::string& fixture, const std::string& way)
    {
        auto p = oscairn::loadPluginInWorker(worker, fixture, echo, 48000, frames, oscairn::ProcessingMode::Offline);
        const auto began = std::chrono::steady_clock::now();
        try { p->parameterText(0, 0); } catch(const std::exception&) {}
        const double seconds = std::chrono::duration<double>(std::chrono::steady_clock::now() - began).count();
        check(seconds < 10, way + ": the request ended after " + std::to_string(seconds) + " s");
        check(!p->failure().empty(), way + ": the worker failed");
    }
}

int main(int argc, char** argv)
{
    if(argc != 4) { std::fprintf(stderr, "usage: %s HOSTILE-WORKER SYSEX-FIXTURE WAY\n", argv[0]); return 2; }
    const std::string worker = argv[1], fixture = argv[2], way = argv[3];
#ifdef _WIN32
    _putenv_s("OSCAIRN_TEST_WORKER_HOSTILE", way.c_str());
#else
    setenv("OSCAIRN_TEST_WORKER_HOSTILE", way.c_str(), 1); // the worker inherits it
#endif
    try
    {
        if(way == "pools" || way == "truncate") survives(worker, fixture, way);
        else if(way == "channels" || way == "parameters") refused(worker, fixture, way);
        else if(way == "flood" || way == "trickle") bounded(worker, fixture, way);
        else { std::fprintf(stderr, "unknown way %s\n", way.c_str()); return 2; }
    }
    catch(const std::exception& e) { std::fprintf(stderr, "FAIL: %s\n", e.what()); return 1; }
    return failures ? 1 : 0;
}
