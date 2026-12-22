// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0052 slice 11b: oscairn-plugin-check refuses a package whose item-picker
// names an undeclared type, lacks oscairn.item-choice/draft-1, or refuses
// set_item(NULL). Each package is made through the real format-4 writer.
#include "oscairn/package.h"
#include "oscairn/plugin_host.h"
#include "library_package4.h"
#include "../../plugin-host/src/StateFiles.h"
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>

namespace fs = std::filesystem;
using namespace oscairn;

namespace
{
    int failures = 0;
    void check(bool ok, const std::string& what) { if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; } }
    void write(const fs::path& file, const std::string& text)
    {
        fs::create_directories(file.parent_path());
        std::ofstream(file, std::ios::binary | std::ios::trunc) << text;
    }
    int run(const std::string& command, std::string& output, const fs::path& log)
    {
        std::string full = command + " > \"" + log.string() + "\" 2>&1";
#ifdef _WIN32
        full = "\"" + full + "\""; // cmd.exe strips outer quotes when the command starts and ends with quotes
#endif
        const int status = std::system(full.c_str());
        std::ifstream in(log);
        std::ostringstream text;
        text << in.rdbuf();
        output = text.str();
        return status;
    }

    struct Case
    {
        std::string name, plugin, picker, type, needle;
        bool declare = false;
    };

    fs::path makePackage(const fs::path& temp, const fs::path& fixture, const Case& c)
    {
        const auto build = temp / (c.name + "-build");
        const auto library = temp / (c.name + "-library");
        fs::create_directories(build);
        fs::create_directories(library);
        fs::copy(fixture, build / fixture.filename(), fs::copy_options::recursive);
        const auto host = loadPlugin(fixture.string(), c.plugin, 48000, 256, ProcessingMode::Realtime);
        const auto version = host->descriptor().version;
        write(build / "Layouts/picker.json",
              R"({"format":"oscairn.layout","version":1,"screen":{"mode":"full","min":{"width":1,"height":1}},)"
              R"("pages":[{"id":"main","title":"Main","elements":[{"element":"item-picker","id":")" + c.picker +
              R"(","type":")" + c.type + R"(","label":"Model"}]}]})");
        if(c.declare)
            write(library / "Types/org.kick.test/model.json",
                  R"({"format":"oscairn.type","version":1,"id":"org.kick.test.model","name":"Model","plural":"Models",)"
                  R"("recognize":{"folder":".omodel","document":"model.json","format":"org.kick.test.model"},)"
                  R"("storage":"managed","folder":"Items/org.kick.test.model","identity":"id"})");

        using test::jsonText;
        const auto plugin = "{\"format\":\"clap\",\"id\":" + jsonText(c.plugin) + ",\"version\":" + jsonText(version);
        const auto digest = bundleDigest(build / fixture.filename());
        const auto listing = [](char n) { return std::string(63, '0') + n; };
        std::string parts = "{\"kind\":\"build\",\"role\":\"required\",\"platform\":" + jsonText(platform()) +
                            ",\"license\":\"MIT\",\"listing\":{\"sha256\":" + jsonText(listing('1')) +
                            ",\"size\":1},\"installed\":1,\"builds\":[" + plugin + ",\"path\":" +
                            jsonText(fixture.filename().generic_string()) + ",\"sha256\":" + jsonText(digest) + ",\"signatures\":[]}]}";
        std::vector<fs::path> folders{build};
        if(c.declare)
        {
            parts += std::string(",{\"kind\":\"library\",\"role\":\"required\",\"id\":\"org.kick.test.types\",\"version\":\"1\",\"name\":\"Types\",") +
                     "\"listing\":{\"sha256\":" + jsonText(listing('2')) + ",\"size\":1},\"installed\":1,\"items\":[]}";
            folders.push_back(library);
        }
        const auto manifest = std::string("{\"format\":\"oscairn.package\",\"version\":4,\"id\":\"org.kick.test\",\"name\":\"Picker test\",") +
                              "\"release\":\"1.0.0\",\"license\":\"MIT\",\"plugins\":[" + plugin + ",\"name\":" + jsonText(c.plugin) +
                              "}],\"parts\":[" + parts + "]}";
        const auto archive = temp / (c.name + ".olib");
        writePackage4(archive, manifest, folders);
        return archive;
    }
}

int main(int argc, char** argv)
{
    if(argc != 3 && argc != 4) { std::fprintf(stderr, "usage: %s CHECK_TOOL FIXTURE.clap [type|extension|set-item]\n", argv[0]); return 2; }
    const std::string tool = "\"" + std::string(argv[1]) + "\"";
    const fs::path fixture = fs::absolute(argv[2]);
    const std::string only = argc == 4 ? argv[3] : "";
    state_files::TemporaryDirectory temp;
    const std::vector<Case> cases{
        {"type", "org.kick.test.stepped", "primary", "org.example.undeclared.model", "not declared by the package or its dependencies", false},
        {"extension", "org.kick.test.synth", "primary", "org.kick.test.model", "does not answer oscairn.item-choice/draft-1", true},
        {"set-item", "org.kick.test.stepped", "unknown", "org.kick.test.model", "set_item(NULL) for picker \"unknown\" was refused", true}};
    for(const auto& c : cases)
    {
        if(!only.empty() && only != c.name) continue;
        const auto archive = makePackage(temp.path, fixture, c);
        std::string output;
        const int status = run(tool + " --install \"" + archive.string() + "\" synth", output, temp.path / (c.name + ".log"));
        check(status != 0 && output.find("is valid") != std::string::npos && output.find(c.needle) != std::string::npos, c.name + " package is refused for " + c.needle + "\n" + output);
    }
    if(failures) return 1;
    std::puts("plugin check item-picker packages: ok");
    return 0;
}
