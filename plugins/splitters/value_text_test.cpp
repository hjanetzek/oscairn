// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Join mode text must select the Join table, including at -O2 with GCC 13.3.
// The test loads the -O2 build of the production splitters.cpp made in plugins/CMakeLists.txt.

#include <clap/clap.h>

#ifdef _WIN32
#define NOMINMAX
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#include <cstdio>
#include <string>

namespace
{
    int failures = 0;
    void expect(bool ok, const std::string& what)
    {
        if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; }
    }
}

int main(int argc, char** argv)
{
    if(argc < 2) return 2;
#ifdef _WIN32
    HMODULE lib = LoadLibraryA(argv[1]);
    if(!lib) return std::fprintf(stderr, "FAIL: cannot load %s\n", argv[1]), 1;
    auto* entry = reinterpret_cast<const clap_plugin_entry_t*>(GetProcAddress(lib, "clap_entry"));
#else
    void* lib = dlopen(argv[1], RTLD_NOW);
    if(!lib) return std::fprintf(stderr, "FAIL: cannot load %s\n", argv[1]), 1;
    auto* entry = static_cast<const clap_plugin_entry_t*>(dlsym(lib, "clap_entry"));
#endif
    if(!entry || !entry->init(argv[1])) return std::fprintf(stderr, "FAIL: no entry\n"), 1;
    auto* factory = static_cast<const clap_plugin_factory_t*>(entry->get_factory(CLAP_PLUGIN_FACTORY_ID));
    if(!factory) return std::fprintf(stderr, "FAIL: no factory\n"), 1;
    const auto* descriptor = factory->get_plugin_descriptor(factory, 1); // Join, after Split.
    if(!descriptor) return std::fprintf(stderr, "FAIL: no Join descriptor\n"), 1;
    clap_host_t host{CLAP_VERSION_INIT, nullptr, "test", "Oscairn", "", "0", nullptr, nullptr, nullptr, nullptr};
    const clap_plugin_t* plugin = factory->create_plugin(factory, &host, descriptor->id);
    if(!plugin) return std::fprintf(stderr, "FAIL: cannot create Join\n"), 1;
    plugin->init(plugin);
    auto* params = static_cast<const clap_plugin_params_t*>(plugin->get_extension(plugin, CLAP_EXT_PARAMS));
    if(!params || !params->value_to_text) return std::fprintf(stderr, "FAIL: no params extension\n"), 1;

    struct Case { int value; const char* expected; };
    const Case cases[]{{0, "Left / right"}, {1, "Mid / side"}, {2, "Sum"}, {-1, "Left / right"}, {3, "Sum"}};
    for(const auto& c : cases)
    {
        char text[64]{};
        expect(params->value_to_text(plugin, 1, c.value, text, sizeof text) && std::string(text) == c.expected,
               "Join value " + std::to_string(c.value) + " reads as " + c.expected + ", got " + text);
    }

    plugin->destroy(plugin);
    entry->deinit();
    if(failures) return 1;
    std::puts("PASSED");
    return 0;
}
