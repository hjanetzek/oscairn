// SPDX-License-Identifier: AGPL-3.0-or-later
// The C++ LV2 host (`core/lv2-host/Host.cpp`) driven by the same script as the Rust port
// (`tests/host_differential.rs`): every result printed at full precision (bits) for comparison.
#include "oscairn/plugin_host.h"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace fs = std::filesystem;
using namespace oscairn;
using Event = kick::clap::Event;
#ifdef OSCAIRN_LV2_HOST_ORACLE_CPP
namespace oscairn { std::shared_ptr<PluginHost> loadLv2PluginCpp(const std::string&, const std::string&, double, uint32_t, ProcessingMode, Lv2BufferLimits); }
#else
namespace oscairn { std::shared_ptr<PluginHost> loadLv2Plugin(const std::string&, const std::string&, double, uint32_t, ProcessingMode, Lv2BufferLimits); }
#define loadLv2PluginCpp loadLv2Plugin
#endif

static std::string hex(const std::string& bytes) {
    if (bytes.empty()) return "-";
    static const char* digits = "0123456789abcdef";
    std::string out;
    out.reserve(bytes.size() * 2);
    for (unsigned char c : bytes) {
        out.push_back(digits[c >> 4]);
        out.push_back(digits[c & 15]);
    }
    return out;
}
static std::string unhex(const std::string& token) {
    if (token == "-") return {};
    std::string out;
    for (size_t i = 0; i + 1 < token.size(); i += 2) out.push_back(char(std::stoi(token.substr(i, 2), nullptr, 16)));
    return out;
}
static std::string u64hex(uint64_t v) { char b[32]; std::snprintf(b, sizeof b, "%016llx", (unsigned long long)v); return b; }
static std::string f32hex(float v) { uint32_t b; std::memcpy(&b, &v, 4); char s[16]; std::snprintf(s, sizeof s, "%08x", b); return s; }
static std::string f64hex(double v) { uint64_t b; std::memcpy(&b, &v, 8); return u64hex(b); }
static float bits_f32(uint32_t b) { float v; std::memcpy(&v, &b, 4); return v; }
static double bits_f64(uint64_t b) { double v; std::memcpy(&v, &b, 8); return v; }
static std::string error_text(const std::exception& e) { return hex(std::string(e.what())); }

struct TestResolver final : kick::clap::AssetResolver {
    fs::path work;
    explicit TestResolver(fs::path w) : work(std::move(w)) {}
    std::string resolve(const std::string& library, const std::string& path, std::string& sha256) override {
        if (library != "lib") throw std::runtime_error("missing library");
        if (path != "assets/state-file.txt") throw std::runtime_error("missing asset");
        const std::string expected(64, 'a');
        if (!sha256.empty() && sha256 != expected) throw std::runtime_error("asset hash mismatch");
        sha256 = expected;
        return (work / "asset-file.txt").string();
    }
    kick::clap::AssetReference create(const std::string& path) override {
        kick::clap::AssetReference ref;
        ref.library = "lib";
        const auto slash = path.rfind('/');
        ref.path = "assets/" + (slash == std::string::npos ? path : path.substr(slash + 1));
        ref.sha256 = std::string(64, 'a');
        ref.optional = false;
        return ref;
    }
};

int main() {
    std::vector<std::shared_ptr<PluginHost>> slots(64);
    std::vector<std::unique_ptr<TestResolver>> resolvers(64);
    std::vector<Event> pending;
    bool hasTransport = false;
    clap_event_transport_t transport{};
    std::string line;
    while (std::getline(std::cin, line)) {
        if (line.empty()) continue;
        std::istringstream in(line);
        std::string command;
        in >> command;
        if (command == "load") {
            size_t slot; std::string bundle, id;
            double rate; uint32_t frames; int mode; uint32_t def, maxp, maxt;
            std::string tb, ti;
            in >> slot >> tb >> ti >> rate >> frames >> mode >> def >> maxp >> maxt;
            bundle = unhex(tb); id = unhex(ti);
            Lv2BufferLimits limits{def, maxp, maxt};
            try {
                slots[slot] = loadLv2PluginCpp(bundle, id, rate, frames, mode ? ProcessingMode::Offline : ProcessingMode::Realtime, limits);
                std::printf("load %zu ok\n", slot);
            } catch (const std::exception& e) {
                std::printf("load %zu err %s\n", slot, error_text(e).c_str());
            }
            std::fflush(stdout);
        } else if (command == "info") {
            size_t slot; in >> slot;
            auto& host = *slots[slot];
            const auto& d = host.descriptor();
            std::printf("desc %zu %s %s %s %s %zu", slot, hex(d.path).c_str(), hex(d.id).c_str(), hex(d.name).c_str(), hex(d.vendor).c_str(), d.features.size());
            for (const auto& f : d.features) std::printf(" %s", hex(f).c_str());
            std::printf("\n");
            for (const auto& p : host.parameters())
                std::printf("param %zu %u %s %s %s %s %s %u\n", slot, p.id, hex(p.name).c_str(), hex(p.module).c_str(),
                            f64hex(p.minimum).c_str(), f64hex(p.maximum).c_str(), f64hex(p.defaultValue).c_str(), p.flags);
            for (const auto& p : host.inputPorts())
                std::printf("inport %zu %u %s %u %u\n", slot, p.id, hex(p.name).c_str(), p.channels, p.flags);
            for (const auto& p : host.outputPorts())
                std::printf("outport %zu %u %s %u %u\n", slot, p.id, hex(p.name).c_str(), p.channels, p.flags);
            std::printf("notes %zu %u %u %d\n", slot, host.noteInputPorts(), host.noteOutputPorts(), host.supportsState() ? 1 : 0);
            for (bool input : {true, false}) {
                try {
                    const auto ports = host.mainAudioPorts(input);
                    std::printf("main %zu %d ok", slot, input ? 1 : 0);
                    for (auto id : ports) std::printf(" %u", id);
                    std::printf("\n");
                } catch (const std::exception& e) {
                    std::printf("main %zu %d err %s\n", slot, input ? 1 : 0, error_text(e).c_str());
                }
            }
            std::fflush(stdout);
        } else if (command == "values") {
            size_t slot; in >> slot;
            auto& host = *slots[slot];
            for (const auto& p : host.parameters())
                std::printf("value %zu %u %s\n", slot, p.id, f64hex(host.parameterValue(p.id)).c_str());
            std::printf("value %zu 9999 %s\n", slot, f64hex(host.parameterValue(9999)).c_str());
            std::fflush(stdout);
        } else if (command == "text") {
            size_t slot; uint32_t id; uint64_t bits; in >> slot >> id >> std::hex >> bits >> std::dec;
            auto& host = *slots[slot];
            std::printf("text %zu %u %s %s\n", slot, id, u64hex(bits).c_str(), hex(host.parameterText(id, bits_f64(bits))).c_str());
            std::fflush(stdout);
        } else if (command == "setparam") {
            size_t slot; uint32_t id; uint64_t bits; in >> slot >> id >> std::hex >> bits >> std::dec;
            auto& host = *slots[slot];
            std::printf("setparam %zu %u %s %d\n", slot, id, u64hex(bits).c_str(), host.setParameter(id, bits_f64(bits)) ? 1 : 0);
            std::fflush(stdout);
        } else if (command == "gesture") {
            size_t slot; uint32_t id; int begin; in >> slot >> id >> begin;
            auto& host = *slots[slot];
            std::printf("gesture %zu %u %d %d\n", slot, id, begin, host.parameterGesture(id, begin != 0) ? 1 : 0);
            std::fflush(stdout);
        } else if (command == "event") {
            std::string token; in >> token;
            const auto bytes = unhex(token);
            Event e;
            if (bytes.size() != 64) throw std::runtime_error("event must be 64 bytes");
            std::memcpy(e.bytes.data(), bytes.data(), 64);
            pending.push_back(e);
        } else if (command == "transport") {
            int present; in >> present;
            hasTransport = present != 0;
            if (hasTransport) {
                uint64_t flags, beats, seconds, tempo, tempo_inc, bar_start;
                int64_t bar_number; int tsig_num, tsig_denom;
                in >> std::hex >> flags >> beats >> seconds >> tempo >> tempo_inc >> bar_start >> std::dec >> bar_number >> tsig_num >> tsig_denom;
                transport = clap_event_transport_t{};
                transport.flags = uint32_t(flags);
                transport.song_pos_beats = int64_t(beats);
                transport.song_pos_seconds = int64_t(seconds);
                transport.tempo = bits_f64(tempo);
                transport.tempo_inc = bits_f64(tempo_inc);
                transport.bar_start = int64_t(bar_start);
                transport.bar_number = int32_t(bar_number);
                transport.tsig_num = uint16_t(tsig_num);
                transport.tsig_denom = uint16_t(tsig_denom);
            }
        } else if (command == "block") {
            size_t slot; uint32_t frames, ni, no; in >> slot >> frames >> ni >> no;
            auto& host = *slots[slot];
            std::vector<float> inbuf[2], outbuf[2];
            const float* in_ptrs[2] = {nullptr, nullptr};
            float* out_ptrs[2] = {nullptr, nullptr};
            for (uint32_t c = 0; c < 2; ++c) {
                inbuf[c].resize(frames);
                outbuf[c].resize(frames, 7.0f);
                for (uint32_t i = 0; i < frames; ++i) inbuf[c][i] = (float(i) * 0.5f - 3.0f) * float(c + 1);
                in_ptrs[c] = inbuf[c].data();
                out_ptrs[c] = outbuf[c].data();
            }
            const bool ret = host.process(in_ptrs, ni, out_ptrs, no, frames, pending.data(), uint32_t(pending.size()), hasTransport ? &transport : nullptr);
            std::printf("block %zu %d %u %u %u\n", slot, ret ? 1 : 0, frames, ni, no);
            for (uint32_t c = 0; c < no; ++c) {
                std::printf("audio %u", c);
                for (uint32_t i = 0; i < frames; ++i) std::printf(" %s", f32hex(outbuf[c][i]).c_str());
                std::printf("\n");
            }
            uint32_t count = 0;
            const auto* events = host.outputEvents(count);
            std::printf("events %u\n", count);
            for (uint32_t i = 0; i < count; ++i)
                std::printf("event %s\n", hex(std::string(reinterpret_cast<const char*>(events[i].bytes.data()), 64)).c_str());
            for (const auto& p : host.parameters())
                std::printf("value %zu %u %s\n", slot, p.id, f64hex(host.parameterValue(p.id)).c_str());
            const auto s = host.statistics();
            std::printf("stats %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu\n",
                        (unsigned long long)s.blocks, (unsigned long long)s.droppedEvents, (unsigned long long)s.processErrors,
                        (unsigned long long)s.controlSilences, (unsigned long long)s.idleBlocks, (unsigned long long)s.restarts,
                        (unsigned long long)s.lateBlocks, (unsigned long long)s.silentBlocks, (unsigned long long)s.busyBlocks,
                        (unsigned long long)s.missPanics, (unsigned long long)s.minorFaults, (unsigned long long)s.majorFaults,
                        (unsigned long long)s.involuntarySwitches, (unsigned long long)s.calledBlocks, (unsigned long long)s.restedBlocks);
            pending.clear();
            hasTransport = false;
            std::fflush(stdout);
        } else if (command == "presets") {
            size_t slot; in >> slot;
            auto list = slots[slot]->presets();
            // Lilv returns related nodes in Sord's hash order, which changes with the process's heap
            // layout (the same C++ binary lists the same presets in another order in a shorter
            // script). Sort both sides' harness output so the comparison is about the host's values.
            std::sort(list.begin(), list.end(), [](const PresetInfo& a, const PresetInfo& b) {
                return a.uri != b.uri ? a.uri < b.uri : a.name < b.name;
            });
            std::printf("presets %zu %zu\n", slot, list.size());
            for (const auto& p : list) std::printf("presetinfo %s %s\n", hex(p.uri).c_str(), hex(p.name).c_str());
            std::fflush(stdout);
        } else if (command == "preset") {
            size_t slot; std::string uri; in >> slot >> uri;
            try {
                slots[slot]->loadPreset(unhex(uri));
                std::printf("preset %zu ok\n", slot);
            } catch (const std::exception& e) {
                std::printf("preset %zu err %s\n", slot, error_text(e).c_str());
            }
            std::fflush(stdout);
        } else if (command == "setassets") {
            size_t slot; int mode; in >> slot >> mode;
            if (mode) {
                resolvers[slot] = std::make_unique<TestResolver>(fs::current_path());
                slots[slot]->setAssets(resolvers[slot].get());
            } else {
                slots[slot]->setAssets(nullptr);
                resolvers[slot].reset();
            }
        } else if (command == "assets") {
            size_t slot; in >> slot;
            const auto deps = slots[slot]->assetDependencies();
            std::printf("assets %zu %zu\n", slot, deps.size());
            for (const auto& r : deps)
                std::printf("asset %s %s %s %d\n", hex(r.library).c_str(), hex(r.path).c_str(), hex(r.sha256).c_str(), r.optional ? 1 : 0);
            std::fflush(stdout);
        } else if (command == "save") {
            size_t slot; std::string name; in >> slot >> name;
            try {
                slots[slot]->saveState(name);
                std::printf("save %zu ok\n", slot);
                std::vector<fs::path> files;
                for (const auto& entry : fs::recursive_directory_iterator(name))
                    if (entry.is_regular_file()) files.push_back(entry.path());
                std::sort(files.begin(), files.end());
                for (const auto& path : files) {
                    std::ifstream file(path, std::ios::binary);
                    std::string bytes((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
                    std::printf("file %s %s\n", hex(fs::relative(path, name).string()).c_str(), hex(bytes).c_str());
                }
            } catch (const std::exception& e) {
                std::printf("save %zu err %s\n", slot, error_text(e).c_str());
            }
            std::fflush(stdout);
        } else if (command == "loadstate") {
            size_t slot; std::string name; in >> slot >> name;
            try {
                slots[slot]->loadState(name);
                std::printf("loadstate %zu ok\n", slot);
            } catch (const std::exception& e) {
                std::printf("loadstate %zu err %s\n", slot, error_text(e).c_str());
            }
            std::fflush(stdout);
        } else if (command == "props") {
            size_t slot; in >> slot;
            auto list = slots[slot]->properties();
            std::sort(list.begin(), list.end(), [](const PropertyInfo& a, const PropertyInfo& b) {
                return a.uri < b.uri;
            });
            std::printf("props %zu %zu\n", slot, list.size());
            for (const auto& p : list)
                std::printf("prop %s %s %d %d %d\n", hex(p.uri).c_str(), hex(p.name).c_str(), int(p.type), p.readable ? 1 : 0, p.writable ? 1 : 0);
            std::fflush(stdout);
        } else if (command == "setprop") {
            size_t slot; std::string uri_hex, kind, val; in >> slot >> uri_hex >> kind >> val;
            PropertyValue pv;
            if (kind == "float") pv = bits_f32(uint32_t(std::stoul(val, nullptr, 16)));
            else if (kind == "string") pv = unhex(val);
            else if (kind == "int") pv = int32_t(std::stol(val));
            else throw std::runtime_error("unknown prop kind: " + kind);
            const bool ok = slots[slot]->setProperty(unhex(uri_hex), pv);
            std::printf("setprop %zu %s %d\n", slot, uri_hex.c_str(), ok ? 1 : 0);
            std::fflush(stdout);
        } else if (command == "reqprop") {
            size_t slot; std::string uri_hex; in >> slot >> uri_hex;
            const bool ok = slots[slot]->requestProperty(unhex(uri_hex));
            std::printf("reqprop %zu %s %d\n", slot, uri_hex.c_str(), ok ? 1 : 0);
            std::fflush(stdout);
        } else if (command == "service") {
            size_t slot; in >> slot;
            slots[slot]->service();
            std::printf("service %zu ok\n", slot);
            std::fflush(stdout);
        } else if (command == "propval") {
            size_t slot; std::string uri_hex; in >> slot >> uri_hex;
            const auto v = slots[slot]->propertyValue(unhex(uri_hex));
            if (!v) std::printf("propval %zu %s none\n", slot, uri_hex.c_str());
            else if (const auto* f = std::get_if<float>(&*v)) std::printf("propval %zu %s float %s\n", slot, uri_hex.c_str(), f32hex(*f).c_str());
            else if (const auto* s = std::get_if<std::string>(&*v)) std::printf("propval %zu %s string %s\n", slot, uri_hex.c_str(), hex(*s).c_str());
            else if (const auto* p = std::get_if<FilePath>(&*v)) std::printf("propval %zu %s path %s\n", slot, uri_hex.c_str(), hex(p->value).c_str());
            else std::printf("propval %zu %s other %zu\n", slot, uri_hex.c_str(), v->index());
            std::fflush(stdout);
        } else {
            throw std::runtime_error("unknown script command: " + command);
        }
    }
    return 0;
}
