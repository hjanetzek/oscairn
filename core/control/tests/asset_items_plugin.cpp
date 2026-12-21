// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0052 slice 2: oscairn.assets draft 5's list gives a plugin, in the engine's process and in a worker, every field of
// the items assets.items lists, in its order and under its cap, and from process() nothing. The fixture's state asks for
// the list at its load (the main thread) and from its next process() call, and its saved state says what it got.
#include "oscairn/session.h"
#include "../../plugin-host/src/StateFiles.h"
#include <algorithm>
#include <array>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <sstream>

using namespace oscairn;
namespace fs = std::filesystem;

namespace
{
    int failures = 0;
    void check(bool ok, const std::string& what) { if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; } }
    std::string read(const fs::path& f) { std::ifstream in(f, std::ios::binary); std::stringstream s; s << in.rdbuf(); return s.str(); }
    const std::string type = "com.example.models.model";

    // What the fixture should have read: assets.items' answer, as the fixture writes it.
    std::string expectedItems(Session& s, uint32_t maxVersion)
    {
        const auto r = s.assetItems(type, maxVersion);
        std::string out = std::to_string(r.items.size()) + '\n';
        for(const auto& i : r.items) out += type + '\t' + i.id + '\t' + i.name + '\t' + i.hash + '\t' + i.library + '\t' + i.path + '\t' + std::to_string(i.version) + '\n';
        return out + "past 0\n";
    }
    std::string expected(Session& s, uint32_t maxVersion) { return expectedItems(s, maxVersion) + "process 0 0\n"; }

    // The fixture's listing during plugin->init(), on a freshly added plugin with no state->load().
    void listedOnInit(const std::string& fixture, const fs::path& dir, uint32_t maxVersion, bool worker)
    {
        constexpr uint32_t frames = 64;
        ::setenv("KICK_FIXTURE_LIST_ON_INIT", type.c_str(), 1);
        const auto ver = std::to_string(maxVersion);
        ::setenv("KICK_FIXTURE_LIST_MAX_VERSION", ver.c_str(), 1);
        struct Unset { ~Unset() { ::unsetenv("KICK_FIXTURE_LIST_ON_INIT"); ::unsetenv("KICK_FIXTURE_LIST_MAX_VERSION"); } } unset;
        Session s(48000, frames);
        s.setBundledPlugins(fs::path(fixture).parent_path());
        s.add("lister", fixture, "org.kick.test.midi");
        s.commit();
        const auto instances = s.engineTiming(false).instances;
        check(!instances.empty() && std::all_of(instances.begin(), instances.end(), [&](const auto& i) { return (i.worker == "engine") != worker; }),
              std::string("the init() fixture plays ") + (worker ? "in a worker" : "in the engine"));
        const auto after = dir / ("init-" + std::to_string(maxVersion) + "-" + std::to_string(worker));
        fs::remove_all(after);
        s.saveState(s.nodeId("lister"), after.string());
        const auto bytes = read(after / "state.clap");
        const std::string answer = bytes.size() > sizeof(double) + 1 && bytes[sizeof(double)] == '\x04' ? bytes.substr(sizeof(double) + 1) : "(no answer)";
        const auto want = expectedItems(s, maxVersion);
        if(answer != want) std::fprintf(stderr, "the fixture init() read:\n%s\nassets.items:\n%s\n", answer.c_str(), want.c_str());
        check(answer == want, "the fixture's init() list is assets.items' (maxVersion " + std::to_string(maxVersion) + ", worker " + std::to_string(worker) + ")");
    }

    // The fixture's listing, in a Performance loaded with its state asking for it, after a few blocks.
    std::string listed(const std::string& fixture, const fs::path& dir, uint32_t maxVersion, bool worker)
    {
        constexpr uint32_t frames = 64;
        std::string answer;
        {
            Session s(48000, frames);
            s.setBundledPlugins(fs::path(fixture).parent_path());
            s.add("lister", fixture, "org.kick.test.midi");
            s.commit();
            const auto saved = dir / ("saved-" + std::to_string(maxVersion));
            fs::remove_all(saved);
            s.savePerformance(saved.string());
            const double gain = .5;
            std::string state(reinterpret_cast<const char*>(&gain), sizeof gain);
            state += '\x03' + type + '\0' + std::to_string(maxVersion);
            int replaced = 0;
            for(const auto& f : fs::recursive_directory_iterator(saved))
                if(f.is_regular_file() && f.path().filename() == "state.clap") { std::ofstream(f.path(), std::ios::binary | std::ios::trunc) << state; ++replaced; }
            check(replaced == 1, "the saved Performance holds the fixture's state once");
            s.loadPerformance(saved.string());
            const auto instances = s.engineTiming(false).instances;
            check(!instances.empty() && std::all_of(instances.begin(), instances.end(), [&](const auto& i) { return (i.worker == "engine") != worker; }),
                  std::string("the fixture plays ") + (worker ? "in a worker" : "in the engine"));
            std::array<float, frames> l{}, r{};
            float* out[2]{l.data(), r.data()};
            for(int i = 0; i < 8; ++i) { s.service(); s.process(out, frames); }
            const auto after = dir / "after";
            fs::remove_all(after);
            s.saveState(s.nodeId("lister"), after.string());
            const auto bytes = read(after / "state.clap");
            const auto at = bytes.find('\0', sizeof(double) + 1), listing = at == std::string::npos ? at : bytes.find('\0', at + 1);
            answer = listing == std::string::npos ? "(no answer)" : bytes.substr(listing + 1);
            if(answer != expected(s, maxVersion)) std::fprintf(stderr, "the fixture read:\n%s\nassets.items:\n%s\n", answer.c_str(), expected(s, maxVersion).c_str());
            check(answer == expected(s, maxVersion), "the fixture's list is assets.items' (maxVersion " + std::to_string(maxVersion) + ")");
        }
        return answer;
    }
}

int main(int argc, char** argv)
{
    if(argc != 6) { std::fprintf(stderr, "usage: %s FIXTURE.clap WORKER ONE.olib TWO.olib MANY.olib\n", argv[0]); return 2; }
    try
    {
        state_files::TemporaryDirectory home;
        ::setenv("OSCAIRN_DATA_HOME", (home.path / "data").c_str(), 1);
        {
            Session s(48000, 64);
            for(int i = 3; i <= 5; ++i) s.installArchive(argv[i], true);
            const auto all = s.assetItems(type, 0), first = s.assetItems(type, 1);
            const auto v2 = [](const auto& items) { return std::any_of(items.begin(), items.end(), [](const auto& i) { return i.version == 2; }); };
            check(all.items.size() == 1024 && all.truncated && v2(all.items) && !v2(first.items), "the cap and the version filter are in play");
        }
        for(const bool worker : {false, true})
        {
            auto policy = placementPolicy();
            policy.worker = worker ? argv[2] : "";
            setPlacementPolicy(policy);
            for(const uint32_t maxVersion : {0u, 1u}) { listedOnInit(argv[1], home.path, maxVersion, worker); listed(argv[1], home.path, maxVersion, worker); }
        }
    }
    catch(const std::exception& e) { std::fprintf(stderr, "FAIL: %s\n", e.what()); return 1; }
    if(failures) return 1;
    std::printf("ok\n");
    return 0;
}
