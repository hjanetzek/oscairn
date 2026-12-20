// SPDX-License-Identifier: AGPL-3.0-or-later
// RFC 0052 item 3: public save and Sound paths with real model item references.
#include "oscairn/session.h"
#include "../../plugin-host/src/StateFiles.h"
#include <cstdlib>
#include <iostream>
#include <string>

using namespace oscairn;
namespace fs = std::filesystem;

static void check(bool ok, const char* why) { if(!ok) throw std::runtime_error(why); }

static std::string refs(int count)
{
    std::string out;
    for(int i = 0; i < count; ++i)
    {
        if(i) out += ',';
        std::string hash(64, '0');
        const auto digits = std::to_string(i);
        hash.replace(hash.size() - digits.size(), digits.size(), digits);
        out += "org.example.model:" + hash;
    }
    return out;
}

static size_t occurrences(const std::string& text, const std::string& needle)
{
    size_t count = 0, at = 0;
    while((at = text.find(needle, at)) != std::string::npos) { ++count; at += needle.size(); }
    return count;
}

int main(int argc, char** argv)
{
    try
    {
        check(argc == 2, "sample fixture argument");
        state_files::TemporaryDirectory temp;
        ::setenv("OSCAIRN_DATA_HOME", temp.path.c_str(), 1);
        ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_LIBRARY");
        for(const int count : {4096, 4097})
        {
            const auto references = refs(count);
            ::setenv("OSCAIRN_SAMPLE_FIXTURE_REFS", references.c_str(), 1);
            ::setenv("OSCAIRN_SAMPLE_FIXTURE_OPTIONAL", "1", 1);
            Session session(48000, 64);
            session.add("models", argv[1], "org.oscairn.test.sample-fixture");
            ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_REFS");
            ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_OPTIONAL");
            session.commit();
            const auto directory = temp.path / ("save-" + std::to_string(count));
            bool saved = true;
            std::string why;
            try { session.savePerformance(directory.string()); }
            catch(const std::exception& e) { saved = false; why = e.what(); }
            if(count == 4096)
            {
                check(saved, ("the 4096-entry save failed: " + why).c_str());
                const auto bytes = state_files::read(directory / "performance.json", 4 * 1024 * 1024);
                const std::string manifest(bytes.begin(), bytes.end());
                check(occurrences(manifest, "\"type\":\"org.example.model\"") == 4096, "the 4096-entry save writes every item");
            }
            else
            {
                check(!saved, "the 4097-entry save succeeded");
                check(why.find("too many model item dependencies") != std::string::npos, why.c_str());
                check(!fs::exists(directory / "performance.json"), "the 4097-entry save publishes no manifest");
            }
        }
        const std::vector<std::string> malformed{
            "org..model:a", "Org.model:a", "org.example/model:a", "org.model.:a",
            std::string(124, 'a') + ".model:a", "org.example.model:" + std::string(65, 'a'), "org.example.model:",
        };
        for(size_t i = 0; i < malformed.size(); ++i)
        {
            ::setenv("OSCAIRN_SAMPLE_FIXTURE_REFS", malformed[i].c_str(), 1);
            ::setenv("OSCAIRN_SAMPLE_FIXTURE_OPTIONAL", "1", 1);
            Session invalid(48000, 64);
            invalid.add("models", argv[1], "org.oscairn.test.sample-fixture");
            ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_REFS");
            ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_OPTIONAL");
            invalid.commit();
            bool rejected = false;
            try { invalid.savePerformance((temp.path / ("invalid-" + std::to_string(i))).string()); }
            catch(const std::exception& e) { rejected = std::string(e.what()).find("invalid model item reference") != std::string::npos; }
            check(rejected, ("malformed item reference was saved: " + malformed[i]).c_str());
        }
        const auto references = refs(2);
        ::setenv("OSCAIRN_SAMPLE_FIXTURE_REFS", references.c_str(), 1);
        ::setenv("OSCAIRN_SAMPLE_FIXTURE_OPTIONAL", "1", 1);
        Session session(48000, 64);
        const auto node = session.add("models", argv[1], "org.oscairn.test.sample-fixture");
        ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_REFS");
        ::unsetenv("OSCAIRN_SAMPLE_FIXTURE_OPTIONAL");
        const auto part = session.addPart("Keys");
        session.insertIntoPart(part, 0, node);
        session.commit();
        const auto sound = session.savePartAsSound(part, "Models");
        check(!sound.id.empty(), "the Sound with model references is saved");
        const auto manifestPath = temp.path / "Sounds/Models.osound/sound.json";
        const auto bytes = state_files::read(manifestPath, 4 * 1024 * 1024);
        const std::string manifest(bytes.begin(), bytes.end());
        check(occurrences(manifest, "\"type\":\"org.example.model\"") == 2, "the Sound writes both model references");
        const auto other = session.addPart("Other");
        session.commit();
        session.loadSound(other, sound.id);
        std::cout << "ok: public dependency save cap and Sound item references\n";
    }
    catch(const std::exception& e) { std::cerr << e.what() << '\n'; return 1; }
    return 0;
}
