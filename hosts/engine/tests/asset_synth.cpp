// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Test fixture: a plugin heard only once its host resolved one of its sound assets, as the Oscairn Sampler is silent
// when its samples do not resolve. The Basic Synth that, on the main thread once it plays (a callback its first block
// asks for, so once its host has it loaded and placed, as the Sampler resolves its samples when given a sound), asks
// oscairn.assets for the file "tone.txt" in the library "asset-synth-test"; once that resolved to a file, it plays a
// steady square wave (no notes needed), else silence. In a worker the request goes to the engine and back
// (engine-rust-assets).
#define clap_entry basic_synth_entry
#include "../../../core/engine/tests/basic_synth_fixture.cpp"
#undef clap_entry
#include <oscairn-clap/assets.h>
#include <atomic>
#include <filesystem>
#include <map>

namespace
{
    std::map<const clap_plugin_t*, const clap_host_t*> hosts; // main thread
    std::atomic<bool> resolved{false};                         // any instance in this process; read by the audio thread
    std::atomic<bool> asked{false};                            // the callback asked for, by the audio thread
    std::atomic<const clap_host_t*> first{nullptr};            // the host of the first instance still here, the one that plays

    void resolve(const clap_plugin_t* p)
    {
        const auto* host = hosts[p];
        const auto* assets = static_cast<const oscairn_host_assets_t*>(host->get_extension(host, OSCAIRN_EXT_ASSETS));
        if(!assets || !assets->resolve) return;
        oscairn_asset_ref_t ref{};
        std::strcpy(ref.library, "asset-synth-test");
        std::strcpy(ref.path, "tone.txt");
        char path[4096] = "", message[512] = "";
        std::error_code e;
        if(assets->resolve(host, &ref, path, sizeof path, message, sizeof message) && std::filesystem::is_regular_file(path, e)) resolved = true;
    }

    clap_plugin_descriptor_t assetDescriptor = descriptor;

    const clap_plugin_t* createAssetSynth(const clap_host_t* host)
    {
        auto* plugin = const_cast<clap_plugin_t*>(create());
        plugin->desc = &assetDescriptor;
        hosts[plugin] = host;
        const clap_host_t* none = nullptr;
        first.compare_exchange_strong(none, host);
        static void (*destroy)(const clap_plugin_t*) = plugin->destroy;
        static clap_process_status (*process)(const clap_plugin_t*, const clap_process_t*) = plugin->process;
        static void (*onMainThread)(const clap_plugin_t*) = plugin->on_main_thread;
        plugin->destroy = [](const clap_plugin_t* p) {
            const clap_host_t* gone = hosts[p];
            hosts.erase(p);
            // The module may stay loaded past its host (on Linux it does), for another Session's instance.
            first.compare_exchange_strong(gone, hosts.empty() ? nullptr : hosts.begin()->second);
            destroy(p);
        };
        plugin->on_main_thread = [](const clap_plugin_t* p) { onMainThread(p); if(!resolved) resolve(p); };
        plugin->process = [](const clap_plugin_t* p, const clap_process_t* block) -> clap_process_status {
            process(p, block);
            const bool heard = resolved.load(std::memory_order_relaxed);
            if(!heard && !asked.exchange(true)) { const auto* host = first.load(); host->request_callback(host); }
            for(uint32_t b = 0; b < block->audio_outputs_count; ++b)
                for(uint32_t c = 0; c < block->audio_outputs[b].channel_count; ++c)
                    for(uint32_t i = 0; i < block->frames_count; ++i) block->audio_outputs[b].data32[c][i] = heard ? (i & 16 ? .25f : -.25f) : 0.f;
            return CLAP_PROCESS_CONTINUE; // called every block, heard as soon as it resolved
        };
        return plugin;
    }
    const clap_plugin_factory_t assetFactory = {
        [](const clap_plugin_factory_t*) -> uint32_t { return 1; },
        [](const clap_plugin_factory_t*, uint32_t index) -> const clap_plugin_descriptor_t* { return index == 0 ? &assetDescriptor : nullptr; },
        [](const clap_plugin_factory_t*, const clap_host_t* host, const char* id) -> const clap_plugin_t* { return std::strcmp(id, assetDescriptor.id) == 0 ? createAssetSynth(host) : nullptr; },
    };
}

extern "C" CLAP_EXPORT const clap_plugin_entry_t clap_entry = {
    CLAP_VERSION_INIT,
    [](const char*) { assetDescriptor.id = "org.oscairn.test.asset-synth"; assetDescriptor.name = "Asset Synth"; return true; },
    []() {},
    [](const char* id) -> const void* { return std::strcmp(id, CLAP_PLUGIN_FACTORY_ID) == 0 ? &assetFactory : nullptr; },
};
