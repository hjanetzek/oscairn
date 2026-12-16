// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ Split and Join (plugins/splitters/splitters.cpp) and the Rust port (plugins/splitters/rust)
// loaded through the CLAP C API, given the same scripted and hostile inputs, and compared at full
// precision: descriptors, ports, parameters and their texts, every output sample's bits, output events,
// parameter values, and state (the C++ build's text state loaded in the Rust build, the Rust state's
// bytes and round trip). Also checks that a state saved by C++ opens in Rust and renders the same.
//
//   oscairn-splitters-rust-differential CPP.clap RUST.clap
#include "AllocationGuard.h"

#include <clap/clap.h>
#include <clap/ext/audio-ports.h>
#include <clap/ext/note-ports.h>
#include <clap/ext/params.h>
#include <clap/ext/state.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <filesystem>
#include <limits>
#include <random>
#include <string>
#include <vector>

namespace fs = std::filesystem;

namespace
{
    int failures = 0;
    uint64_t checks = 0;
    void check(bool ok, const std::string& what)
    {
        ++checks;
        if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; }
    }
    void fatal(const std::string& what)
    {
        std::fprintf(stderr, "FAIL: %s\n", what.c_str());
        std::exit(1);
    }
    bool sameDouble(double a, double b) { return std::memcmp(&a, &b, sizeof(double)) == 0; }
    // Current parameter values: exact bits, including the sign of zero (both builds round a stepped
    // event before clamping it).
    bool sameValue(double a, double b) { return sameDouble(a, b); }
    std::string hexDouble(double x)
    {
        uint64_t bits = 0;
        std::memcpy(&bits, &x, sizeof bits);
        char b[32];
        std::snprintf(b, sizeof b, "%016llx", static_cast<unsigned long long>(bits));
        return b;
    }
    std::string hexFloat(float x)
    {
        uint32_t bits = 0;
        std::memcpy(&bits, &x, sizeof bits);
        char b[16];
        std::snprintf(b, sizeof b, "%08x", bits);
        return b;
    }
    std::string cstr(const char* s) { return s ? std::string(s) : std::string("<null>"); }

    constexpr uint32_t maxFrames = 512;
    constexpr const char* splitId = "org.oscairn.split";
    constexpr const char* joinId = "org.oscairn.join";

    const clap_host_t host = {CLAP_VERSION, nullptr, "oscairn-splitters-rust-differential", "Oscairn", "", "1",
                              [](const clap_host_t*, const char*) -> const void* { return nullptr; },
                              [](const clap_host_t*) {}, [](const clap_host_t*) {}, [](const clap_host_t*) {}};

    struct Module
    {
        void* handle = nullptr;
        const clap_plugin_entry_t* entry = nullptr;
        const clap_plugin_factory_t* factory = nullptr;
    };

    Module openModule(const fs::path& path, const char* label)
    {
        Module m;
        m.handle = dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
        if(!m.handle) fatal(std::string(label) + " dlopen " + path.string() + ": " + dlerror());
        m.entry = static_cast<const clap_plugin_entry_t*>(dlsym(m.handle, "clap_entry"));
        if(!m.entry) fatal(std::string(label) + " has no clap_entry");
        if(!clap_version_is_compatible(m.entry->clap_version)) fatal(std::string(label) + " has an incompatible CLAP version");
        if(!m.entry->init(path.c_str())) fatal(std::string(label) + " init failed");
        m.factory = static_cast<const clap_plugin_factory_t*>(m.entry->get_factory(CLAP_PLUGIN_FACTORY_ID));
        if(!m.factory) fatal(std::string(label) + " has no plugin factory");
        return m;
    }

    void closeModule(Module& m)
    {
        if(m.entry) m.entry->deinit();
        if(m.handle) dlclose(m.handle);
        m = {};
    }

    struct Plugin
    {
        const clap_plugin_t* p = nullptr;
        const clap_plugin_params_t* params = nullptr;
        const clap_plugin_state_t* state = nullptr;
        const clap_plugin_audio_ports_t* audio = nullptr;
    };

    Plugin makePlugin(const Module& m, const char* id, double rate, uint32_t frames, const std::string& what)
    {
        Plugin pl;
        pl.p = m.factory->create_plugin(m.factory, &host, id);
        if(!pl.p) fatal(what + ": create_plugin returned null");
        if(!pl.p->init(pl.p)) fatal(what + ": init failed");
        if(!pl.p->activate(pl.p, rate, 1, frames)) fatal(what + ": activate failed");
        if(!pl.p->start_processing(pl.p)) fatal(what + ": start_processing failed");
        pl.params = static_cast<const clap_plugin_params_t*>(pl.p->get_extension(pl.p, CLAP_EXT_PARAMS));
        pl.state = static_cast<const clap_plugin_state_t*>(pl.p->get_extension(pl.p, CLAP_EXT_STATE));
        pl.audio = static_cast<const clap_plugin_audio_ports_t*>(pl.p->get_extension(pl.p, CLAP_EXT_AUDIO_PORTS));
        if(!pl.params || !pl.state || !pl.audio) fatal(what + ": missing params, state or audio-ports extension");
        return pl;
    }

    void destroyPlugin(Plugin& pl)
    {
        if(pl.p)
        {
            pl.p->stop_processing(pl.p);
            pl.p->deactivate(pl.p);
            pl.p->destroy(pl.p);
        }
        pl = {};
    }

    // Events: one union large enough for every event sent, with constructors that set the header.
    union Event
    {
        clap_event_header_t header;
        clap_event_note_t note;
        clap_event_note_expression_t expression;
        clap_event_param_value_t param;
        clap_event_midi_t midi;
    };

    Event paramEvent(uint32_t time, clap_id id, double value)
    {
        Event e{};
        e.param = {{sizeof(clap_event_param_value_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, 0}, id, nullptr, -1, -1, -1, -1, value};
        return e;
    }
    Event perNoteParamEvent(uint32_t time, clap_id id, double value)
    {
        Event e{};
        e.param = {{sizeof(clap_event_param_value_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, 0}, id, nullptr, 7, 0, 0, 60, value};
        return e;
    }
    Event wrongSpaceParamEvent(uint32_t time, clap_id id, double value)
    {
        Event e{};
        e.param = {{sizeof(clap_event_param_value_t), time, 42, CLAP_EVENT_PARAM_VALUE, 0}, id, nullptr, -1, -1, -1, -1, value};
        return e;
    }
    Event shortParamEvent(uint32_t time, clap_id id)
    {
        Event e{};
        e.param = {{4, time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, 0}, id, nullptr, -1, -1, -1, -1, 0.0};
        return e;
    }
    Event noteEvent(uint16_t type, uint32_t time, int16_t key, double velocity, int16_t channel = 0, int32_t noteId = -1)
    {
        Event e{};
        e.note = {{sizeof(clap_event_note_t), time, CLAP_CORE_EVENT_SPACE_ID, type, 0}, noteId, 0, channel, key, velocity};
        return e;
    }
    Event expressionEvent(uint32_t time, int16_t key, double value)
    {
        Event e{};
        e.expression = {{sizeof(clap_event_note_expression_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_NOTE_EXPRESSION, 0},
                        CLAP_NOTE_EXPRESSION_VOLUME, 3, 0, 0, key, value};
        return e;
    }
    Event midiEvent(uint32_t time, uint8_t a, uint8_t b, uint8_t c)
    {
        Event e{};
        e.midi = {{sizeof(clap_event_midi_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, 0}, 0, {a, b, c}};
        return e;
    }

    struct OutEvents
    {
        uint32_t count = 0;
        uint32_t size = 0;
        std::array<uint8_t, 64> first{};
    };

    uint32_t inputSize(const clap_input_events_t* l) { return static_cast<uint32_t>(static_cast<const std::vector<Event>*>(l->ctx)->size()); }
    const clap_event_header_t* inputGet(const clap_input_events_t* l, uint32_t i)
    {
        return &(*static_cast<const std::vector<Event>*>(l->ctx))[i].header;
    }
    bool outputPush(const clap_output_events_t* l, const clap_event_header_t* h)
    {
        auto& o = *static_cast<OutEvents*>(l->ctx);
        if(o.count == 0)
        {
            o.size = std::min<uint32_t>(h->size, uint32_t(o.first.size()));
            std::memcpy(o.first.data(), h, o.size);
        }
        ++o.count;
        return true;
    }

    struct Buffers
    {
        uint32_t inPorts = 0, outPorts = 0, capacity = 0;
        std::vector<std::vector<float>> in, out; // port * 2 + channel
        std::vector<std::array<float*, 2>> inPtr, outPtr;
        std::vector<clap_audio_buffer_t> inBuf, outBuf;

        void init(uint32_t inP, uint32_t outP, uint32_t cap)
        {
            inPorts = inP;
            outPorts = outP;
            capacity = cap;
            in.assign(inP * 2, std::vector<float>(cap, 0.0f));
            out.assign(outP * 2, std::vector<float>(cap, 0.0f));
            inPtr.resize(inP);
            outPtr.resize(outP);
            inBuf.assign(inP, {});
            outBuf.assign(outP, {});
            for(uint32_t p = 0; p < inP; ++p)
            {
                inPtr[p] = {in[p * 2].data(), in[p * 2 + 1].data()};
                inBuf[p] = {inPtr[p].data(), nullptr, 2, 0, 0};
            }
            for(uint32_t p = 0; p < outP; ++p)
            {
                outPtr[p] = {out[p * 2].data(), out[p * 2 + 1].data()};
                outBuf[p] = {outPtr[p].data(), nullptr, 2, 0, 0};
            }
        }
        void setInput(const std::vector<std::vector<float>>& channels, uint32_t frames)
        {
            for(size_t c = 0; c < in.size() && c < channels.size(); ++c)
                if(frames) std::memcpy(in[c].data(), channels[c].data(), frames * sizeof(float));
        }
        void sentinel(uint32_t frames, float value)
        {
            for(auto& ch : out)
                if(frames) std::fill_n(ch.begin(), frames, value);
        }
        void setChannelCount(bool input, uint32_t port, uint32_t count)
        {
            (input ? inBuf[port] : outBuf[port]).channel_count = count;
        }
        void nullChannel(bool input, uint32_t port, uint32_t channel)
        {
            (input ? inPtr[port][channel] : outPtr[port][channel]) = nullptr;
        }
    };

    clap_process_status processBlock(Plugin& pl, Buffers& b, uint32_t frames, std::vector<Event>& events, OutEvents& out)
    {
        clap_input_events_t in = {&events, inputSize, inputGet};
        clap_output_events_t outList = {&out, outputPush};
        clap_process_t proc = {};
        proc.frames_count = frames;
        proc.audio_inputs = b.inBuf.data();
        proc.audio_inputs_count = b.inPorts;
        proc.audio_outputs = b.outBuf.data();
        proc.audio_outputs_count = b.outPorts;
        proc.in_events = &in;
        proc.out_events = &outList;
        forbidAllocation = true;
        const auto status = pl.p->process(pl.p, &proc);
        forbidAllocation = false;
        return status;
    }

    bool sameOutputs(const Buffers& a, const Buffers& b, uint32_t frames)
    {
        for(size_t c = 0; c < a.out.size(); ++c)
            if(frames && std::memcmp(a.out[c].data(), b.out[c].data(), frames * sizeof(float)) != 0) return false;
        return true;
    }
    std::string firstOutputDifference(const Buffers& a, const Buffers& b, uint32_t frames)
    {
        for(size_t c = 0; c < a.out.size(); ++c)
            for(uint32_t i = 0; i < frames; ++i)
                if(std::memcmp(&a.out[c][i], &b.out[c][i], sizeof(float)) != 0)
                    return "channel " + std::to_string(c) + " sample " + std::to_string(i) + ": C++ " + hexFloat(a.out[c][i]) + " (" +
                           std::to_string(a.out[c][i]) + ") Rust " + hexFloat(b.out[c][i]) + " (" + std::to_string(b.out[c][i]) + ")";
        return "";
    }

    bool sameOutEvents(const OutEvents& a, const OutEvents& b)
    {
        return a.count == b.count && a.size == b.size && (a.count == 0 || std::memcmp(a.first.data(), b.first.data(), a.size) == 0);
    }

    std::vector<uint8_t> saveState(Plugin& pl)
    {
        std::vector<uint8_t> bytes;
        clap_ostream_t stream = {&bytes, [](const clap_ostream_t* s, const void* data, uint64_t size) -> int64_t {
                                     auto& v = *static_cast<std::vector<uint8_t>*>(s->ctx);
                                     const auto n = std::min<uint64_t>({size, 7, uint64_t(1) << 20});
                                     v.insert(v.end(), static_cast<const uint8_t*>(data), static_cast<const uint8_t*>(data) + n);
                                     return int64_t(n);
                                 }};
        if(!pl.state->save(pl.p, &stream)) return {};
        return bytes;
    }

    bool loadState(Plugin& pl, const std::vector<uint8_t>& bytes)
    {
        struct Source { const std::vector<uint8_t>* bytes; size_t at; } source{&bytes, 0};
        clap_istream_t stream = {&source, [](const clap_istream_t* s, void* buffer, uint64_t size) -> int64_t {
                                     auto& src = *static_cast<Source*>(s->ctx);
                                     const auto n = std::min<uint64_t>({size, 5, src.bytes->size() - src.at});
                                     if(n) std::memcpy(buffer, src.bytes->data() + src.at, n);
                                     src.at += n;
                                     return int64_t(n);
                                 }};
        return pl.state->load(pl.p, &stream);
    }

    void compareDescriptors(const Module& c, const Module& r)
    {
        check(c.factory->get_plugin_count(c.factory) == r.factory->get_plugin_count(r.factory), "factory plugin count");
        const uint32_t n = c.factory->get_plugin_count(c.factory);
        for(uint32_t i = 0; i < n; ++i)
        {
            const auto* a = c.factory->get_plugin_descriptor(c.factory, i);
            const auto* b = r.factory->get_plugin_descriptor(r.factory, i);
            check(a && b, "descriptor " + std::to_string(i) + " exists");
            if(!a || !b) continue;
            const std::string w = "descriptor " + std::to_string(i);
            check(a->clap_version.major == b->clap_version.major && a->clap_version.minor == b->clap_version.minor &&
                      a->clap_version.revision == b->clap_version.revision,
                  w + " CLAP version");
            check(cstr(a->id) == cstr(b->id), w + " id: " + cstr(a->id) + " / " + cstr(b->id));
            check(cstr(a->name) == cstr(b->name), w + " name: " + cstr(a->name) + " / " + cstr(b->name));
            check(cstr(a->vendor) == cstr(b->vendor), w + " vendor");
            check(cstr(a->url) == cstr(b->url), w + " url");
            check(cstr(a->manual_url) == cstr(b->manual_url), w + " manual_url");
            check(cstr(a->support_url) == cstr(b->support_url), w + " support_url");
            check(cstr(a->version) == cstr(b->version), w + " version");
            check(cstr(a->description) == cstr(b->description), w + " description");
            size_t k = 0;
            for(;; ++k)
            {
                const char* fa = a->features ? a->features[k] : nullptr;
                const char* fb = b->features ? b->features[k] : nullptr;
                check(cstr(fa) == cstr(fb), w + " feature " + std::to_string(k) + ": " + cstr(fa) + " / " + cstr(fb));
                if(!fa || !fb) break;
            }
        }
        check(c.factory->get_plugin_descriptor(c.factory, n) == nullptr && r.factory->get_plugin_descriptor(r.factory, n) == nullptr, "no descriptor past the end");
        check(c.factory->create_plugin(c.factory, &host, "org.example.other") == nullptr &&
                  r.factory->create_plugin(r.factory, &host, "org.example.other") == nullptr,
              "unknown plugin id makes nothing");
    }

    void compareExtensionsAndPorts(Plugin& c, Plugin& r, const std::string& w)
    {
        for(const char* id : {CLAP_EXT_PARAMS, CLAP_EXT_STATE, CLAP_EXT_AUDIO_PORTS, CLAP_EXT_NOTE_PORTS})
            check((c.p->get_extension(c.p, id) != nullptr) == (r.p->get_extension(r.p, id) != nullptr), w + " extension presence " + id);
        for(const bool input : {true, false})
        {
            const uint32_t cn = c.audio->count(c.p, input);
            const uint32_t rn = r.audio->count(r.p, input);
            check(cn == rn, w + (input ? " audio input count" : " audio output count"));
            for(uint32_t i = 0; i < std::max(cn, rn); ++i)
            {
                clap_audio_port_info_t a{}, b{};
                const bool oa = c.audio->get(c.p, i, input, &a);
                const bool ob = r.audio->get(r.p, i, input, &b);
                const std::string pw = w + (input ? " input port " : " output port ") + std::to_string(i);
                check(oa == ob, pw + " presence");
                if(!oa || !ob) continue;
                check(a.id == b.id, pw + " id");
                check(cstr(a.name) == cstr(b.name), pw + " name: " + cstr(a.name) + " / " + cstr(b.name));
                check(a.channel_count == b.channel_count, pw + " channels");
                check(cstr(a.port_type) == cstr(b.port_type), pw + " type");
                check(a.flags == b.flags, pw + " flags");
                check(a.in_place_pair == b.in_place_pair, pw + " in_place_pair");
            }
            clap_audio_port_info_t dummy{};
            check(!c.audio->get(c.p, cn, input, &dummy) && !r.audio->get(r.p, rn, input, &dummy), w + " no port past the end");
        }
    }

    void compareParamsMetaAndValues(Plugin& c, Plugin& r, const std::string& w)
    {
        const uint32_t cn = c.params->count(c.p);
        const uint32_t rn = r.params->count(r.p);
        check(cn == rn, w + " parameter count: " + std::to_string(cn) + " / " + std::to_string(rn));
        for(uint32_t i = 0; i < std::max(cn, rn); ++i)
        {
            clap_param_info_t a{}, b{};
            const bool oa = c.params->get_info(c.p, i, &a);
            const bool ob = r.params->get_info(r.p, i, &b);
            const std::string pw = w + " parameter index " + std::to_string(i);
            check(oa == ob, pw + " presence");
            if(!oa || !ob) continue;
            check(a.id == b.id, pw + " id");
            check(cstr(a.name) == cstr(b.name), pw + " name: " + cstr(a.name) + " / " + cstr(b.name));
            check(cstr(a.module) == cstr(b.module), pw + " module");
            check(a.flags == b.flags, pw + " flags: " + std::to_string(a.flags) + " / " + std::to_string(b.flags));
            check(sameDouble(a.min_value, b.min_value), pw + " min");
            check(sameDouble(a.max_value, b.max_value), pw + " max");
            check(sameDouble(a.default_value, b.default_value), pw + " default");
            check(a.cookie == nullptr && b.cookie == nullptr, pw + " cookie");
        }
        for(uint32_t id = 0; id <= cn + 1; ++id)
        {
            double a = 0, b = 0;
            const bool oa = c.params->get_value(c.p, id, &a);
            const bool ob = r.params->get_value(r.p, id, &b);
            check(oa == ob, w + " get_value id " + std::to_string(id) + " presence");
            if(oa && ob) check(sameValue(a, b), w + " get_value id " + std::to_string(id) + ": " + hexDouble(a) + " / " + hexDouble(b));
        }
    }

    void compareValueTexts(Plugin& c, Plugin& r, const std::string& w)
    {
        const uint32_t n = c.params->count(c.p);
        const std::vector<double> modeValues{-10, -0.5, -0.0, 0, 0.25, 0.5, 0.75, 1, 1.49, 1.5, 1.51, 2, 2.5, 10, 1e6};
        const std::vector<double> bandValues{0, 1, 1.5, 2, 2.4, 2.5, 3, 3.5, 4, 4.5, 5, 100, -1, -0.5, 1e6};
        const std::vector<double> crossoverValues{0, 19.5, 20, 20.5, 199.5, 200, 999.4, 999.5, 999.9, 1000, 1000.5, 1999.5,
                                                  2000, 2500.25, 8000, 9999.5, 19999.5, 20000, 20000.5, 1e6, -5};
        for(uint32_t i = 0; i < n; ++i)
        {
            clap_param_info_t info{};
            if(!c.params->get_info(c.p, i, &info)) continue;
            const auto& values = info.id == 1 ? modeValues : info.id == 2 ? bandValues : crossoverValues;
            for(const double value : values)
            {
                char a[64] = {}, b[64] = {};
                const bool oa = c.params->value_to_text(c.p, info.id, value, a, sizeof a);
                const bool ob = r.params->value_to_text(r.p, info.id, value, b, sizeof b);
                const std::string vw = w + " value_to_text id " + std::to_string(info.id) + " value " + std::to_string(value);
                check(oa == ob, vw + " presence");
                if(oa && ob) check(cstr(a) == cstr(b), vw + ": \"" + cstr(a) + "\" / \"" + cstr(b) + "\"");
            }
        }
        // Non-finite values: C++'s value_to_text refuses them.
        for(uint32_t i = 0; i < n; ++i)
        {
            clap_param_info_t info{};
            if(!c.params->get_info(c.p, i, &info)) continue;
            for(const double value : {std::numeric_limits<double>::quiet_NaN(), std::numeric_limits<double>::infinity(), -std::numeric_limits<double>::infinity()})
            {
                char a[64] = {}, b[64] = {};
                const bool oa = c.params->value_to_text(c.p, info.id, value, a, sizeof a);
                const bool ob = r.params->value_to_text(r.p, info.id, value, b, sizeof b);
                const std::string vw = w + " value_to_text non-finite id " + std::to_string(info.id) + " value " + hexDouble(value);
                check(oa == ob, vw + " presence");
                if(oa && ob) check(cstr(a) == cstr(b), vw + ": \"" + cstr(a) + "\" / \"" + cstr(b) + "\"");
            }
        }
        // text_to_value: C++ uses strtod and checks the range without rounding or clamping.
        const char* const texts[] = {"300 Hz", "30000", "1.5", " 2", "0x1F4", "0x1p4", "0x", "0xg", "1e3", "1e-400", "1e400", "nan", "inf",
                                     "-inf", "abc", "", "   ", "19.999", "20", "20.001", "20000", "20000.001", "-1", "0", "-0", "4",
                                     "3.5", "2.5", "1e", "1.5e+", ".", "1.", "0x.8p0", "infinity", "NaN(1)", "+200", "1e999"};
        for(uint32_t id = 0; id <= n + 1; ++id)
        {
            for(const char* t : texts)
            {
                double a = -123, b = -123;
                const bool oa = c.params->text_to_value(c.p, id, t, &a);
                const bool ob = r.params->text_to_value(r.p, id, t, &b);
                const std::string tw = w + " text_to_value id " + std::to_string(id) + " text \"" + t + "\"";
                check(oa == ob, tw + " presence: C++ " + std::to_string(oa) + " Rust " + std::to_string(ob));
                if(oa && ob) check(sameDouble(a, b), tw + ": " + hexDouble(a) + " / " + hexDouble(b));
            }
        }
        char buf[64] = {};
        double out = 0;
        for(uint32_t id : {0u, n + 1, 999u})
        {
            check(!c.params->value_to_text(c.p, id, 1.0, buf, sizeof buf) && !r.params->value_to_text(r.p, id, 1.0, buf, sizeof buf),
                  w + " value_to_text unknown id " + std::to_string(id));
            check(!c.params->text_to_value(c.p, id, "1", &out) && !r.params->text_to_value(r.p, id, "1", &out), w + " text_to_value unknown id " + std::to_string(id));
        }
    }

    // Activation accepts 1 to 768000 Hz and refuses rates outside it or not finite. Rate 1 is only
    // activated, not processed in Bands mode: C++'s std::clamp(frequency, 1.0, rate * .49) then has
    // its lower bound above its upper bound, which is undefined behavior.
    void compareActivationRates(const Module& cm, const Module& rm)
    {
        const double rates[] = {0.0, -1.0, 0.5, std::numeric_limits<double>::quiet_NaN(), std::numeric_limits<double>::infinity(),
                                -std::numeric_limits<double>::infinity(), 1e6, 768000.5, 1.0, 768000.0, 44100.0, 48000.0, 96000.0};
        for(const char* id : {splitId, joinId})
            for(const double rate : rates)
            {
                const std::string w = std::string("activation ") + id + " rate " + hexDouble(rate);
                const clap_plugin_t* cp = cm.factory->create_plugin(cm.factory, &host, id);
                const clap_plugin_t* rp = rm.factory->create_plugin(rm.factory, &host, id);
                check(cp && rp, w + " created");
                if(!cp || !rp)
                {
                    if(cp) cp->destroy(cp);
                    if(rp) rp->destroy(rp);
                    continue;
                }
                check(cp->init(cp) && rp->init(rp), w + " init");
                const bool ca = cp->activate(cp, rate, 1, 64);
                const bool ra = rp->activate(rp, rate, 1, 64);
                check(ca == ra, w + ": C++ " + std::to_string(ca) + " Rust " + std::to_string(ra));
                if(ca) cp->deactivate(cp);
                if(ra) rp->deactivate(rp);
                cp->destroy(cp);
                rp->destroy(rp);
            }
    }

    struct Pair
    {
        Plugin cpp, rust;
        Buffers cppBuf, rustBuf;
        bool split;
        double rate;
        std::string name;

        Pair(const Module& cm, const Module& rm, bool split_, double rate_, uint32_t cap, const std::string& name_)
            : split(split_), rate(rate_), name(name_)
        {
            const char* id = split ? splitId : joinId;
            cpp = makePlugin(cm, id, rate, cap, name + " C++");
            rust = makePlugin(rm, id, rate, cap, name + " Rust");
            const uint32_t inP = split ? 1 : 4, outP = split ? 4 : 1;
            cppBuf.init(inP, outP, cap);
            rustBuf.init(inP, outP, cap);
        }
        ~Pair()
        {
            destroyPlugin(cpp);
            destroyPlugin(rust);
        }
        uint32_t inChannels() const { return (split ? 1 : 4) * 2; }
    };

    void runPairBlock(Pair& p, uint32_t frames, const std::vector<std::vector<float>>& input, std::vector<Event>& events, const std::string& w)
    {
        p.cppBuf.setInput(input, frames);
        p.rustBuf.setInput(input, frames);
        const float sentinel = -777.0f;
        p.cppBuf.sentinel(frames, sentinel);
        p.rustBuf.sentinel(frames, sentinel);
        OutEvents oc{}, orr{};
        const auto sc = processBlock(p.cpp, p.cppBuf, frames, events, oc);
        const auto sr = processBlock(p.rust, p.rustBuf, frames, events, orr);
        check(sc == sr, w + " process status: " + std::to_string(sc) + " / " + std::to_string(sr));
        check(sc == CLAP_PROCESS_CONTINUE, w + " process status is CONTINUE");
        const bool same = sameOutputs(p.cppBuf, p.rustBuf, frames);
        check(same, w + " audio bits" + (same ? "" : ": " + firstOutputDifference(p.cppBuf, p.rustBuf, frames)));
        check(sameOutEvents(oc, orr), w + " output events: " + std::to_string(oc.count) + " / " + std::to_string(orr.count));
        compareParamsMetaAndValues(p.cpp, p.rust, w);
    }

    // Missing ports or channels return CLAP_PROCESS_ERROR, as C++ does, and leave the outputs
    // untouched; events before the port check still apply.
    void compareBadBuffers(const Module& cm, const Module& rm)
    {
        for(const bool split : {true, false})
        {
            const char* id = split ? splitId : joinId;
            auto runCase = [&](const std::string& what, auto mutate) {
                const std::string w = std::string("bad buffers ") + (split ? "split " : "join ") + what;
                Plugin c = makePlugin(cm, id, 48000.0, maxFrames, w + " C++");
                Plugin r = makePlugin(rm, id, 48000.0, maxFrames, w + " Rust");
                Buffers cb, rb;
                const uint32_t inP = split ? 1 : 4, outP = split ? 4 : 1;
                cb.init(inP, outP, maxFrames);
                rb.init(inP, outP, maxFrames);
                mutate(cb);
                mutate(rb);
                const uint32_t frames = 16;
                cb.sentinel(frames, -777.0f);
                rb.sentinel(frames, -777.0f);
                std::vector<Event> events{paramEvent(0, 1, 1.0)};
                OutEvents oc{}, orr{};
                const auto sc = processBlock(c, cb, frames, events, oc);
                const auto sr = processBlock(r, rb, frames, events, orr);
                check(sc == sr, w + " status: C++ " + std::to_string(sc) + " Rust " + std::to_string(sr));
                check(sc == CLAP_PROCESS_ERROR, w + " status is CLAP_PROCESS_ERROR");
                check(sameOutputs(cb, rb, frames), w + " buffers untouched");
                compareParamsMetaAndValues(c, r, w + " after error");
                destroyPlugin(c);
                destroyPlugin(r);
            };
            if(split)
            {
                runCase("no input ports", [](Buffers& b) { b.inPorts = 0; });
                runCase("three output ports", [](Buffers& b) { b.outPorts = 3; });
                runCase("input mono", [](Buffers& b) { b.setChannelCount(true, 0, 1); });
                runCase("output lane 2 mono", [](Buffers& b) { b.setChannelCount(false, 1, 1); });
                runCase("output lane 3 null right", [](Buffers& b) { b.nullChannel(false, 2, 1); });
            }
            else
            {
                runCase("three input ports", [](Buffers& b) { b.inPorts = 3; });
                runCase("no output ports", [](Buffers& b) { b.outPorts = 0; });
                runCase("output mono", [](Buffers& b) { b.setChannelCount(false, 0, 1); });
                runCase("output null left", [](Buffers& b) { b.nullChannel(false, 0, 0); });
            }
        }
    }

    // Join inputs with only channel 0 fold it into the right channel; lanes 1 to 4 each tested, plus
    // a null second channel pointer.
    void compareMonoJoin(const Module& cm, const Module& rm, double rate)
    {
        for(const uint32_t monoLane : {0u, 1u, 2u, 3u})
            for(const int mode : {0, 1, 2})
            {
                const std::string w = "join mono lane " + std::to_string(monoLane) + " mode " + std::to_string(mode) + " at " + std::to_string(int(rate));
                Pair p(cm, rm, false, rate, maxFrames, w);
                for(auto* b : {&p.cppBuf, &p.rustBuf})
                {
                    b->setChannelCount(true, monoLane, 1);
                    b->setChannelCount(true, (monoLane + 1) % 4, 1);
                }
                const uint32_t frames = 16;
                std::vector<std::vector<float>> input(8, std::vector<float>(frames));
                for(size_t c = 0; c < input.size(); ++c)
                    for(uint32_t i = 0; i < frames; ++i) input[c][i] = float(0.1 * double(c + 1) + 0.01 * double(i % 5));
                std::vector<Event> events{paramEvent(0, 1, double(mode))};
                runPairBlock(p, frames, input, events, w);
            }
        for(const int mode : {0, 1, 2})
        {
            const std::string w = "join null right pointer mode " + std::to_string(mode) + " at " + std::to_string(int(rate));
            Pair p(cm, rm, false, rate, maxFrames, w);
            for(auto* b : {&p.cppBuf, &p.rustBuf}) b->nullChannel(true, 0, 1);
            const uint32_t frames = 16;
            std::vector<std::vector<float>> input(8, std::vector<float>(frames));
            for(size_t c = 0; c < input.size(); ++c)
                for(uint32_t i = 0; i < frames; ++i) input[c][i] = float(0.1 * double(c + 1));
            std::vector<Event> events{paramEvent(0, 1, double(mode))};
            runPairBlock(p, frames, input, events, w);
        }
    }

    std::vector<std::vector<float>> scriptedInput(uint32_t channels, uint32_t frames, uint64_t block, double rate)
    {
        std::vector<std::vector<float>> in(channels, std::vector<float>(frames));
        for(uint32_t c = 0; c < channels; ++c)
            for(uint32_t i = 0; i < frames; ++i)
            {
                const double t = double(block * frames + i) / rate;
                const double f1 = 110.0 + 37.0 * c;
                const double f2 = 1730.0 + 211.0 * c;
                in[c][i] = float(0.4 * std::sin(6.283185307179586 * f1 * t + 0.1 * c) + 0.15 * std::cos(6.283185307179586 * f2 * t));
            }
        return in;
    }

    std::vector<Event> scriptedEvents(bool split, int block, uint32_t frames)
    {
        std::vector<Event> events;
        if(split)
        {
            switch(block % 12)
            {
                case 0: events.push_back(paramEvent(0, 1, 0)); break;
                case 1: events.push_back(paramEvent(0, 1, 1)); break;
                case 2: events.push_back(paramEvent(0, 1, 2)); events.push_back(paramEvent(0, 2, 2)); events.push_back(paramEvent(0, 3, 1000)); break;
                case 3:
                    events.push_back(paramEvent(0, 1, 2));
                    events.push_back(paramEvent(0, 2, 3));
                    events.push_back(paramEvent(0, 3, 20000));
                    events.push_back(paramEvent(0, 4, 20));
                    events.push_back(paramEvent(0, 5, 8000));
                    break;
                case 4:
                    events.push_back(paramEvent(0, 1, 2));
                    events.push_back(paramEvent(0, 2, 4));
                    events.push_back(paramEvent(0, 3, 4000));
                    events.push_back(paramEvent(0, 4, 150));
                    events.push_back(paramEvent(0, 5, 8000));
                    break;
                case 5:
                    events.push_back(paramEvent(0, 1, 0));
                    events.push_back(paramEvent(0, 3, 20));
                    events.push_back(paramEvent(0, 4, 20000));
                    events.push_back(paramEvent(0, 5, 20));
                    break;
                case 6: events.push_back(paramEvent(0, 1, 1)); break;
                case 7: events.push_back(paramEvent(0, 1, 2)); events.push_back(paramEvent(0, 2, 2)); events.push_back(paramEvent(0, 3, 150)); events.push_back(paramEvent(0, 4, 2500)); events.push_back(paramEvent(0, 5, 9000)); break;
                case 8: events.push_back(paramEvent(0, 1, 2)); events.push_back(paramEvent(0, 2, 3)); events.push_back(paramEvent(0, 3, 300)); events.push_back(paramEvent(0, 4, 3000)); events.push_back(paramEvent(0, 5, 12000)); break;
                case 9: events.push_back(paramEvent(0, 1, 2)); events.push_back(paramEvent(0, 2, 4)); events.push_back(paramEvent(0, 3, 20)); events.push_back(paramEvent(0, 4, 200)); events.push_back(paramEvent(0, 5, 20000)); break;
                case 10:
                    events.push_back(paramEvent(0, 1, 0));
                    events.push_back(paramEvent(0, 2, 1e308));
                    events.push_back(paramEvent(0, 3, -1e308));
                    events.push_back(paramEvent(0, 4, 1e-300));
                    events.push_back(paramEvent(0, 5, -0.0));
                    break;
                case 11:
                    events.push_back(paramEvent(0, 1, 2));
                    events.push_back(paramEvent(0, 2, 2));
                    events.push_back(paramEvent(0, 3, 999.5));
                    events.push_back(paramEvent(0, 4, 19999.5));
                    events.push_back(paramEvent(0, 5, 20000));
                    break;
            }
        }
        else
        {
            const double mode = block % 12 == 10 ? 1e308 : double(block % 3);
            events.push_back(paramEvent(0, 1, mode));
        }
        // Notes, expressions and MIDI: Split and Join ignore them; every kind of event a host sends is present.
        events.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
        events.push_back(noteEvent(CLAP_EVENT_NOTE_ON, frames / 2, 64, 0.7, 1, 2));
        events.push_back(expressionEvent(frames / 3, 60, 0.5));
        events.push_back(noteEvent(CLAP_EVENT_NOTE_CHOKE, frames / 4, 60, 0.0, 0, 1));
        events.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, frames, 60, 0.4, 0, 1));
        events.push_back(midiEvent(frames + 3, 0x90, 62, 100));
        events.push_back(midiEvent(1, 0x80, 60, 0));
        return events;
    }

    void scriptedSequence(const Module& cm, const Module& rm, bool split, double rate)
    {
        const std::string w = std::string(split ? "split" : "join") + " at " + std::to_string(int(rate));
        Pair p(cm, rm, split, rate, maxFrames, w);
        compareExtensionsAndPorts(p.cpp, p.rust, w);
        compareParamsMetaAndValues(p.cpp, p.rust, w);
        compareValueTexts(p.cpp, p.rust, w);
        const uint32_t sizes[] = {1, 64, 37, 0, 256, 1, 3, 64, 37, 127, 64, 1, 256, 37, 64, 5};
        for(int block = 0; block < int(sizeof sizes / sizeof sizes[0]); ++block)
        {
            const uint32_t frames = sizes[block];
            auto events = scriptedEvents(split, block, frames);
            auto input = scriptedInput(p.inChannels(), frames, uint64_t(block), rate);
            runPairBlock(p, frames, input, events, w + " block " + std::to_string(block) + " (" + std::to_string(frames) + " frames)");
            if(block == 8)
            {
                p.cpp.p->reset(p.cpp.p);
                p.rust.p->reset(p.rust.p);
                compareParamsMetaAndValues(p.cpp, p.rust, w + " after reset");
            }
        }

        // A parameter event at a sample inside the block applies to the whole block, as C++ reads all
        // events before rendering; a sample-accurate port would render the first half differently.
        {
            const uint32_t frames = 64;
            std::vector<Event> events{paramEvent(0, 1, 0), paramEvent(32, 1, split ? 1.0 : 2.0)};
            auto input = scriptedInput(p.inChannels(), frames, 77, rate);
            runPairBlock(p, frames, input, events, w + " mid-block parameter event");
        }

        // Saved state: both builds save the C++ text format, byte for byte the same; either build
        // opens either state and renders the same from it. Saves are deterministic.
        const auto cppState = saveState(p.cpp);
        const auto rustState = saveState(p.rust);
        check(!cppState.empty() && !rustState.empty(), w + " both builds save a state");
        check(saveState(p.cpp) == cppState, w + " C++ state save is deterministic");
        check(saveState(p.rust) == rustState, w + " Rust state save is deterministic");
        check(cppState == rustState, w + " C++ and Rust save the same state bytes");
        for(const auto& state : {cppState, rustState})
        {
            const std::string sw = w + (state == cppState ? " from C++ state" : " from Rust state");
            Pair fresh(cm, rm, split, rate, maxFrames, sw);
            check(loadState(fresh.cpp, state), sw + " C++ opens the state");
            check(loadState(fresh.rust, state), sw + " Rust opens the state");
            compareParamsMetaAndValues(fresh.cpp, fresh.rust, sw + " after loading");
            check(saveState(fresh.cpp) == state, sw + " C++ state round trip is byte for byte the same");
            check(saveState(fresh.rust) == state, sw + " Rust state round trip is byte for byte the same");
            for(int block = 0; block < 4; ++block)
            {
                const uint32_t frames = sizes[block];
                auto events = scriptedEvents(split, block + 2, frames);
                auto input = scriptedInput(fresh.inChannels(), frames, uint64_t(100 + block), rate);
                runPairBlock(fresh, frames, input, events, sw + " block " + std::to_string(block));
            }
        }
    }

    // An empty block still applies its events and updates the crossover filters (C++ updates them
    // before the zero-frame loop), so a band change on an empty block clears the filter state as it
    // would on a sounding block.
    void compareEmptyBlockBandChange(const Module& cm, const Module& rm, double rate)
    {
        const std::string w = "split empty block band change at " + std::to_string(int(rate));
        Pair p(cm, rm, true, rate, maxFrames, w);
        const uint32_t frames = 32;
        std::vector<Event> start{paramEvent(0, 1, 2), paramEvent(0, 2, 3), paramEvent(0, 3, 500), paramEvent(0, 4, 2000), paramEvent(0, 5, 8000)};
        runPairBlock(p, frames, scriptedInput(2, frames, 5, rate), start, w + " fill filter state");
        std::vector<Event> change{paramEvent(0, 1, 2), paramEvent(0, 2, 2)};
        runPairBlock(p, 0, {}, change, w + " empty block changes bands");
        std::vector<Event> restore{paramEvent(0, 1, 2), paramEvent(0, 2, 3), paramEvent(0, 3, 500), paramEvent(0, 4, 2000), paramEvent(0, 5, 8000)};
        runPairBlock(p, frames, scriptedInput(2, frames, 6, rate), restore, w + " bands restored");
    }

    // Generated hostile inputs: extreme and non-finite parameter values, out-of-range values, valid
    // events at times inside the block, per-note and unknown parameters, malformed and wrong-space
    // events, notes and MIDI at odd times, empty and oversized and malformed states, and
    // 44100/48000/96000 Hz.
    std::vector<Event> hostileEvents(std::mt19937& rng, bool split, uint32_t frames)
    {
        const uint32_t paramCount = split ? 5 : 1;
        const double extremeValues[] = {0.0, -0.0, 1e-300, -1e-300, 1e308, -1e308, 1e9, -1e9, 0.5, 1.5, 2.5, 3.5, 19.999, 20.0, 20.001,
                                        199.999, 200.0, 999.999, 1000.0, 1999.999, 2000.0, 8000.0, 19999.999, 20000.0, 2.0, 3.0, 4.0,
                                        std::numeric_limits<double>::quiet_NaN(), std::numeric_limits<double>::infinity(),
                                        -std::numeric_limits<double>::infinity()};
        constexpr size_t extremeCount = sizeof extremeValues / sizeof extremeValues[0];
        std::vector<Event> events;
        const int validCount = int(rng() % 7);
        for(int i = 0; i < validCount; ++i)
        {
            const clap_id id = 1 + rng() % paramCount;
            const double value = extremeValues[rng() % extremeCount];
            const uint32_t time = frames ? uint32_t(rng() % (frames + 1)) : 0;
            events.push_back(paramEvent(time, id, value));
        }
        const int ignoredCount = int(rng() % 9);
        for(int i = 0; i < ignoredCount; ++i)
        {
            const uint32_t time = (rng() % 2) ? 0 : uint32_t(rng() % (frames + 9));
            Event e{};
            switch(rng() % 9)
            {
                case 0: e = paramEvent(time, 0, extremeValues[rng() % extremeCount]); break;
                case 1: e = paramEvent(time, 6 + rng() % 100, extremeValues[rng() % extremeCount]); break;
                case 2: e = perNoteParamEvent(time, 1 + rng() % paramCount, extremeValues[rng() % extremeCount]); break;
                case 3: e = wrongSpaceParamEvent(time, 1 + rng() % paramCount, extremeValues[rng() % extremeCount]); break;
                case 4: e = shortParamEvent(time, 1 + rng() % paramCount); break;
                case 5: e = noteEvent(CLAP_EVENT_NOTE_ON, time, int16_t(rng() % 128), double(rng() % 101) / 100.0, int16_t(rng() % 16), int32_t(rng() % 4)); break;
                case 6: e = noteEvent(CLAP_EVENT_NOTE_OFF, time, int16_t(rng() % 128), 0.0, int16_t(rng() % 16), int32_t(rng() % 4)); break;
                case 7: e = expressionEvent(time, int16_t(rng() % 128), double(rng() % 101) / 100.0); break;
                default: e = midiEvent(time, uint8_t(rng() % 256), uint8_t(rng() % 128), uint8_t(rng() % 128)); break;
            }
            events.push_back(e);
        }
        // A few ignored events at zero and past the block, always present so every case exercises them.
        events.push_back(noteEvent(CLAP_EVENT_NOTE_CHOKE, 0, 60, 0.0, 0, 1));
        events.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, frames + 5, 60, 0.0, 0, 1));
        events.push_back(midiEvent(frames + 1, 0x90, 61, 127));
        std::shuffle(events.begin(), events.end(), rng);
        std::stable_sort(events.begin(), events.end(), [](const Event& a, const Event& b) { return a.header.time < b.header.time; });
        return events;
    }

    std::vector<float> hostileChannel(std::mt19937& rng, uint32_t frames)
    {
        const float values[] = {0.0f, -0.0f, 1.0f, -1.0f, 0.5f, -0.5f, 1e-6f, -1e-6f, 1e-20f, -1e-20f, 1e-38f, -1e-38f, 1e-45f, 0.1f, -0.3f, 0.999f};
        std::vector<float> out(frames);
        for(uint32_t i = 0; i < frames; ++i) out[i] = values[rng() % (sizeof values / sizeof values[0])];
        return out;
    }

    std::string formatStateValue(double v)
    {
        char b[64];
        std::snprintf(b, sizeof b, "%.17g", v);
        return b;
    }

    std::vector<uint8_t> hostileState(std::mt19937& rng, bool split, int index)
    {
        const std::string header = split ? "oscairn-split-1" : "oscairn-join-1";
        auto validBody = [&](double mode, double bands, double c1, double c2, double c3) {
            std::string s = header + " " + formatStateValue(mode);
            if(split) s += " " + formatStateValue(bands) + " " + formatStateValue(c1) + " " + formatStateValue(c2) + " " + formatStateValue(c3);
            return s + "\n";
        };
        switch(index % 18)
        {
            case 0: return {};
            case 1: return std::vector<uint8_t>(300, ' ');
            case 2: return std::vector<uint8_t>(257, 'a');
            case 3:
            {
                auto s = validBody(0, 2, 200, 2000, 8000);
                s.push_back('\0');
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 4:
            {
                const std::string s = "oscairn-other-1 0 2 200 2000 8000\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 5:
            {
                const std::string s = header + " 0 2 200 2000";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 6:
            {
                const std::string s = header + " 3 2 200 2000 8000\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 7:
            {
                const std::string s = header + " 0 2 19.999 2000 20000.001\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 8:
            {
                const std::string s = header + " 0 2 nan 2000 8000\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 9:
            {
                const std::string s = header + " 0 2 inf 2000 8000\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 10:
            {
                auto s = validBody(1, 3, 150, 2500, 9000);
                s += "extra\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 11:
            {
                std::string s = " \t\n" + header + "\t0\n 2\r 200\t2000\n8000   \n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 12:
            {
                const std::string s = header + " 0 2 0x1F4 +2000 8e3\n";
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 13:
            {
                // A state with valid values at the extremes of the parameters, split or join.
                auto s = validBody(split ? 2 : 2, split ? 4 : 2, 20, 20000, 20);
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 14:
            {
                // Canonical state with random valid values (stepped values are whole, as any saved state has).
                const double mode = double(rng() % 3);
                const double bands = 2 + double(rng() % 3);
                const double c1 = double(20 + rng() % 19981) + double(rng() % 100) / 100.0;
                const double c2 = double(20 + rng() % 19981) + double(rng() % 100) / 100.0;
                const double c3 = double(20 + rng() % 19981) + double(rng() % 100) / 100.0;
                auto s = validBody(mode, bands, c1, c2, c3);
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 16:
            {
                // Non-whole stepped values and a 17-digit crossover: C++ stores loaded values exactly
                // (no step rounding) and both builds save the same bytes.
                auto s = validBody(1.5, 2.5, 20.1, 1999.5, 20000);
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            case 17:
            {
                // Negative zero for Mode: C++ accepts it and saves it as "-0".
                auto s = validBody(-0.0, 2.0, 20, 2000, 8000);
                return std::vector<uint8_t>(s.begin(), s.end());
            }
            default:
            {
                // Random hostile bytes: never a valid header, sometimes NUL, varied lengths.
                const uint32_t length = rng() % 301;
                std::vector<uint8_t> bytes(length);
                for(auto& b : bytes) b = uint8_t(rng() % 256);
                if(bytes.size() >= 4 && std::memcmp(bytes.data(), "OSCS", 4) == 0) bytes[0] = 'X';
                return bytes;
            }
        }
    }

    void hostileCases(const Module& cm, const Module& rm, int count)
    {
        std::mt19937 rng(0x4525b11u);
        const double rates[] = {44100.0, 48000.0, 96000.0};
        const uint32_t sizes[] = {0, 1, 2, 3, 17, 37, 64, 65, 127, 256};
        uint32_t emptyOrOversized = 0, extremeParams = 0, acceptedStates = 0, rejectedStates = 0;
        for(int c = 0; c < count; ++c)
        {
            const bool split = (c % 2) == 0;
            const double rate = rates[c % 3];
            const std::string w = "hostile case " + std::to_string(c) + (split ? " split" : " join") + " at " + std::to_string(int(rate));
            Pair p(cm, rm, split, rate, maxFrames, w);

            // Some cases first move the parameters off their defaults so a refused state must leave them alone.
            if(c % 5 == 0)
            {
                auto events = hostileEvents(rng, split, 17);
                events.erase(std::remove_if(events.begin(), events.end(), [](const Event& e) { return e.header.time != 0; }), events.end());
                std::vector<std::vector<float>> input(p.inChannels(), std::vector<float>(17));
                for(auto& ch : input) ch = hostileChannel(rng, 17);
                runPairBlock(p, 17, input, events, w + " setup block");
            }

            const auto state = hostileState(rng, split, c);
            if(state.empty() || state.size() > 256) ++emptyOrOversized;
            const bool lc = loadState(p.cpp, state);
            const bool lr = loadState(p.rust, state);
            check(lc == lr, w + " state load result: C++ " + std::to_string(lc) + " Rust " + std::to_string(lr));
            if(lc && lr) ++acceptedStates; else ++rejectedStates;
            compareParamsMetaAndValues(p.cpp, p.rust, w + " after state");
            if(lc && lr) check(saveState(p.cpp) == saveState(p.rust), w + " saved state bytes after load");

            const int blocks = 1 + int(rng() % 3);
            for(int b = 0; b < blocks; ++b)
            {
                const uint32_t frames = sizes[rng() % (sizeof sizes / sizeof sizes[0])];
                std::vector<std::vector<float>> input(p.inChannels());
                for(auto& ch : input) ch = hostileChannel(rng, frames);
                auto events = hostileEvents(rng, split, frames);
                for(const auto& e : events)
                    if(e.header.type == CLAP_EVENT_PARAM_VALUE && e.header.space_id == CLAP_CORE_EVENT_SPACE_ID && e.header.size >= sizeof(clap_event_param_value_t) &&
                       e.param.note_id == -1 && e.param.port_index == -1 && e.param.channel == -1 && e.param.key == -1)
                        ++extremeParams;
                runPairBlock(p, frames, input, events, w + " block " + std::to_string(b) + " (" + std::to_string(frames) + " frames)");
            }
        }
        std::printf("ok: %d generated hostile cases (%u empty/oversized states, %u accepted states, %u refused states, %u valid extreme parameter events)\n",
                    count, emptyOrOversized, acceptedStates, rejectedStates, extremeParams);
        check(count >= 200, "at least 200 generated hostile cases");
    }
}

int main(int argc, char** argv)
{
    if(argc < 3)
    {
        std::fprintf(stderr, "usage: oscairn-splitters-rust-differential CPP.clap RUST.clap\n");
        return 2;
    }
    Module cpp = openModule(argv[1], "C++");
    Module rust = openModule(argv[2], "Rust");
    compareDescriptors(cpp, rust);
    compareActivationRates(cpp, rust);
    compareBadBuffers(cpp, rust);

    for(const bool split : {true, false})
        for(const double rate : {44100.0, 48000.0, 96000.0})
            scriptedSequence(cpp, rust, split, rate);
    for(const double rate : {44100.0, 48000.0, 96000.0})
        compareMonoJoin(cpp, rust, rate);
    for(const double rate : {44100.0, 48000.0, 96000.0})
        compareEmptyBlockBandChange(cpp, rust, rate);

    hostileCases(cpp, rust, 260);

    closeModule(cpp);
    closeModule(rust);
    if(failures)
    {
        std::fprintf(stderr, "%d failure(s) in %llu checks\n", failures, static_cast<unsigned long long>(checks));
        return 1;
    }
    std::printf("ok: C++ and Rust Split and Join are equal at full precision (%llu checks)\n", static_cast<unsigned long long>(checks));
    return 0;
}
