// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0051 step 6 (oscairn.widget-data/draft-1): the feeds of a plugin, in process and in a worker: what
// is read when, what a hostile plugin's feeds become, and a feed that stalls while the audio goes on.
//   oscairn-widget-data-test WORKER FIXTURE.clap
#include "AllocationGuard.h"
#include <oscairn/plugin_host.h>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <thread>
#include <vector>

namespace
{
    using Clock = std::chrono::steady_clock;
    std::atomic<int> failures{0};
    void check(bool ok, const std::string& what)
    {
        if (!ok) {
            std::fprintf(stderr, "FAIL: %s\n", what.c_str());
            ++failures;
        }
    }

    // A worker can need more than one block under a sanitizer: polled for a bounded time.
    template<typename Predicate>
    bool waitFor(Predicate predicate)
    {
        for (int tries = 0; tries < 1000; ++tries) {
            if (predicate()) return true;
            std::this_thread::sleep_for(std::chrono::milliseconds(2));
        }
        return predicate();
    }

    kick::clap::Event setMode(double mode)
    {
        clap_event_param_value_t p{};
        p.header = {sizeof(p), 0, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, 0};
        p.param_id = 9; p.note_id = -1; p.port_index = -1; p.channel = -1; p.key = -1; p.value = mode;
        return kick::clap::Event::from(p);
    }

    void exercise(const std::string& label, oscairn::PluginHost& host, oscairn::PluginHost& without, bool worker)
    {
        constexpr uint32_t frames = 64;
        std::vector<float> left(frames), right(frames);
        float* outs[2]{left.data(), right.data()};
        auto render = [&](const kick::clap::Event* event) { // feed_changed is called in here: no allocation
            if (!worker) forbidAllocation = true;
            const bool ok = host.process(nullptr, 0, outs, 2, frames, event, event ? 1 : 0, nullptr);
            if (!worker) forbidAllocation = false;
            check(ok, label + ": process");
        };
        // Values of a feed, whatever its revision was. The host reads one at most 30 times a second.
        auto read = [&](const char* name) { const auto feed = host.widgetFeed(name, {}); return feed && feed->values ? *feed->values : std::vector<float>{}; };

        check(!without.widgetFeed("curve", {}), label + ": a plugin without the extension has no feed");
        for (const char* name : {"taken", "none", "long", "", "unknown"})
            check(!host.widgetFeed(name, {}), label + ": no feed '" + name + "'");

        // Numbers that are not finite are 0; the same revision asked again brings no numbers.
        render(nullptr);
        const auto first = host.widgetFeed("curve", {});
        check(first && first->values == std::vector<float>{0, 0, 0}, label + ": curve");
        if (!first) return;
        const auto again = host.widgetFeed("curve", first->revision);
        check(again && again->revision == first->revision && !again->values, label + ": an unchanged feed brings no numbers");

        // One that follows the state: a count past its room is its room, and it is read again only after feed_changed.
        const std::vector<float> once{1, -1, -1, -1, -1, -1, -1, -1}, twice{2, -1, -1, -1, -1, -1, -1, -1};
        check(read("frames") == once, label + ": frames");
        std::this_thread::sleep_for(std::chrono::milliseconds(50));
        check(read("frames") == once, label + ": frames not read again without feed_changed");

        const auto mode2 = setMode(2), mode3 = setMode(3), mode4 = setMode(4);
        render(&mode2);
        check(waitFor([&] { return read("curve") == std::vector<float>{2, 0, 0}; }), label + ": curve follows its parameter");
        check(waitFor([&] { return read("frames") == twice; }), label + ": frames read again after feed_changed");
        std::this_thread::sleep_for(std::chrono::milliseconds(50));
        check(read("frames") == twice, label + ": one feed_changed is one more read");
        const auto changed = host.widgetFeed("curve", first->revision);
        check(changed && changed->revision != first->revision && changed->values, label + ": a changed feed brings its numbers");

        // At most 30 reads a second, however often it is asked: "frames" counts its reads.
        const auto from = Clock::now();
        float reads = 2;
        while (Clock::now() - from < std::chrono::milliseconds(300)) { render(&mode2); if (const auto v = read("frames"); !v.empty()) reads = v[0]; }
        const auto took = std::chrono::duration<double>(Clock::now() - from).count();
        check(reads > 2 && reads - 2 <= took * 30 + 2, label + ": " + std::to_string(reads - 2) + " reads in " + std::to_string(took) + " s");

        if (!worker) return;
        // A read that takes 400 ms: no answer, soon; the audio goes on; and the late answer is never taken for another's.
        render(&mode4);
        std::atomic<bool> stop{false};
        std::atomic<int> blocks{0};
        std::thread audio([&] {
            std::vector<float> l(frames), r(frames);
            float* o[2]{l.data(), r.data()};
            while (!stop) { if (!host.process(nullptr, 0, o, 2, frames, nullptr, 0, nullptr)) ++failures; ++blocks; std::this_thread::sleep_for(std::chrono::microseconds(500)); }
        });
        std::this_thread::sleep_for(std::chrono::milliseconds(50)); // past the 30 a second
        const auto asked = Clock::now();
        const int before = blocks;
        check(!host.widgetFeed("curve", {}), label + ": a stalled feed gives no numbers");
        check(!host.widgetFeed("frames", {}), label + ": nor does another while it is stalled");
        const auto waited = std::chrono::duration<double>(Clock::now() - asked).count();
        check(waited < .35, label + ": given up after " + std::to_string(waited) + " s");
        host.service();
        std::string text;
        try { text = host.parameterText(8, 1); } catch (const std::exception& e) { text = e.what(); }
        check(text == "1.5 s", label + ": another request gets its own answer after the stall, got '" + text + "'");
        check(blocks > before, label + ": the audio went on");
        stop = true;
        audio.join();
        render(&mode3);
        check(waitFor([&] { return read("curve") == std::vector<float>{3, 0, 0}; }), label + ": the feed is back after its stall");
    }
}

int main(int argc, char** argv)
{
    if (argc < 3) {
        std::fprintf(stderr, "Usage: %s WORKER FIXTURE.clap\n", argv[0]);
        return 2;
    }
    const std::string worker = argv[1], fixture = argv[2];
    try {
        constexpr double rate = 44100;
        const auto local = [&](const char* id) { return oscairn::loadPlugin(fixture, id, rate, 64, oscairn::ProcessingMode::Realtime); };
        // Offline: no deadline to miss under ThreadSanitizer on a busy machine (as item_choice.cpp).
        const auto remote = [&](const char* id) { return oscairn::loadPluginInWorker(worker, fixture, id, rate, 64, oscairn::ProcessingMode::Offline); };
        exercise("in-process", *local("org.kick.test.stepped"), *local("org.kick.test.synth"), false);
        exercise("worker", *remote("org.kick.test.stepped"), *remote("org.kick.test.synth"), true);
#ifndef _WIN32
        setenv("KICK_FIXTURE_FEEDS_INCOMPLETE", "1", 1);
        std::string refused;
        try { local("org.kick.test.stepped"); } catch (const std::exception& e) { refused = e.what(); }
        check(refused.find("Incomplete widget-data interface") != std::string::npos, "a table missing a function is refused, got '" + refused + "'");
#endif
    } catch (const std::exception& e) {
        std::fprintf(stderr, "FAIL: unexpected exception: %s\n", e.what());
        ++failures;
    }
    if (failures.load()) return 1;
    std::printf("ok: widget-data in process and in a worker\n");
    return 0;
}
