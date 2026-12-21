// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0052 slice 9 (oscairn.item-choice/draft-1): set_item and get_item while processing,
// in process and in a worker, with two pickers of one type, a mode filter, zero RT allocations,
// refusal leaving state unchanged with its message, and NULL restoring the built-in model.
//   oscairn-item-choice-test WORKER FIXTURE.clap
#include "AllocationGuard.h"
#include <oscairn/plugin_host.h>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <thread>
#include <vector>

namespace
{
    std::atomic<int> failures{0};
    void check(bool ok, const std::string& what)
    {
        if (!ok) {
            std::fprintf(stderr, "FAIL: %s\n", what.c_str());
            ++failures;
        }
    }

    bool near(float a, float b) { return std::fabs(a - b) < 1e-4f; }

    // A worker can need more than one block under a sanitizer. Poll for a bounded time rather than
    // assuming a fixed sleep is enough, and check the predicate once more at the deadline.
    template<typename Predicate>
    bool waitFor(Predicate predicate)
    {
        for (int tries = 0; tries < 200; ++tries) {
            if (predicate()) return true;
            std::this_thread::sleep_for(std::chrono::milliseconds(2));
        }
        return predicate();
    }

    oscairn_item_t makeItem(const char* type, const char* id, const char* name, const char* sha256, const std::string& path, uint32_t version = 1)
    {
        oscairn_item_t item{};
        std::snprintf(item.type, sizeof item.type, "%s", type);
        std::snprintf(item.id, sizeof item.id, "%s", id);
        std::snprintf(item.name, sizeof item.name, "%s", name);
        std::snprintf(item.sha256, sizeof item.sha256, "%s", sha256);
        std::snprintf(item.path, sizeof item.path, "%s", path.c_str());
        item.version = version;
        return item;
    }

    kick::clap::Event noteOn()
    {
        return kick::clap::Event::note(true, 60, 1.0, 0, 0, 0, 1);
    }

    kick::clap::Event setModeEvent(double mode)
    {
        clap_event_param_value_t p{};
        p.header = {sizeof(p), 0, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, 0};
        p.param_id = 9; p.note_id = -1; p.port_index = -1; p.channel = -1; p.key = -1; p.value = mode;
        return kick::clap::Event::from(p);
    }

    std::string writeModel(const std::filesystem::path& dir, const char* name, const char* content)
    {
        const auto p = dir / name;
        std::ofstream f(p, std::ios::binary | std::ios::trunc);
        f << content;
        return p.string();
    }

    void expectRefused(oscairn::PluginHost& host, const std::string& picker, const std::string& type,
                       const oscairn_item_t* item, const std::string& expectedSubstr, const std::string& label)
    {
        bool threw = false;
        std::string message;
        try {
            host.setItem(picker, type, item);
        } catch (const std::exception& e) {
            threw = true;
            message = e.what();
        }
        check(threw, label + ": expected refusal");
        check(message.find(expectedSubstr) != std::string::npos,
              label + ": expected message containing '" + expectedSubstr + "', got '" + message + "'");
    }

    void exercise(const std::string& label, const std::shared_ptr<oscairn::PluginHost>& host,
                  const std::shared_ptr<oscairn::PluginHost>& withoutExt, const std::filesystem::path& dir, bool guardRtAlloc)
    {
        constexpr uint32_t frames = 64;
        const auto pathA = writeModel(dir, "model_a.json", "{\"scale\": 0.5}");
        const auto pathB = writeModel(dir, "model_b.json", "{\"scale\": 1.5, \"fits\": [2]}");
        const auto pathC = writeModel(dir, "model_c.json", "{\"scale\": 0.25}");
        const auto pathBad = writeModel(dir, "bad.json", "{not valid}");

        const auto itemA = makeItem("org.kick.test.model", "id-a", "Model A",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", pathA, 1);
        const auto itemB = makeItem("org.kick.test.model", "id-b", "Model B",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", pathB, 1);
        const auto itemC = makeItem("org.kick.test.model", "id-c", "Model C",
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc", pathC, 1);
        const auto itemV2 = makeItem("org.kick.test.model", "id-v2", "Model V2",
            "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd", pathA, 2);
        const auto itemBad = makeItem("org.kick.test.model", "id-bad", "Bad Model",
            "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee", pathBad, 1);

        // Plugin without oscairn.item-choice/draft-1.
        check(!withoutExt->hasItemChoice(), label + ": synth has no item choice");
        check(!withoutExt->getItem("primary").has_value(), label + ": synth getItem is empty");
        expectRefused(*withoutExt, "primary", "org.kick.test.model", nullptr, "does not support item choice", label + ": synth setItem");

        // Plugin with oscairn.item-choice/draft-1 starts at built-in for both pickers.
        check(host->hasItemChoice(), label + ": stepped has item choice");
        check(!host->getItem("primary").has_value(), label + ": primary starts built-in");
        check(!host->getItem("filtered").has_value(), label + ": filtered starts built-in");
        check(!host->getItem("unknown").has_value(), label + ": unknown picker getItem is empty");

        std::vector<float> left(frames, 0.f), right(frames, 0.f);
        float* outs[2]{left.data(), right.data()};
        auto render = [&](const kick::clap::Event* ev, uint32_t count) {
            if (guardRtAlloc) forbidAllocation = true;
            const bool ok = host->process(nullptr, 0, outs, 2, frames, ev, count, nullptr);
            if (guardRtAlloc) forbidAllocation = false;
            check(ok, label + ": process succeeded");
        };

        // Start a note: built-in plays 0.5 on both channels.
        const auto on = noteOn();
        render(&on, 1);
        check(near(left[0], 0.5f) && near(right[0], 0.5f), label + ": initial built-in output");

        // Concurrent processing on an audio thread while main thread calls setItem and getItem.
        std::atomic<bool> stopAudio{false};
        std::atomic<float> lastLeft{0.f}, lastRight{0.f};
        std::atomic<int> blocks{0};
        std::thread audioThread([&] {
            std::vector<float> l(frames, 0.f), r(frames, 0.f);
            float* o[2]{l.data(), r.data()};
            while (!stopAudio.load(std::memory_order_acquire)) {
                if (guardRtAlloc) forbidAllocation = true;
                const bool ok = host->process(nullptr, 0, o, 2, frames, nullptr, 0, nullptr);
                if (guardRtAlloc) forbidAllocation = false;
                if (!ok) { ++failures; break; }
                lastLeft.store(l[frames - 1], std::memory_order_release);
                lastRight.store(r[frames - 1], std::memory_order_release);
                blocks.fetch_add(1, std::memory_order_release);
                std::this_thread::sleep_for(std::chrono::microseconds(200));
            }
        });

        check(waitFor([&] { return blocks.load(std::memory_order_acquire) >= 2; }), label + ": audio thread started");

        // Choose itemA on "primary" while audio thread is actively processing.
        host->setItem("primary", "org.kick.test.model", &itemA);
        const auto gotA = host->getItem("primary");
        check(gotA.has_value() && gotA->first == "id-a" && gotA->second == itemA.sha256, label + ": getItem primary after set");
        check(!host->getItem("filtered").has_value(), label + ": filtered still built-in");

        // Wait for a later block to play the new model (0.5 * 0.5 = 0.25 on left, 0.5 on right).
        const int before = blocks.load(std::memory_order_acquire);
        waitFor([&] {
            host->service();
            return blocks.load(std::memory_order_acquire) > before + 2 && near(lastLeft.load(std::memory_order_acquire), 0.25f);
        });
        check(near(lastLeft.load(std::memory_order_acquire), 0.25f), label + ": primary plays new model while processing");
        check(near(lastRight.load(std::memory_order_acquire), 0.5f), label + ": filtered stays built-in while primary changes");

        // Swap primary again while processing to exercise retirement mailbox and reclamation via service().
        host->setItem("primary", "org.kick.test.model", &itemC);
        const int before2 = blocks.load(std::memory_order_acquire);
        waitFor([&] {
            host->service();
            return blocks.load(std::memory_order_acquire) > before2 + 2 && near(lastLeft.load(std::memory_order_acquire), 0.125f);
        });
        check(near(lastLeft.load(std::memory_order_acquire), 0.125f), label + ": primary plays second model (0.125)");

        // Restore primary to itemA before stopping background thread.
        host->setItem("primary", "org.kick.test.model", &itemA);
        const int before3 = blocks.load(std::memory_order_acquire);
        waitFor([&] {
            host->service();
            return blocks.load(std::memory_order_acquire) > before3 + 2 && near(lastLeft.load(std::memory_order_acquire), 0.25f);
        });
        check(near(lastLeft.load(std::memory_order_acquire), 0.25f), label + ": primary back to 0.25");

        stopAudio.store(true, std::memory_order_release);
        audioThread.join();
        host->service();

        // Mode-filtered picker: mode is 0, itemB fits [2] only -> refused, nothing changes.
        expectRefused(*host, "filtered", "org.kick.test.model", &itemB, "does not fit the current mode", label + ": mode mismatch refusal");
        check(!host->getItem("filtered").has_value(), label + ": filtered unchanged after mode refusal");
        render(nullptr, 0);
        check(near(left[0], 0.25f) && near(right[0], 0.5f), label + ": output unchanged after mode refusal");

        // Switch mode to 2, then choose itemB on "filtered".
        const auto mode2 = setModeEvent(2.0);
        render(&mode2, 1);
        host->service();
        host->setItem("filtered", "org.kick.test.model", &itemB);
        const auto gotB = host->getItem("filtered");
        check(gotB.has_value() && gotB->first == "id-b" && gotB->second == itemB.sha256, label + ": getItem filtered in mode 2");
        render(nullptr, 0);
        check(near(left[0], 0.25f) && near(right[0], 0.75f), label + ": filtered plays 0.75 in mode 2");

        // Mode changes to 3 inside process(): built-in (0.5) plays from THAT EXACT BLOCK on, with zero allocations!
        const auto mode3 = setModeEvent(3.0);
        render(&mode3, 1);
        check(near(left[0], 0.25f) && near(right[0], 0.5f), label + ": filtered falls back to built-in in mode 3 from that block on");

        // Mode changes back to 2: model B (0.75) plays again from that exact block on!
        render(&mode2, 1);
        check(near(left[0], 0.25f) && near(right[0], 0.75f), label + ": filtered resumes model B when mode returns to 2");

        // Refusals: unknown picker, wrong type, version > 1, malformed document -> none change state.
        expectRefused(*host, "nope", "org.kick.test.model", &itemA, "Unknown picker", label + ": unknown picker");
        expectRefused(*host, "primary", "org.kick.test.other", &itemA, "Unsupported item type", label + ": wrong type");
        expectRefused(*host, "primary", "org.kick.test.model", &itemV2, "Unsupported model version", label + ": version above max");
        expectRefused(*host, "primary", "org.kick.test.model", &itemBad, "Malformed model document", label + ": malformed doc");
        const auto stillA = host->getItem("primary");
        const auto stillB = host->getItem("filtered");
        check(stillA.has_value() && stillA->first == "id-a", label + ": primary intact after refusals");
        check(stillB.has_value() && stillB->first == "id-b", label + ": filtered intact after refusals");
        render(nullptr, 0);
        check(near(left[0], 0.25f) && near(right[0], 0.75f), label + ": audio intact after refusals");

        // Hostile inputs: empty picker, oversized picker.
        expectRefused(*host, "", "org.kick.test.model", nullptr, "Invalid", label + ": empty picker");
        expectRefused(*host, std::string(200, 'a'), "org.kick.test.model", nullptr, "Invalid", label + ": oversized picker");

        // NULL gives built-in (never refused), get_item returns empty, audio returns to 0.5 on both channels.
        host->setItem("primary", "org.kick.test.model", nullptr);
        host->setItem("filtered", "org.kick.test.model", nullptr);
        check(!host->getItem("primary").has_value(), label + ": primary built-in after NULL");
        check(!host->getItem("filtered").has_value(), label + ": filtered built-in after NULL");
        render(nullptr, 0);
        host->service();
        check(near(left[0], 0.5f) && near(right[0], 0.5f), label + ": both channels play built-in after NULL");
    }
}

int main(int argc, char** argv)
{
    if (argc < 3) {
        std::fprintf(stderr, "Usage: %s WORKER FIXTURE.clap\n", argv[0]);
        return 2;
    }
    const std::string worker = argv[1], fixture = argv[2];
    const auto dir = std::filesystem::temp_directory_path() / ("oscairn-item-choice-" + std::to_string(std::chrono::steady_clock::now().time_since_epoch().count()));
    std::filesystem::create_directories(dir);
    try {
        constexpr double rate = 44100;
        constexpr uint32_t frames = 64;
        {
            auto local = oscairn::loadPlugin(fixture, "org.kick.test.stepped", rate, frames, oscairn::ProcessingMode::Realtime);
            auto synth = oscairn::loadPlugin(fixture, "org.kick.test.synth", rate, frames, oscairn::ProcessingMode::Realtime);
            exercise("in-process", local, synth, dir, true);
        }
        {
            // Offline mode gives no tight RT deadline to miss under ThreadSanitizer on a busy machine (matching worker_host.cpp).
            auto remote = oscairn::loadPluginInWorker(worker, fixture, "org.kick.test.stepped", rate, frames, oscairn::ProcessingMode::Offline);
            auto synth = oscairn::loadPluginInWorker(worker, fixture, "org.kick.test.synth", rate, frames, oscairn::ProcessingMode::Offline);
            exercise("worker", remote, synth, dir, false);
        }
    } catch (const std::exception& e) {
        std::fprintf(stderr, "FAIL: unexpected exception: %s\n", e.what());
        ++failures;
    }
    std::error_code ec;
    std::filesystem::remove_all(dir, ec);
    if (failures.load()) {
        std::fprintf(stderr, "%d failure(s)\n", failures.load());
        return 1;
    }
    std::printf("ok: item-choice in-process and worker\n");
    return 0;
}
