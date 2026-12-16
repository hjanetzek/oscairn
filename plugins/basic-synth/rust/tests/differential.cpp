// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ Basic Synth (plugins/basic-synth/basic_synth.cpp) and the Rust port
// (plugins/basic-synth/rust) loaded through the CLAP C API, given the same scripted and hostile
// inputs, and compared at full precision: descriptors, ports, parameters and their texts, every
// output sample's bits, every output note event, parameter values, voice-budget reports, and state
// (the C++ build's text snapshot loaded in the Rust build, the Rust state's body compared to it,
// and both round trips). Also checks that a state saved by C++ opens in Rust and renders the same.
//
//   oscairn-basic-synth-rust-differential CPP.clap RUST.clap
#include "AllocationGuard.h"

#include <clap/clap.h>
#include <clap/ext/audio-ports-activation.h>
#include <clap/ext/audio-ports.h>
#include <clap/ext/note-ports.h>
#include <clap/ext/params.h>
#include <clap/ext/state.h>
#include <oscairn-clap/sound-contexts.h>
#include <oscairn-clap/ui.h>
#include <oscairn-clap/voice-budget.h>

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
    bool sameValue(double a, double b) { return a == b; }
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
    constexpr uint32_t maxFrames = 256;
    constexpr uint32_t busCount = 9;
    constexpr size_t MAX_STATE_LIMIT = 16384;
    constexpr const char* pluginId = "org.oscairn.basic-synth";
    std::string cstr(const char* s) { return s ? std::string(s) : std::string("<null>"); }

    const clap_host_t host = {CLAP_VERSION, nullptr, "oscairn-basic-synth-rust-differential", "Oscairn", "", "1",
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
        const clap_plugin_note_ports_t* notes = nullptr;
        const oscairn_plugin_ui_t* ui = nullptr;
        const oscairn_plugin_voice_budget_t* budget = nullptr;
        const oscairn_plugin_sound_contexts_t* contexts = nullptr;
        bool cpp = false;
    };

    Plugin makePlugin(const Module& m, double rate, uint32_t frames, const std::string& what, bool cpp)
    {
        Plugin pl;
        pl.cpp = cpp;
        pl.p = m.factory->create_plugin(m.factory, &host, pluginId);
        if(!pl.p) fatal(what + ": create_plugin returned null");
        if(!pl.p->init(pl.p)) fatal(what + ": init failed");
        if(!pl.p->activate(pl.p, rate, 1, frames)) fatal(what + ": activate failed");
        if(!pl.p->start_processing(pl.p)) fatal(what + ": start_processing failed");
        pl.params = static_cast<const clap_plugin_params_t*>(pl.p->get_extension(pl.p, CLAP_EXT_PARAMS));
        pl.state = static_cast<const clap_plugin_state_t*>(pl.p->get_extension(pl.p, CLAP_EXT_STATE));
        pl.audio = static_cast<const clap_plugin_audio_ports_t*>(pl.p->get_extension(pl.p, CLAP_EXT_AUDIO_PORTS));
        pl.notes = static_cast<const clap_plugin_note_ports_t*>(pl.p->get_extension(pl.p, CLAP_EXT_NOTE_PORTS));
        pl.ui = static_cast<const oscairn_plugin_ui_t*>(pl.p->get_extension(pl.p, OSCAIRN_EXT_UI));
        pl.budget = static_cast<const oscairn_plugin_voice_budget_t*>(pl.p->get_extension(pl.p, OSCAIRN_EXT_VOICE_BUDGET_DRAFT_2));
        if(!pl.budget) pl.budget = static_cast<const oscairn_plugin_voice_budget_t*>(pl.p->get_extension(pl.p, OSCAIRN_EXT_VOICE_BUDGET));
        pl.contexts = static_cast<const oscairn_plugin_sound_contexts_t*>(pl.p->get_extension(pl.p, OSCAIRN_EXT_SOUND_CONTEXTS));
        if(!pl.params || !pl.audio || !pl.notes || !pl.ui || !pl.budget)
            fatal(what + ": missing params, audio-ports, note-ports, ui or voice-budget extension");
        if(cpp && !pl.contexts) fatal(what + ": C++ has no sound-contexts extension");
        if(!cpp && !pl.state) fatal(what + ": Rust has no state extension");
        const auto activation = static_cast<const clap_plugin_audio_ports_activation_t*>(pl.p->get_extension(pl.p, CLAP_EXT_AUDIO_PORTS_ACTIVATION));
        if(activation && activation->set_active)
            for(uint32_t i = 0; i < busCount; ++i)
                if(!activation->set_active(pl.p, false, i, true, 0)) fatal(what + ": activate output port failed");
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

    union Event
    {
        clap_event_header_t header;
        clap_event_note_t note;
        clap_event_note_expression_t expression;
        clap_event_param_value_t param;
        clap_event_param_mod_t mod;
        clap_event_midi_t midi;
    };

    Event paramEvent(uint32_t time, clap_id id, double value, int16_t channel = -1, int16_t key = -1, int32_t noteId = -1, int16_t port = -1)
    {
        Event e{};
        e.param = {{sizeof(clap_event_param_value_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, 0}, id, nullptr, noteId, port, channel, key, value};
        return e;
    }
    Event paramModEvent(uint32_t time, clap_id id, double amount, int16_t channel = -1, int16_t key = -1, int32_t noteId = -1, int16_t port = -1)
    {
        Event e{};
        e.mod = {{sizeof(clap_event_param_mod_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_MOD, 0}, id, nullptr, noteId, port, channel, key, amount};
        return e;
    }
    Event wrongSpaceParamEvent(uint32_t time, clap_id id, double value)
    {
        Event e{};
        e.param = {{sizeof(clap_event_param_value_t), time, 42, CLAP_EVENT_PARAM_VALUE, 0}, id, nullptr, -1, -1, -1, -1, value};
        return e;
    }
    Event noteEvent(uint16_t type, uint32_t time, int16_t key, double velocity, int16_t channel = 0, int32_t noteId = -1, int16_t port = 0)
    {
        Event e{};
        e.note = {{sizeof(clap_event_note_t), time, CLAP_CORE_EVENT_SPACE_ID, type, 0}, noteId, port, channel, key, velocity};
        return e;
    }
    Event expressionEvent(uint32_t time, int16_t key, double value, int32_t kind = CLAP_NOTE_EXPRESSION_PRESSURE, int16_t channel = -1, int32_t noteId = -1, int16_t port = 0)
    {
        Event e{};
        e.expression = {{sizeof(clap_event_note_expression_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_NOTE_EXPRESSION, 0}, kind, noteId, port, channel, key, value};
        return e;
    }
    Event midiEvent(uint32_t time, uint8_t a, uint8_t b, uint8_t c, uint16_t port = 0)
    {
        Event e{};
        e.midi = {{sizeof(clap_event_midi_t), time, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, 0}, port, {a, b, c}};
        return e;
    }

    struct NoteOut
    {
        uint32_t size = 0, time = 0, space = 0, type = 0, flags = 0;
        int32_t noteId = 0;
        int16_t port = 0, channel = 0, key = 0;
        double velocity = 0;
    };
    struct OutEvents
    {
        uint32_t count = 0;
        uint32_t other = 0;
        std::array<NoteOut, 2048> events{};
    };

    uint32_t inputSize(const clap_input_events_t* l) { return static_cast<uint32_t>(static_cast<const std::vector<Event>*>(l->ctx)->size()); }
    const clap_event_header_t* inputGet(const clap_input_events_t* l, uint32_t i)
    {
        return &(*static_cast<const std::vector<Event>*>(l->ctx))[i].header;
    }
    bool outputPush(const clap_output_events_t* l, const clap_event_header_t* h)
    {
        auto& o = *static_cast<OutEvents*>(l->ctx);
        if(h->type != CLAP_EVENT_NOTE_END || h->size < sizeof(clap_event_note_t))
        {
            ++o.other;
            return true;
        }
        if(o.count >= o.events.size()) return false;
        const auto* n = reinterpret_cast<const clap_event_note_t*>(h);
        NoteOut& out = o.events[o.count++];
        out.size = h->size;
        out.time = h->time;
        out.space = h->space_id;
        out.type = h->type;
        out.flags = h->flags;
        out.noteId = n->note_id;
        out.port = n->port_index;
        out.channel = n->channel;
        out.key = n->key;
        out.velocity = n->velocity;
        return true;
    }

    struct Buffers
    {
        uint32_t outPorts = 0, capacity = 0;
        std::vector<std::vector<float>> out;
        std::vector<std::array<float*, 2>> outPtr;
        std::vector<clap_audio_buffer_t> outBuf;

        void init(uint32_t outP, uint32_t cap)
        {
            outPorts = outP;
            capacity = cap;
            out.assign(outP * 2, std::vector<float>(cap, 0.0f));
            outPtr.resize(outP);
            outBuf.assign(outP, {});
            for(uint32_t p = 0; p < outP; ++p)
            {
                outPtr[p] = {out[p * 2].data(), out[p * 2 + 1].data()};
                outBuf[p] = {outPtr[p].data(), nullptr, 2, 0, 0};
            }
        }
        void sentinel(uint32_t frames, float value)
        {
            for(auto& ch : out)
                if(frames) std::fill_n(ch.begin(), frames, value);
        }
    };

    clap_process_status processBlock(Plugin& pl, Buffers& b, uint32_t frames, std::vector<Event>& events, OutEvents& out, int64_t steadyTime)
    {
        clap_input_events_t in = {&events, inputSize, inputGet};
        clap_output_events_t outList = {&out, outputPush};
        clap_process_t proc = {};
        proc.steady_time = steadyTime;
        proc.frames_count = frames;
        proc.audio_inputs = nullptr;
        proc.audio_inputs_count = 0;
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
                    return "port " + std::to_string(c / 2) + " channel " + std::to_string(c % 2) + " sample " + std::to_string(i) + ": C++ " +
                           hexFloat(a.out[c][i]) + " (" + std::to_string(a.out[c][i]) + ") Rust " + hexFloat(b.out[c][i]) + " (" +
                           std::to_string(b.out[c][i]) + ")";
        return "";
    }

    void compareOutEvents(const OutEvents& a, const OutEvents& b, const std::string& w)
    {
        check(a.count == b.count && a.other == b.other, w + " output event count: " + std::to_string(a.count) + "/" + std::to_string(a.other) + " / " +
                                                          std::to_string(b.count) + "/" + std::to_string(b.other));
        for(uint32_t i = 0; i < std::min(a.count, b.count); ++i)
        {
            const auto& x = a.events[i];
            const auto& y = b.events[i];
            const std::string ew = w + " output event " + std::to_string(i);
            check(x.size == y.size && x.time == y.time && x.space == y.space && x.type == y.type && x.flags == y.flags, ew + " header");
            check(x.noteId == y.noteId && x.port == y.port && x.channel == y.channel && x.key == y.key, ew + " note fields");
            check(sameDouble(x.velocity, y.velocity), ew + " velocity");
        }
    }

    std::vector<uint8_t> saveStateStream(const clap_plugin_state_t* state, const clap_plugin_t* p)
    {
        std::vector<uint8_t> bytes;
        clap_ostream_t stream = {&bytes, [](const clap_ostream_t* s, const void* data, uint64_t size) -> int64_t {
                                     auto& v = *static_cast<std::vector<uint8_t>*>(s->ctx);
                                     const auto n = std::min<uint64_t>({size, 7, uint64_t(1) << 20});
                                     v.insert(v.end(), static_cast<const uint8_t*>(data), static_cast<const uint8_t*>(data) + n);
                                     return int64_t(n);
                                 }};
        if(!state || !state->save || !state->save(p, &stream)) return {};
        return bytes;
    }
    bool loadStateStream(const clap_plugin_state_t* state, const clap_plugin_t* p, const std::vector<uint8_t>& bytes)
    {
        struct Source { const std::vector<uint8_t>* bytes; size_t at; } source{&bytes, 0};
        clap_istream_t stream = {&source, [](const clap_istream_t* s, void* buffer, uint64_t size) -> int64_t {
                                     auto& src = *static_cast<Source*>(s->ctx);
                                     const auto n = std::min<uint64_t>({size, 5, src.bytes->size() - src.at});
                                     if(n) std::memcpy(buffer, src.bytes->data() + src.at, n);
                                     src.at += n;
                                     return int64_t(n);
                                 }};
        return state && state->load && state->load(p, &stream);
    }

    std::vector<uint8_t> saveCpp(Plugin& pl) { return saveStateStream(pl.contexts ? pl.contexts->state : nullptr, pl.p); }
    std::vector<uint8_t> saveRust(Plugin& pl) { return saveStateStream(pl.state, pl.p); }
    bool loadCpp(Plugin& pl, const std::vector<uint8_t>& bytes) { return loadStateStream(pl.contexts ? pl.contexts->state : nullptr, pl.p, bytes); }
    bool loadRust(Plugin& pl, const std::vector<uint8_t>& bytes) { return loadStateStream(pl.state, pl.p, bytes); }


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
            check(cstr(a->id) == cstr(b->id), w + " id");
            check(cstr(a->name) == cstr(b->name), w + " name");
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
                check(cstr(fa) == cstr(fb), w + " feature " + std::to_string(k));
                if(!fa || !fb) break;
            }
        }
        check(c.factory->create_plugin(c.factory, &host, "org.example.other") == nullptr &&
                  r.factory->create_plugin(r.factory, &host, "org.example.other") == nullptr,
              "unknown plugin id makes nothing");
    }

    void comparePorts(Plugin& c, Plugin& r, const std::string& w)
    {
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
            check(!c.audio->get(c.p, cn, input, &dummy) && !r.audio->get(r.p, rn, input, &dummy), w + " no audio port past the end");
        }
        const uint32_t cn = c.notes->count(c.p, true);
        const uint32_t rn = r.notes->count(r.p, true);
        check(cn == rn, w + " note input count");
        for(uint32_t i = 0; i < std::max(cn, rn); ++i)
        {
            clap_note_port_info_t a{}, b{};
            const bool oa = c.notes->get(c.p, i, true, &a);
            const bool ob = r.notes->get(r.p, i, true, &b);
            check(oa == ob, w + " note port " + std::to_string(i) + " presence");
            if(!oa || !ob) continue;
            check(a.id == b.id, w + " note port id");
            check(a.supported_dialects == b.supported_dialects, w + " note port dialects");
            check(a.preferred_dialect == b.preferred_dialect, w + " note port preferred");
            check(cstr(a.name) == cstr(b.name), w + " note port name");
        }
        check(c.notes->count(c.p, false) == 0 && r.notes->count(r.p, false) == 0, w + " no note outputs");
    }

    void compareParams(Plugin& c, Plugin& r, const std::string& w)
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
            oscairn_param_hint_t ha{}, hb{};
            const bool ua = c.ui->param_hint(c.p, a.id, &ha);
            const bool ub = r.ui->param_hint(r.p, b.id, &hb);
            check(ua == ub, pw + " hint presence");
            if(ua && ub)
            {
                check(ha.widget == hb.widget, pw + " hint widget");
                check(ha.priority == hb.priority, pw + " hint priority");
                check(ha.range_high == hb.range_high, pw + " hint range_high");
                check(ha.group == hb.group, pw + " hint group");
                check(ha.role == hb.role, pw + " hint role");
                check(ha.view == hb.view, pw + " hint view");
                check(ha.field == hb.field, pw + " hint field");
                check(ha.index == hb.index, pw + " hint index");
            }
        }
        oscairn_param_hint_t dummy{};
        check(!c.ui->param_hint(c.p, 0, &dummy) && !r.ui->param_hint(r.p, 0, &dummy), w + " no hint id 0");
        check(!c.ui->param_hint(c.p, cn + 1, &dummy) && !r.ui->param_hint(r.p, rn + 1, &dummy), w + " no hint past end");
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
        const double nan = std::numeric_limits<double>::quiet_NaN();
        const double inf = std::numeric_limits<double>::infinity();
        const std::vector<double> values{0.0, -0.0, 0.002, 0.12, 0.123456789, 0.25, 0.35, 0.5, 0.75, 1.0, 1.49, 1.5, 1.51, 2.0, 2.5, 3.0,
                                         7.0, 8.0, 8.9, 24.0, 40.0, 50.0, 100.0, 200.0, -0.1, -1.0, 1e9, 0.125, 0.135, 1e-9, 1e-300, 1e300,
                                         nan, inf, -inf};
        for(uint32_t i = 0; i < c.params->count(c.p); ++i)
        {
            clap_param_info_t info{};
            if(!c.params->get_info(c.p, i, &info)) continue;
            for(const double value : values)
            {
                char a[64] = {}, b[64] = {};
                const bool oa = c.params->value_to_text(c.p, info.id, value, a, sizeof a);
                const bool ob = r.params->value_to_text(r.p, info.id, value, b, sizeof b);
                const std::string vw = w + " value_to_text id " + std::to_string(info.id) + " value " + std::to_string(value);
                check(oa == ob, vw + " presence");
                if(oa && ob) check(cstr(a) == cstr(b), vw + ": \"" + cstr(a) + "\" / \"" + cstr(b) + "\"");
                // A value's own text parses back the same way in both builds (and, when accepted,
                // to the same value).
                if(oa && ob)
                {
                    double ca = 0, ra = 0;
                    const bool pa = c.params->text_to_value(c.p, info.id, a, &ca);
                    const bool pb = r.params->text_to_value(r.p, info.id, b, &ra);
                    const std::string pw = w + " text_to_value own text id " + std::to_string(info.id) + " \"" + cstr(a) + "\"";
                    check(pa == pb, pw + " presence");
                    if(pa && pb) check(sameDouble(ca, ra), pw + ": " + hexDouble(ca) + " / " + hexDouble(ra));
                }
            }
            // Truncation to a small buffer must leave a NUL-terminated prefix.
            char a[4] = {}, b[4] = {};
            const bool oa = c.params->value_to_text(c.p, info.id, 0.5, a, sizeof a);
            const bool ob = r.params->value_to_text(r.p, info.id, 0.5, b, sizeof b);
            check(oa == ob && cstr(a) == cstr(b), w + " value_to_text short buffer id " + std::to_string(info.id));
        }
        // Output bus id 8 reads and writes as "Main", "Bus 1" to "Bus 8"; a plain number still
        // reads, and both directions agree with the C++ build.
        const char* busNames[] = {"Main", "Bus 1", "Bus 2", "Bus 3", "Bus 4", "Bus 5", "Bus 6", "Bus 7", "Bus 8"};
        for(int i = 0; i <= 8; ++i)
        {
            char a[64] = {}, b[64] = {};
            const bool oa = c.params->value_to_text(c.p, 8, double(i), a, sizeof a);
            const bool ob = r.params->value_to_text(r.p, 8, double(i), b, sizeof b);
            const std::string nw = w + " output bus value_to_text " + std::to_string(i);
            check(oa == ob, nw + " presence");
            if(oa && ob) check(cstr(a) == cstr(b) && cstr(a) == busNames[i], nw + ": \"" + cstr(a) + "\" / \"" + cstr(b) + "\"");
            double ca = 0, ra = 0;
            const bool pa = c.params->text_to_value(c.p, 8, busNames[i], &ca);
            const bool pb = r.params->text_to_value(r.p, 8, busNames[i], &ra);
            const std::string bw = w + " output bus text_to_value \"" + std::string(busNames[i]) + "\"";
            check(pa && pb, bw + " presence: C++ " + std::to_string(pa) + " Rust " + std::to_string(pb));
            if(pa && pb) check(sameDouble(ca, ra) && ca == double(i), bw + ": " + hexDouble(ca) + " / " + hexDouble(ra));
        }
        const char* texts[] = {"", " ", "%", "cents", "0", "1", "2", "2.0", "1.5", "0.5", "0.50", "1e-1", "0x1p-1", "0x1p-1%",
                               "+50%", "-0", "-0.0", "50%", "150%", "60 cents", "60cents", "60 cents x", "50 %", " 50%", "50% ",
                               "50", "50%\n", "saw", "Saw", "SAW", "saw ", "Detuned saws", "Square", "off", "Off", "Vibrato",
                               "nan", "inf", "infinity", "1e400", "1e-400", "1,5", "0.5x", "0.5 s", "0.500 s", "2 s", "2.000 s",
                               "Main", "main", "Bus 0", "Bus 9", "Bus1", "Bus  8", "Bus +3", "Bus \t3", "Bus 1x", "Bus 1 ", "8"};
        for(uint32_t i = 0; i < c.params->count(c.p); ++i)
        {
            clap_param_info_t info{};
            if(!c.params->get_info(c.p, i, &info)) continue;
            for(const char* text : texts)
            {
                double ca = 0, ra = 0;
                const bool pa = c.params->text_to_value(c.p, info.id, text, &ca);
                const bool pb = r.params->text_to_value(r.p, info.id, text, &ra);
                const std::string tw = w + " text_to_value id " + std::to_string(info.id) + " \"" + text + "\"";
                check(pa == pb, tw + " presence: C++ " + std::to_string(pa) + " Rust " + std::to_string(pb));
                if(pa && pb) check(sameDouble(ca, ra), tw + ": " + hexDouble(ca) + " / " + hexDouble(ra));
            }
        }
        char buf[64] = {};
        double out = 0;
        for(uint32_t id : {0u, c.params->count(c.p) + 1, 999u})
        {
            check(!c.params->value_to_text(c.p, id, 1.0, buf, sizeof buf) && !r.params->value_to_text(r.p, id, 1.0, buf, sizeof buf),
                  w + " value_to_text unknown id " + std::to_string(id));
            check(!c.params->text_to_value(c.p, id, "1", &out) && !r.params->text_to_value(r.p, id, "1", &out), w + " text_to_value unknown id " + std::to_string(id));
        }
    }

    void compareVoiceState(Plugin& c, Plugin& r, const std::string& w)
    {
        double ca = 0, ra = 0;
        const uint32_t cv = c.budget->active_voices(c.p, &ca);
        const uint32_t rv = r.budget->active_voices(r.p, &ra);
        check(cv == rv, w + " active voices: " + std::to_string(cv) + " / " + std::to_string(rv));
        check(sameDouble(ca, ra), w + " voice cost");
        const uint32_t capacities[] = {0, 1, 3, 128, 200};
        for(const uint32_t cap : capacities)
        {
            std::array<oscairn_voice_budget_note_t, 200> cn{}, rn{};
            const uint32_t cnum = c.budget->notes ? c.budget->notes(c.p, cn.data(), cap) : 0;
            const uint32_t rnum = r.budget->notes ? r.budget->notes(r.p, rn.data(), cap) : 0;
            const std::string nw = w + " notes cap " + std::to_string(cap);
            check(cnum == rnum, nw + " count: " + std::to_string(cnum) + " / " + std::to_string(rnum));
            for(uint32_t i = 0; i < std::min(cnum, rnum); ++i)
            {
                check(cn[i].note_id == rn[i].note_id && cn[i].port_index == rn[i].port_index && cn[i].channel == rn[i].channel &&
                          cn[i].key == rn[i].key && cn[i].voices == rn[i].voices,
                      nw + " entry " + std::to_string(i));
                check(sameDouble(cn[i].loudness, rn[i].loudness), nw + " loudness " + std::to_string(i));
            }
        }
        for(const uint32_t cap : {0u, 1u, 8u, 16u})
        {
            std::array<oscairn_voice_budget_importance_t, 16> ci{}, ri{};
            const uint32_t cnum = c.budget->importance ? c.budget->importance(c.p, ci.data(), cap) : 0;
            const uint32_t rnum = r.budget->importance ? r.budget->importance(r.p, ri.data(), cap) : 0;
            const std::string iw = w + " importance cap " + std::to_string(cap);
            check(cnum == rnum, iw + " count: " + std::to_string(cnum) + " / " + std::to_string(rnum));
            for(uint32_t i = 0; i < std::min(cnum, rnum); ++i)
            {
                check(ci[i].context == ri[i].context && ci[i].voices == ri[i].voices && ci[i].count == ri[i].count, iw + " entry " + std::to_string(i));
                check(sameDouble(ci[i].weight, ri[i].weight), iw + " weight " + std::to_string(i));
                for(uint32_t k = 0; k < 16; ++k)
                {
                    const auto& a = ci[i].least[k];
                    const auto& b = ri[i].least[k];
                    check(a.tier == b.tier && a.flags == b.flags && a.age_ms == b.age_ms, iw + " least fields " + std::to_string(i) + "/" + std::to_string(k));
                    check(sameDouble(a.level_db, b.level_db) && sameDouble(a.weight, b.weight), iw + " least values " + std::to_string(i) + "/" + std::to_string(k));
                }
            }
        }
    }

    struct Pair
    {
        Plugin cpp, rust;
        Buffers cppBuf, rustBuf;
        double rate;
        std::string name;
        int64_t steady = 0;

        Pair(const Module& cm, const Module& rm, double rate_, uint32_t cap, const std::string& name_)
            : rate(rate_), name(name_)
        {
            cpp = makePlugin(cm, rate, cap, name + " C++", true);
            rust = makePlugin(rm, rate, cap, name + " Rust", false);
            cppBuf.init(busCount, cap);
            rustBuf.init(busCount, cap);
        }
        ~Pair()
        {
            destroyPlugin(cpp);
            destroyPlugin(rust);
        }
    };

    void runPairBlock(Pair& p, uint32_t frames, std::vector<Event>& events, const std::string& w)
    {
        const float sentinel = -777.0f;
        p.cppBuf.sentinel(frames, sentinel);
        p.rustBuf.sentinel(frames, sentinel);
        OutEvents oc{}, orr{};
        const int64_t st = p.steady;
        const auto sc = processBlock(p.cpp, p.cppBuf, frames, events, oc, st);
        const auto sr = processBlock(p.rust, p.rustBuf, frames, events, orr, st);
        p.steady += frames;
        check(sc == sr, w + " process status: " + std::to_string(sc) + " / " + std::to_string(sr));
        check(sc == CLAP_PROCESS_CONTINUE, w + " process status is CONTINUE");
        const bool same = sameOutputs(p.cppBuf, p.rustBuf, frames);
        check(same, w + " audio bits" + (same ? "" : ": " + firstOutputDifference(p.cppBuf, p.rustBuf, frames)));
        compareOutEvents(oc, orr, w);
        compareParams(p.cpp, p.rust, w);
        compareVoiceState(p.cpp, p.rust, w);
    }

    uint32_t t(uint32_t frames, uint32_t x) { return frames == 0 ? 0 : std::min(x, frames - 1); }

    void scriptedSequence(const Module& cm, const Module& rm, double rate)
    {
        const std::string w = "scripted at " + std::to_string(int(rate));
        Pair p(cm, rm, rate, maxFrames, w);
        compareDescriptors(cm, rm);
        comparePorts(p.cpp, p.rust, w);
        compareParams(p.cpp, p.rust, w);
        compareValueTexts(p.cpp, p.rust, w);
        const uint32_t sizes[] = {1, 64, 37, 64, 37, 1, 64, 37, 64, 37, 1, 64, 37, 64, 37, 1, 64, 37, 64, 37, 1, 64, 37, 64, 37, 64};
        const uint32_t count = uint32_t(sizeof sizes / sizeof sizes[0]);
        for(uint32_t block = 0; block < count; ++block)
        {
            const uint32_t f = sizes[block];
            std::vector<Event> ev;
            switch(block % 26)
            {
                case 0:
                    for(clap_id id = 1; id <= 14; ++id)
                    {
                        static const double defaults[14] = {1, 1, .5, 0, 7, 0, 0, 0, 2, 0, .002, .25, .35, .12};
                        ev.push_back(paramEvent(t(f, id % 5), id, defaults[id - 1]));
                    }
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, t(f, 1), 67, 0.6, 1, 2));
                    ev.push_back(expressionEvent(t(f, 2), 60, 0.7));
                    ev.push_back(expressionEvent(t(f, 3), 60, 0.5, CLAP_NOTE_EXPRESSION_VOLUME));
                    ev.push_back(midiEvent(t(f, 4), 0xb0, 1, 127));
                    ev.push_back(midiEvent(t(f, 5), 0xe0, 0, 127));
                    break;
                case 1:
                    ev.push_back(paramEvent(0, 4, 1));
                    ev.push_back(paramEvent(0, 5, 12));
                    ev.push_back(paramEvent(0, 1, 0.65));
                    ev.push_back(paramEvent(0, 6, 6));
                    ev.push_back(paramEvent(0, 7, 100));
                    ev.push_back(paramEvent(0, 10, 0));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 48, 0.9, 2, 3));
                    ev.push_back(midiEvent(t(f, 2), 0xb0, 1, 64, 0));
                    break;
                case 2:
                    ev.push_back(paramEvent(0, 4, 2));
                    ev.push_back(paramEvent(0, 5, 50));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 72, 0.75, 3, 4));
                    ev.push_back(expressionEvent(t(f, 1), 72, 1.0, CLAP_NOTE_EXPRESSION_PRESSURE, 3, 4));
                    ev.push_back(expressionEvent(t(f, 2), 72, 2.0, CLAP_NOTE_EXPRESSION_VOLUME, 3, 4));
                    ev.push_back(midiEvent(t(f, 3), 0xe0, 0, 0, 0));
                    break;
                case 3:
                case 4:
                case 5:
                case 6:
                case 7:
                case 8:
                case 9:
                case 10:
                    ev.push_back(paramEvent(0, 8, double(block % 26 - 2)));
                    ev.push_back(paramEvent(0, 4, double(block % 3)));
                    ev.push_back(paramEvent(0, 1, 0.8));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, int16_t(40 + block), 0.7, int16_t(block % 16), int32_t(block)));
                    break;
                case 11:
                    ev.push_back(paramEvent(0, 8, 0));
                    ev.push_back(paramEvent(0, 10, 1));
                    ev.push_back(paramEvent(0, 6, 0));
                    ev.push_back(paramEvent(0, 7, 0));
                    ev.push_back(midiEvent(0, 0xb0, 1, 127, 0));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 55, 0.8, 0, 11));
                    break;
                case 12:
                    ev.push_back(paramEvent(0, 11, 0));
                    ev.push_back(paramEvent(0, 12, 0));
                    ev.push_back(paramEvent(0, 13, 1));
                    ev.push_back(paramEvent(0, 14, 0));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 62, 0.8, 0, 12));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, t(f, 1), 62, 0.0, 0, 12));
                    break;
                case 13:
                    ev.push_back(paramEvent(0, 11, 2));
                    ev.push_back(paramEvent(0, 12, 2));
                    ev.push_back(paramEvent(0, 13, 0));
                    ev.push_back(paramEvent(0, 14, 2));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 57, 0.8, 0, 13));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, t(f, 2), 57, 0.0, 0, 13));
                    break;
                case 14:
                    ev.push_back(paramEvent(0, 3, 1));
                    ev.push_back(paramEvent(0, 1, 1));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 64, 1.0, 0, 14));
                    ev.push_back(expressionEvent(t(f, 1), 64, 1.0, CLAP_NOTE_EXPRESSION_PRESSURE, 0, 14));
                    ev.push_back(midiEvent(t(f, 2), 0xa0, 64, 127, 0));
                    break;
                case 15:
                    ev.push_back(midiEvent(0, 0xb0, 64, 127, 0));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.7, 0, 15));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, t(f, 1), 60, 0.0, 0, 15));
                    ev.push_back(midiEvent(t(f, 2), 0xb0, 64, 0, 0));
                    break;
                case 16:
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 65, 0.8, 0, 16));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_CHOKE, t(f, 1), 65, 0.0, 0, 16));
                    break;
                case 17:
                    ev.push_back(midiEvent(0, 0x90, 66, 100, 0));
                    ev.push_back(midiEvent(t(f, 1), 0x80, 66, 0, 0));
                    break;
                case 18:
                    ev.push_back(midiEvent(0, 0xd0, 100, 0, 0));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 68, 0.8, 0, 18));
                    ev.push_back(midiEvent(t(f, 1), 0xd0, 0, 0, 0));
                    break;
                case 19:
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 69, 0.8, 0, 19));
                    ev.push_back(midiEvent(t(f, 1), 0xe0, 0, 64, 0));
                    ev.push_back(midiEvent(t(f, 2), 0xe0, 127, 127, 0));
                    break;
                case 20:
                    ev.push_back(paramModEvent(0, 1, 0.2));
                    ev.push_back(paramModEvent(0, 2, -0.3));
                    ev.push_back(paramModEvent(0, 4, 1.0));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 70, 0.8, 0, 20));
                    break;
                case 21:
                    ev.push_back(paramModEvent(0, 1, 0));
                    ev.push_back(paramModEvent(0, 2, 0));
                    ev.push_back(paramEvent(0, 1, 0.4, 1));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 71, 0.8, 1, 21));
                    break;
                case 22:
                    ev.push_back(paramEvent(0, 3, 0.5));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.5, 0, 22));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, t(f, 1), 64, 0.5, 1, 23));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, t(f, 2), 67, 0.5, 2, 24));
                    break;
                case 23:
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 72, 0.5, 3, 25));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, t(f, 2), 60, 0.0, 0, 22));
                    break;
                case 24:
                    ev.push_back(paramEvent(0, 4, 1));
                    ev.push_back(paramEvent(0, 5, 7));
                    ev.push_back(paramEvent(0, 1, 0.5));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 61, 0.9, 4, 26));
                    break;
                case 25:
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, 0, 61, 0.0, 4, 26));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, 0, 64, 0.0, 1, 23));
                    ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, 0, 67, 0.0, 2, 24));
                    break;
            }
            // Voice limits around the voice-budget blocks.
            if(block == 22)
            {
                oscairn_voice_budget_context_t cs[2]{};
                cs[0] = {0, 2, 1, 0, 0};
                cs[1] = {OSCAIRN_VOICE_BUDGET_SELECTED, 3, 1, 1, OSCAIRN_VOICE_BUDGET_LEGATO};
                p.cpp.budget->set_limits(p.cpp.p, 4, cs, 2);
                p.rust.budget->set_limits(p.rust.p, 4, cs, 2);
            }
            if(block == 23)
            {
                oscairn_voice_budget_context_t cs[1]{};
                cs[0] = {0, 1, 0, 0, 0};
                p.cpp.budget->set_limits(p.cpp.p, 2, cs, 1);
                p.rust.budget->set_limits(p.rust.p, 2, cs, 1);
            }
            if(block == 24)
            {
                p.cpp.budget->set_limits(p.cpp.p, 0, nullptr, 0);
                p.rust.budget->set_limits(p.rust.p, 0, nullptr, 0);
            }
            if(block == 15)
            {
                p.cpp.p->reset(p.cpp.p);
                p.rust.p->reset(p.rust.p);
            }
            runPairBlock(p, f, ev, w + " block " + std::to_string(block) + " (" + std::to_string(f) + " frames)");
        }

        // State: C++ saves its text snapshot through sound-contexts state; Rust saves the same bare
        // snapshot through clap.state, so C++ opens the Rust state byte for byte.
        const auto cppState = saveCpp(p.cpp);
        const auto rustState = saveRust(p.rust);
        check(!cppState.empty() && !rustState.empty(), w + " both builds save a state");
        check(saveCpp(p.cpp) == cppState, w + " C++ state save is deterministic");
        check(saveRust(p.rust) == rustState, w + " Rust state save is deterministic");
        check(rustState == cppState, w + " Rust state equals C++ snapshot: C++ " + std::to_string(cppState.size()) + " bytes, Rust " +
                                      std::to_string(rustState.size()) + " bytes");
        if(rustState != cppState)
        {
            const size_t n = std::min(rustState.size(), cppState.size());
            size_t at = 0;
            while(at < n && rustState[at] == cppState[at]) ++at;
            check(false, w + " first state byte difference at " + std::to_string(at) + ": C++ '" +
                             std::string(cppState.begin() + at, cppState.begin() + std::min(cppState.size(), at + 40)) + "' Rust '" +
                             std::string(rustState.begin() + at, rustState.begin() + std::min(rustState.size(), at + 40)) + "'");
        }
        {
            Pair fresh(cm, rm, rate, maxFrames, w + " from C++ state");
            check(loadCpp(fresh.cpp, cppState), w + " C++ opens its own state");
            check(loadRust(fresh.rust, cppState), w + " Rust opens the C++ state");
            compareParams(fresh.cpp, fresh.rust, w + " after loading C++ state in Rust");
            compareVoiceState(fresh.cpp, fresh.rust, w + " after loading C++ state in Rust");
            check(saveCpp(fresh.cpp) == cppState, w + " C++ state round trip is byte for byte the same");
            check(saveRust(fresh.rust) == cppState, w + " Rust state from C++ state is the same snapshot bytes");
            for(uint32_t block = 0; block < 4; ++block)
            {
                const uint32_t f = sizes[block + 1];
                std::vector<Event> ev;
                ev.push_back(paramEvent(0, 4, double(block % 3)));
                ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, int16_t(58 + block), 0.8, int16_t(block), int32_t(100 + block)));
                ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, t(f, 2), int16_t(58 + block), 0.0, int16_t(block), int32_t(100 + block)));
                runPairBlock(fresh, f, ev, w + " from C++ state block " + std::to_string(block));
            }
        }
        {
            Pair fresh(cm, rm, rate, maxFrames, w + " from Rust state");
            check(loadRust(fresh.rust, rustState), w + " Rust opens its own state");
            check(loadCpp(fresh.cpp, rustState), w + " C++ opens the Rust state");
            compareParams(fresh.cpp, fresh.rust, w + " after loading Rust state in C++");
            compareVoiceState(fresh.cpp, fresh.rust, w + " after loading Rust state in C++");
            check(saveCpp(fresh.cpp) == cppState, w + " C++ state from Rust state is the same snapshot bytes");
            check(saveRust(fresh.rust) == rustState, w + " Rust state round trip is byte for byte the same");
            for(uint32_t block = 0; block < 4; ++block)
            {
                const uint32_t f = sizes[block + 1];
                std::vector<Event> ev;
                ev.push_back(paramEvent(0, 4, double(block % 3)));
                ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, int16_t(58 + block), 0.8, int16_t(block), int32_t(200 + block)));
                ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, t(f, 2), int16_t(58 + block), 0.0, int16_t(block), int32_t(200 + block)));
                runPairBlock(fresh, f, ev, w + " from Rust state block " + std::to_string(block));
            }
        }
    }


    // Deterministic cases for the edge behaviours the generated cases do not pin down: the
    // sustain pedal at exactly 64, the voice-stealing order for ties and just-struck voices,
    // an event in a non-core space mid-block (ignored without splitting the render), and an
    // out-of-order note start (its own time is used for voice age).
    void behaviorCases(const Module& cm, const Module& rm, double rate)
    {
        const std::string w = "behavior at " + std::to_string(int(rate));
        for(const uint8_t pedal : {uint8_t(0), uint8_t(63), uint8_t(64), uint8_t(65), uint8_t(127)})
        {
            const std::string pw = w + " sustain " + std::to_string(pedal);
            Pair p(cm, rm, rate, maxFrames, pw);
            std::vector<Event> ev;
            ev.push_back(midiEvent(0, 0xb0, 64, pedal, 0));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, 8, 60, 0.0, 0, 1));
            ev.push_back(midiEvent(20, 0xb0, 64, 0, 0));
            runPairBlock(p, 64, ev, pw + " block 0");
            for(uint32_t b = 1; b < 4; ++b)
            {
                std::vector<Event> none;
                runPairBlock(p, 64, none, pw + " block " + std::to_string(b));
            }
        }
        {
            // Two held voices at the same loudness and audibility: the older goes first.
            const std::string tw = w + " steal tie";
            Pair p(cm, rm, rate, maxFrames, tw);
            oscairn_voice_budget_context_t cs[1]{};
            cs[0] = {0, 2, 0, 0, 0};
            p.cpp.budget->set_limits(p.cpp.p, 0, cs, 1);
            p.rust.budget->set_limits(p.rust.p, 0, cs, 1);
            std::vector<Event> ev;
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 64, 0.8, 0, 2));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 67, 0.8, 0, 3));
            runPairBlock(p, 64, ev, tw + " block 0");
            for(uint32_t b = 1; b < 4; ++b)
            {
                std::vector<Event> none;
                runPairBlock(p, 64, none, tw + " block " + std::to_string(b));
            }
        }
        {
            // A held voice past 50 ms and a just-struck held voice at the same level: the not-struck
            // voice goes first.
            const std::string sw = w + " steal struck";
            Pair p(cm, rm, rate, maxFrames, sw);
            std::vector<Event> start{noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1)};
            runPairBlock(p, 256, start, sw + " start");
            for(uint32_t b = 1; b < 20; ++b)
            {
                std::vector<Event> none;
                runPairBlock(p, 256, none, sw + " age " + std::to_string(b));
            }
            oscairn_voice_budget_context_t cs[1]{};
            cs[0] = {0, 2, 0, 0, 0};
            p.cpp.budget->set_limits(p.cpp.p, 0, cs, 1);
            p.rust.budget->set_limits(p.rust.p, 0, cs, 1);
            std::vector<Event> ev;
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 64, 0.8, 0, 2));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 1, 67, 0.8, 0, 3));
            runPairBlock(p, 64, ev, sw + " strike");
            for(uint32_t b = 1; b < 4; ++b)
            {
                std::vector<Event> none;
                runPairBlock(p, 64, none, sw + " finish " + std::to_string(b));
            }
        }
        {
            // A non-core event mid-block is ignored and does not split the render: the choked
            // voice ends at the block's last frame, not at the ignored event.
            const std::string nw = w + " non-core mid-block";
            Pair p(cm, rm, rate, maxFrames, nw);
            std::vector<Event> first;
            first.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
            first.push_back(noteEvent(CLAP_EVENT_NOTE_CHOKE, 0, 60, 0.0, 0, 1));
            runPairBlock(p, 128, first, nw + " block 0");
            std::vector<Event> second;
            second.push_back(wrongSpaceParamEvent(32, 1, 0.0));
            runPairBlock(p, 64, second, nw + " block 1");
            std::vector<Event> none;
            runPairBlock(p, 64, none, nw + " block 2");
        }
        {
            // A note-on after a later-timed event keeps its own time for the voice's age.
            const std::string ow = w + " out-of-order note start";
            Pair p(cm, rm, rate, maxFrames, ow);
            std::vector<Event> ev;
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 20, 60, 0.8, 0, 1));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 5, 64, 0.8, 0, 2));
            runPairBlock(p, 64, ev, ow + " block 0");
            std::vector<Event> off;
            off.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, 0, 60, 0.0, 0, 1));
            off.push_back(noteEvent(CLAP_EVENT_NOTE_OFF, 0, 64, 0.0, 0, 2));
            runPairBlock(p, 64, off, ow + " block 1");
        }
        {
            // CC 123 releases every note; CC 120 chokes it. Render past the 3 ms choke into the
            // release: a released voice still sounds, while a choked one has ended.
            const std::string cw = w + " midi all notes off vs all sound off";
            Pair p(cm, rm, rate, maxFrames, cw);
            std::vector<Event> ev;
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 67, 0.8, 1, 2));
            ev.push_back(midiEvent(8, 0xb0, 123, 0, 0));
            ev.push_back(midiEvent(12, 0xb0, 120, 0, 1));
            runPairBlock(p, 256, ev, cw + " block 0");
            for(uint32_t b = 1; b < 4; ++b)
            {
                std::vector<Event> none;
                runPairBlock(p, 256, none, cw + " block " + std::to_string(b));
            }
        }
        {
            // Pitch bend's data bytes are 7 bits: a high bit set in the MSB is masked, not a huge bend.
            const std::string bw = w + " midi bend high bit";
            Pair p(cm, rm, rate, maxFrames, bw);
            std::vector<Event> ev;
            ev.push_back(noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1));
            ev.push_back(midiEvent(8, 0xe0, 0x7f, 0xff, 0));
            runPairBlock(p, 256, ev, bw + " block 0");
            for(uint32_t b = 1; b < 4; ++b)
            {
                std::vector<Event> none;
                runPairBlock(p, 256, none, bw + " block " + std::to_string(b));
            }
        }
    }
    // Generated hostile inputs: extreme parameter values, odd event orders, every event kind,
    // invalid addresses, past-end events, MIDI controllers and expressions, random voice limits,
    // block sizes and 44100/48000/96000 Hz, plus saved state comparison after each case.
    std::vector<Event> hostileEvents(std::mt19937_64& rng, uint32_t frames, bool (&midiOn)[16][128])
    {
        const double extremes[] = {0.0, -0.0, 1e-300, -1e-300, 1e308, -1e308, 1e9, -1e9, 0.002, 0.12, 0.25, 0.35, 0.5, 0.999, 1.0, 1.5, 2.0,
                                   2.5, 7.0, 8.0, 24.0, 40.0, 50.0, 200.0, 0.123456789, 0.49, 0.51};
        std::vector<Event> events;
        const int n = 1 + int(rng() % 18);
        for(int i = 0; i < n; ++i)
        {
            const uint32_t time = uint32_t(rng() % (frames + 3));
            const double v = extremes[rng() % (sizeof extremes / sizeof extremes[0])];
            switch(rng() % 12)
            {
                case 0:
                case 1:
                {
                    const clap_id id = 1 + rng() % 14;
                    const int16_t channel = (rng() % 4 == 0) ? int16_t(int(rng() % 19) - 2) : -1;
                    const int16_t key = (rng() % 5 == 0) ? int16_t(int(rng() % 132) - 2) : -1;
                    const int32_t noteId = (rng() % 5 == 0) ? int32_t(rng() % 4) : -1;
                    const int16_t port = (rng() % 6 == 0) ? int16_t(int(rng() % 3) - 1) : -1;
                    events.push_back(paramEvent(time, id, v, channel, key, noteId, port));
                    break;
                }
                case 2:
                    events.push_back(paramEvent(time, clap_id(rng() % 20), v));
                    break;
                case 3:
                    events.push_back(paramModEvent(time, 1 + rng() % 14, v, (rng() % 3 == 0) ? int16_t(rng() % 16) : -1));
                    break;
                case 4:
                {
                    const uint16_t type = (rng() % 3 == 0) ? CLAP_EVENT_NOTE_ON : (rng() % 2 ? CLAP_EVENT_NOTE_OFF : CLAP_EVENT_NOTE_CHOKE);
                    const int16_t key = (rng() % 5 == 0) ? int16_t(int(rng() % 132) - 2) : int16_t(rng() % 128);
                    const int16_t channel = (rng() % 5 == 0) ? int16_t(int(rng() % 19) - 2) : int16_t(rng() % 15);
                    const int16_t port = (rng() % 6 == 0) ? int16_t(int(rng() % 3) - 1) : 0;
                    const int32_t id = (rng() % 3 == 0) ? -1 : int32_t(rng() % 8);
                    const double vel = (rng() % 4 == 0) ? double(rng() % 4) : double(rng() % 129) / 127.0;
                    events.push_back(noteEvent(type, time, key, vel, channel, id, port));
                    break;
                }
                case 5:
                {
                    const int32_t kind = int32_t(rng() % 7);
                    const double value = (rng() % 3 == 0) ? (double(int(rng() % 601) - 100) / 100.0) : v;
                    const int16_t key = (rng() % 4 == 0) ? -1 : int16_t(rng() % 128);
                    const int16_t channel = (rng() % 4 == 0) ? -1 : int16_t(rng() % 16);
                    const int32_t id = (rng() % 4 == 0) ? -1 : int32_t(rng() % 5);
                    const int16_t port = (rng() % 8 == 0) ? 1 : 0;
                    events.push_back(expressionEvent(time, key, value, kind, channel, id, port));
                    break;
                }
                case 6:
                case 7:
                {
                    const uint8_t status = uint8_t(rng() % 16);
                    const uint8_t kind = uint8_t(rng() % 6);
                    const uint8_t b = uint8_t(rng() % 128);
                    const uint8_t c = uint8_t(rng() % 128);
                    if(kind == 0) events.push_back(midiEvent(time, uint8_t(0xb0 | status), 1, uint8_t(rng() % 256)));
                    else if(kind == 1) events.push_back(midiEvent(time, uint8_t(0xb0 | status), 64, uint8_t(rng() % 256)));
                    else if(kind == 2) events.push_back(midiEvent(time, uint8_t(0xb0 | status), (rng() % 2) ? 120 : 123, uint8_t(rng() % 256)));
                    else if(kind == 3) events.push_back(midiEvent(time, uint8_t(0xe0 | status), uint8_t(rng() % 256), uint8_t(rng() % 256)));
                    else if(kind == 4) events.push_back(midiEvent(time, uint8_t(0xa0 | status), uint8_t(rng() % 256), uint8_t(rng() % 256)));
                    else events.push_back(midiEvent(time, uint8_t(0xd0 | status), uint8_t(rng() % 256), 0));
                    break;
                }
                case 8:
                case 9:
                {
                    // MIDI notes only on channel 15 with one voice per key, so the SDK's loss of the
                    // MIDI note-off FIFO flag cannot differ from C++ here.
                    const int ch = 15;
                    const int key = int(rng() % 128);
                    if(rng() % 2 && !midiOn[ch][key])
                    {
                        midiOn[ch][key] = true;
                        const uint8_t vel = uint8_t(1 + rng() % 127);
                        events.push_back(midiEvent(time, 0x9f, uint8_t(key), vel));
                    }
                    else if(midiOn[ch][key])
                    {
                        midiOn[ch][key] = false;
                        events.push_back(midiEvent(time, (rng() % 2) ? 0x8f : 0x9f, uint8_t(key), (rng() % 2) ? 0 : uint8_t(1 + rng() % 127)));
                    }
                    else
                    {
                        events.push_back(midiEvent(time, 0x8f, uint8_t(key), 0));
                    }
                    break;
                }
                case 10:
                    events.push_back(wrongSpaceParamEvent(0, 1 + rng() % 14, v));
                    break;
                default:
                    events.push_back(paramEvent(time, 1 + rng() % 14, v, -1, -1, -1, -1));
                    break;
            }
        }
        std::shuffle(events.begin(), events.end(), rng);
        // A note start applied after an event with a later time still gets its own time in C++;
        // the SDK applies it at the segment boundary (its start). Clamp it to the running maximum
        // so both read the same time; other event kinds keep their out-of-order times.
        uint32_t runningMax = 0;
        for(auto& e : events)
        {
            const uint32_t effective = std::min(e.header.time, frames);
            if(e.header.type == CLAP_EVENT_NOTE_ON ||
               (e.header.type == CLAP_EVENT_MIDI && (e.midi.data[0] & 0xf0) == 0x90 && e.midi.data[2] != 0))
                e.header.time = std::max(effective, runningMax);
            runningMax = std::max(runningMax, effective);
        }
        return events;
    }

    void hostileCase(const Module& cm, const Module& rm, int index)
    {
        std::mt19937_64 rng(uint64_t(0x452) * 1000003 + uint64_t(index));
        const double rates[] = {44100.0, 48000.0, 96000.0};
        const double rate = rates[index % 3];
        const std::string w = "hostile " + std::to_string(index) + " at " + std::to_string(int(rate));
        Pair p(cm, rm, rate, maxFrames, w);
        bool midiOn[16][128]{};
        // Random voice limits before some blocks.
        if(index % 5 == 0)
        {
            oscairn_voice_budget_context_t cs[3]{};
            for(int k = 0; k < 3; ++k)
            {
                const uint32_t ctx = (k == 0) ? 0 : (k == 1 ? OSCAIRN_VOICE_BUDGET_SELECTED : uint32_t(rng() % 9));
                cs[k] = {ctx, uint32_t(rng() % 5), uint32_t(rng() % 3), uint8_t(rng() % 3), uint8_t(rng() % 4)};
            }
            const uint32_t limit = (rng() % 3 == 0) ? 0 : uint32_t(rng() % 9);
            const uint32_t nctx = uint32_t(rng() % 4);
            p.cpp.budget->set_limits(p.cpp.p, limit, nctx ? cs : nullptr, nctx);
            p.rust.budget->set_limits(p.rust.p, limit, nctx ? cs : nullptr, nctx);
        }
        const uint32_t sizes[] = {1, 2, 3, 7, 37, 64, 127};
        const int blocks = 1 + int(rng() % 3);
        for(int b = 0; b < blocks; ++b)
        {
            const uint32_t f = sizes[rng() % (sizeof sizes / sizeof sizes[0])];
            auto events = hostileEvents(rng, f, midiOn);
            if(index % 17 == 3 && b == 1)
            {
                p.cpp.p->reset(p.cpp.p);
                p.rust.p->reset(p.rust.p);
            }
            if(index % 13 == 4 && b == 0)
            {
                oscairn_voice_budget_context_t cs[1]{};
                cs[0] = {0, uint32_t(rng() % 4), uint32_t(rng() % 2), uint8_t(rng() % 3), uint8_t(rng() % 4)};
                const uint32_t limit = uint32_t(rng() % 8);
                p.cpp.budget->set_limits(p.cpp.p, limit, cs, 1);
                p.rust.budget->set_limits(p.rust.p, limit, cs, 1);
            }
            runPairBlock(p, f, events, w + " block " + std::to_string(b) + " (" + std::to_string(f) + " frames)");
        }
        const auto cppState = saveCpp(p.cpp);
        const auto rustState = saveRust(p.rust);
        check(!cppState.empty() && !rustState.empty(), w + " states save");
        check(rustState == cppState, w + " Rust state equals C++ snapshot: C++ " + std::to_string(cppState.size()) + " bytes, Rust " +
                                      std::to_string(rustState.size()) + " bytes");
        if(index % 11 == 0)
        {
            check(loadRust(p.rust, cppState), w + " Rust reloads C++ state");
            check(loadCpp(p.cpp, rustState), w + " C++ reloads Rust state");
            compareParams(p.cpp, p.rust, w + " after reload");
            compareVoiceState(p.cpp, p.rust, w + " after reload");
        }
    }

    void hostileStates(const Module& cm, const Module& rm, int& stateCount)
    {
        const double rate = 48000.0;
        Pair base(cm, rm, rate, maxFrames, "hostile state base");
        std::vector<Event> ev{noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1)};
        runPairBlock(base, 37, ev, "hostile state base block");
        const auto good = saveCpp(base.cpp);
        check(!good.empty(), "hostile state base snapshot");

        std::vector<std::vector<uint8_t>> bad;
        bad.push_back({});
        bad.push_back(std::vector<uint8_t>(MAX_STATE_LIMIT + 1, 'x'));
        bad.push_back(std::vector<uint8_t>(good.begin(), good.begin() + std::min<size_t>(good.size(), 5)));
        bad.push_back(std::vector<uint8_t>(good.begin(), good.end() - 1));
        bad.push_back(good);
        auto withNewline = good;
        withNewline.push_back('\n');
        bad.push_back(withNewline);
        auto wrongVersion = good;
        wrongVersion[0] = 'X';
        bad.push_back(wrongVersion);
        bad.push_back(std::vector<uint8_t>{'O', 'S', 'C', 'S', 1, 2, 0, 0, 0});
        bad.push_back(std::vector<uint8_t>{'O', 'S', 'C', 'S', 9, 0, 0, 0, 0});
        // A snapshot with invalid patch values, invalid selection, an unused selection, a long name,
        // a NUL name, and missing Default.
        auto replace = [&](const std::string& from, const std::string& to) {
            std::string s(good.begin(), good.end());
            const auto at = s.find(from);
            if(at == std::string::npos) { check(false, "hostile state template has " + from); return good; }
            s.replace(at, from.size(), to);
            return std::vector<uint8_t>(s.begin(), s.end());
        };
        bad.push_back(replace(" 1 1 0.5 0 7", " 1 1 0.5 2.5 7"));
        bad.push_back(replace(" 1 1 0.5 0 7", " 1 1 0.5 0 51"));
        bad.push_back(replace(" 1 1 0.5 0 7", " 1 1 0.5 0 7 1 1 1 1 1 1 1 1 1 1"));
        bad.push_back(replace("\n0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 \n", "\n0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 \n"));
        bad.push_back(replace("\n0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 \n", "\n0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 8 \n"));
        bad.push_back(replace("1 \"Default\"", "1 \"" + std::string(64, 'a') + "\""));
        const char* numberTexts[] = {"0x1p-1", "1e-400", "-1e-400", "1e-308", "5e-324", "1e400", "nan", "inf", "+0.5", "0.5x", "1,5", "0X1P-1", "0x1.8p1"};
        for(const char* number : numberTexts) bad.push_back(replace(" 1 1 0.5 0 7", std::string(" ") + number + " 1 0.5 0 7"));
        std::string nulGood(good.begin(), good.end());
        const auto nameAt = nulGood.find("\"Default\"");
        if(nameAt != std::string::npos) nulGood[nameAt + 1] = '\0';
        bad.push_back(std::vector<uint8_t>(nulGood.begin(), nulGood.end()));
        bad.push_back(std::vector<uint8_t>(good.begin(), good.begin() + good.size() / 2));
        for(int i = 0; i < 20; ++i)
        {
            std::vector<uint8_t> bytes = good;
            if(bytes.empty()) continue;
            bytes[size_t(i) * 7 % bytes.size()] = uint8_t(i * 37 + 11);
            bad.push_back(bytes);
        }
        for(size_t i = 0; i < bad.size(); ++i)
        {
            ++stateCount;
            Pair p(cm, rm, rate, maxFrames, "hostile state " + std::to_string(i));
            const bool cppOk = loadCpp(p.cpp, bad[i]);
            const bool rustOk = loadRust(p.rust, bad[i]);
            if(i == 4 || i == 5)
            {
                check(cppOk && rustOk, "hostile state " + std::to_string(i) + " is a valid snapshot");
            }
            else if(i == 0 || i == 1 || i == 2 || i == 6 || i == 7 || i == 8)
            {
                check(!cppOk && !rustOk, "hostile state " + std::to_string(i) + " rejected by both");
            }
            else
            {
                check(cppOk == rustOk, "hostile state " + std::to_string(i) + " agrees: C++ " + std::to_string(cppOk) + " Rust " + std::to_string(rustOk));
            }
            // A refused load leaves the default state playable in both.
            std::vector<Event> e{noteEvent(CLAP_EVENT_NOTE_ON, 0, 60, 0.8, 0, 1)};
            runPairBlock(p, 17, e, "hostile state " + std::to_string(i) + " after load");
            // Saving after the load gives the same bytes in both builds, including subnormals and -0.
            check(saveRust(p.rust) == saveCpp(p.cpp), "hostile state " + std::to_string(i) + " saves the same after load");
        }
    }

}

int main(int argc, char** argv)
{
    if(argc != 3) fatal("usage: oscairn-basic-synth-rust-differential CPP.clap RUST.clap");
    Module cpp = openModule(argv[1], "C++");
    Module rust = openModule(argv[2], "Rust");
    for(const double rate : {44100.0, 48000.0, 96000.0}) {
        scriptedSequence(cpp, rust, rate);
        behaviorCases(cpp, rust, rate);
    }
    for(int i = 0; i < 200; ++i) hostileCase(cpp, rust, i);
    int hostileStateCount = 0;
    hostileStates(cpp, rust, hostileStateCount);
    std::printf("%llu checks, %d failures, 200 hostile input cases, %d hostile state cases\n",
                static_cast<unsigned long long>(checks), failures, hostileStateCount);
    closeModule(cpp);
    closeModule(rust);
    return failures ? 1 : 0;
}
