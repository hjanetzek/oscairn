// SPDX-License-Identifier: AGPL-3.0-or-later
// Differential proof for the Rust port of plugins/midi-effects/midi_effect.cpp.
//
// Loads the C++ CLAP modules and the Rust cdylibs, drives both through the same CLAP calls and scripted/hostile
// inputs, and compares every observable output at full precision: descriptor and parameter metadata, value texts,
// every output event byte, audio buffer bits, saved state bytes and the state value after loads.
#include <clap/clap.h>
#include <dlfcn.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <string>
#include <vector>

namespace {

int checks = 0;
int failures = 0;
constexpr int maxPrinted = 80;

void check(bool ok, const std::string& what)
{
    ++checks;
    if(!ok)
    {
        if(failures < maxPrinted) std::printf("FAIL: %s\n", what.c_str());
        ++failures;
    }
}

std::string fmt(const char* f, ...)
{
    char buf[512];
    va_list args;
    va_start(args, f);
    std::vsnprintf(buf, sizeof(buf), f, args);
    va_end(args);
    return buf;
}

std::string hex(const uint8_t* p, size_t n)
{
    std::string s;
    char b[4];
    for(size_t i = 0; i < n; ++i)
    {
        std::snprintf(b, sizeof(b), "%02x", p[i]);
        s += b;
    }
    return s;
}

struct LoadedModule
{
    void* handle = nullptr;
    const clap_plugin_entry_t* entry = nullptr;
    bool initOk = false;

    bool open(const std::string& path)
    {
        handle = ::dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
        if(!handle)
        {
            std::printf("dlopen(%s): %s\n", path.c_str(), ::dlerror());
            return false;
        }
        entry = static_cast<const clap_plugin_entry_t*>(::dlsym(handle, "clap_entry"));
        if(!entry)
        {
            std::printf("dlsym(%s, clap_entry): %s\n", path.c_str(), ::dlerror());
            return false;
        }
        initOk = entry->init(path.c_str());
        return true;
    }
    ~LoadedModule()
    {
        if(entry) entry->deinit();
        if(handle) ::dlclose(handle);
    }
    LoadedModule() = default;
    LoadedModule(const LoadedModule&) = delete;
    LoadedModule& operator=(const LoadedModule&) = delete;
    LoadedModule(LoadedModule&& o) noexcept : handle(o.handle), entry(o.entry), initOk(o.initOk)
    {
        o.handle = nullptr;
        o.entry = nullptr;
    }
    const clap_plugin_factory_t* factory() const
    {
        if(!entry) return nullptr;
        return static_cast<const clap_plugin_factory_t*>(entry->get_factory(CLAP_PLUGIN_FACTORY_ID));
    }
};

const clap_host_t HOST = {CLAP_VERSION, nullptr, "differential", "test", "", "1", nullptr, nullptr, nullptr, nullptr};

struct Instance
{
    const clap_plugin_t* p = nullptr;
    ~Instance() { reset(); }
    Instance() = default;
    Instance(const Instance&) = delete;
    Instance& operator=(const Instance&) = delete;
    Instance(Instance&& o) noexcept : p(o.p) { o.p = nullptr; }
    Instance& operator=(Instance&& o) noexcept
    {
        if(this != &o)
        {
            reset();
            p = o.p;
            o.p = nullptr;
        }
        return *this;
    }
    void reset()
    {
        if(p)
        {
            if(p->stop_processing) p->stop_processing(p);
            if(p->deactivate) p->deactivate(p);
            p->destroy(p);
            p = nullptr;
        }
    }
};

const clap_plugin_t* createPlugin(const LoadedModule& m, const char* id)
{
    const auto* f = m.factory();
    if(!f) return nullptr;
    return f->create_plugin(f, &HOST, id);
}

struct PluginPair
{
    Instance cpp;
    Instance rust;
    bool valid() const { return cpp.p && rust.p; }
};

bool createPair(const LoadedModule& cppMod, const LoadedModule& rustMod, const char* id, PluginPair& out)
{
    out.cpp.p = createPlugin(cppMod, id);
    out.rust.p = createPlugin(rustMod, id);
    check(out.cpp.p != nullptr, fmt("create %s in C++", id));
    check(out.rust.p != nullptr, fmt("create %s in Rust", id));
    if(!out.cpp.p || !out.rust.p) return false;
    bool a = out.cpp.p->init(out.cpp.p);
    bool b = out.rust.p->init(out.rust.p);
    check(a == b && a, fmt("%s init returns %d vs %d", id, a, b));
    return a == b;
}

template<typename T>
const T* ext(const clap_plugin_t* p, const char* id)
{
    if(!p || !p->get_extension) return nullptr;
    return static_cast<const T*>(p->get_extension(p, id));
}

bool sameString(const char* a, const char* b)
{
    if(!a || !b) return a == b;
    return std::strcmp(a, b) == 0;
}

bool sameBits(double a, double b)
{
    uint64_t x = 0, y = 0;
    std::memcpy(&x, &a, sizeof(x));
    std::memcpy(&y, &b, sizeof(y));
    return x == y;
}

std::string dstr(const char* s) { return s ? s : "(null)"; }

void compareDescriptor(const clap_plugin_descriptor_t* a, const clap_plugin_descriptor_t* b, const std::string& ctx)
{
    if(!a || !b)
    {
        check(a == b, ctx + ": descriptor nullness");
        return;
    }
    check(a->clap_version.major == b->clap_version.major && a->clap_version.minor == b->clap_version.minor &&
              a->clap_version.revision == b->clap_version.revision,
          ctx + ": clap_version");
    check(sameString(a->id, b->id), ctx + ": descriptor id " + dstr(a->id) + " vs " + dstr(b->id));
    check(sameString(a->name, b->name), ctx + ": descriptor name " + dstr(a->name) + " vs " + dstr(b->name));
    check(sameString(a->vendor, b->vendor), ctx + ": descriptor vendor");
    check(sameString(a->url, b->url), ctx + ": descriptor url");
    check(sameString(a->manual_url, b->manual_url), ctx + ": descriptor manual_url");
    check(sameString(a->support_url, b->support_url), ctx + ": descriptor support_url");
    check(sameString(a->version, b->version), ctx + ": descriptor version");
    check(sameString(a->description, b->description), ctx + ": descriptor description");
    bool featuresOk = true;
    std::string af, bf;
    for(size_t i = 0;; ++i)
    {
        const char* x = a->features ? a->features[i] : nullptr;
        const char* y = b->features ? b->features[i] : nullptr;
        if(!x || !y)
        {
            if(x != y) featuresOk = false;
            break;
        }
        if(i < 32)
        {
            if(!af.empty()) af += ",";
            if(!bf.empty()) bf += ",";
            af += x;
            bf += y;
        }
        if(std::strcmp(x, y) != 0) featuresOk = false;
        if(i >= 64) { featuresOk = false; break; }
    }
    check(featuresOk, ctx + ": descriptor features [" + af + "] vs [" + bf + "]");
}

void compareMetadata(const PluginPair& pair, const LoadedModule& cppMod, const LoadedModule& rustMod, const std::string& ctx)
{
    const auto* fc = cppMod.factory();
    const auto* fr = rustMod.factory();
    check(fc && fr, ctx + ": factory present");
    if(!fc || !fr) return;
    check(fc->get_plugin_count(fc) == fr->get_plugin_count(fr), ctx + ": factory plugin count");
    compareDescriptor(fc->get_plugin_descriptor(fc, 0), fr->get_plugin_descriptor(fr, 0), ctx + " factory descriptor 0");
    check(fc->get_plugin_descriptor(fc, 1) == nullptr && fr->get_plugin_descriptor(fr, 1) == nullptr, ctx + ": factory descriptor 1 null");
    check(fc->get_plugin_descriptor(fc, 99) == nullptr && fr->get_plugin_descriptor(fr, 99) == nullptr, ctx + ": factory descriptor 99 null");
    check(fc->create_plugin(fc, &HOST, "org.oscairn.not-this-plugin") == nullptr &&
              fr->create_plugin(fr, &HOST, "org.oscairn.not-this-plugin") == nullptr,
          ctx + ": wrong plugin id rejected");
    check(fc->create_plugin(fc, &HOST, "") == nullptr && fr->create_plugin(fr, &HOST, "") == nullptr,
          ctx + ": empty plugin id rejected");
    compareDescriptor(pair.cpp.p->desc, pair.rust.p->desc, ctx + " plugin desc");
    compareDescriptor(pair.cpp.p->desc, fc->get_plugin_descriptor(fc, 0), ctx + " plugin desc vs factory C++");
    compareDescriptor(pair.rust.p->desc, fr->get_plugin_descriptor(fr, 0), ctx + " plugin desc vs factory Rust");

    check(pair.cpp.p->get_extension(pair.cpp.p, "oscairn.unknown") == nullptr &&
              pair.rust.p->get_extension(pair.rust.p, "oscairn.unknown") == nullptr,
          ctx + ": unknown extension null");

    const auto* ac = ext<clap_plugin_audio_ports_t>(pair.cpp.p, CLAP_EXT_AUDIO_PORTS);
    const auto* ar = ext<clap_plugin_audio_ports_t>(pair.rust.p, CLAP_EXT_AUDIO_PORTS);
    check(ac && ar, ctx + ": audio ports extension");
    if(ac && ar)
    {
        for(bool input : {true, false})
        {
            check(ac->count(pair.cpp.p, input) == ar->count(pair.rust.p, input), ctx + ": audio ports count");
            check(ac->count(pair.cpp.p, input) == 0, ctx + ": audio ports count zero");
            clap_audio_port_info_t ia{}, ib{};
            std::memset(&ia, 0xa5, sizeof(ia));
            std::memset(&ib, 0xa5, sizeof(ib));
            bool oa = ac->get(pair.cpp.p, 0, input, &ia);
            bool ob = ar->get(pair.rust.p, 0, input, &ib);
            check(oa == ob && !oa, ctx + ": audio ports get false");
            check(std::memcmp(&ia, &ib, sizeof(ia)) == 0, ctx + ": audio ports get leaves info unchanged");
        }
    }

    const auto* nc = ext<clap_plugin_note_ports_t>(pair.cpp.p, CLAP_EXT_NOTE_PORTS);
    const auto* nr = ext<clap_plugin_note_ports_t>(pair.rust.p, CLAP_EXT_NOTE_PORTS);
    check(nc && nr, ctx + ": note ports extension");
    if(nc && nr)
    {
        for(bool input : {true, false})
        {
            check(nc->count(pair.cpp.p, input) == nr->count(pair.rust.p, input), ctx + ": note ports count");
            check(nc->count(pair.cpp.p, input) == 1, ctx + ": note ports count one");
            clap_note_port_info_t ia{}, ib{};
            std::memset(&ia, 0xa5, sizeof(ia));
            std::memset(&ib, 0xa5, sizeof(ib));
            bool oa = nc->get(pair.cpp.p, 0, input, &ia);
            bool ob = nr->get(pair.rust.p, 0, input, &ib);
            check(oa == ob && oa, ctx + ": note ports get");
            check(ia.id == ib.id, ctx + ": note port id");
            check(ia.supported_dialects == ib.supported_dialects, ctx + ": note port dialects");
            check(ia.preferred_dialect == ib.preferred_dialect, ctx + ": note port preferred dialect");
            check(std::memcmp(ia.name, ib.name, sizeof(ia.name)) == 0, ctx + ": note port name bytes");
            std::memset(&ia, 0xa5, sizeof(ia));
            std::memset(&ib, 0xa5, sizeof(ib));
            oa = nc->get(pair.cpp.p, 1, input, &ia);
            ob = nr->get(pair.rust.p, 1, input, &ib);
            check(oa == ob && !oa, ctx + ": note ports get index 1 false");
            check(std::memcmp(&ia, &ib, sizeof(ia)) == 0, ctx + ": note ports get index 1 leaves info");
        }
    }

    const auto* pc = ext<clap_plugin_params_t>(pair.cpp.p, CLAP_EXT_PARAMS);
    const auto* pr = ext<clap_plugin_params_t>(pair.rust.p, CLAP_EXT_PARAMS);
    check(pc && pr, ctx + ": params extension");
    if(!pc || !pr) return;
    check(pc->count(pair.cpp.p) == pr->count(pair.rust.p), ctx + ": params count");
    check(pc->count(pair.cpp.p) == 1, ctx + ": params count one");
    for(uint32_t index : {0u, 1u, 99u})
    {
        clap_param_info_t ia{}, ib{};
        std::memset(&ia, 0xa5, sizeof(ia));
        std::memset(&ib, 0xa5, sizeof(ib));
        bool oa = pc->get_info(pair.cpp.p, index, &ia);
        bool ob = pr->get_info(pair.rust.p, index, &ib);
        check(oa == ob, fmt("%s: params get_info(%u) return %d vs %d", ctx.c_str(), index, oa, ob));
        if(oa && ob)
        {
            check(ia.id == ib.id, ctx + ": param id");
            check(ia.flags == ib.flags, ctx + ": param flags");
            check(ia.cookie == ib.cookie, ctx + ": param cookie");
            check(std::memcmp(ia.name, ib.name, sizeof(ia.name)) == 0, ctx + ": param name bytes");
            check(std::memcmp(ia.module, ib.module, sizeof(ia.module)) == 0, ctx + ": param module bytes");
            check(sameBits(ia.min_value, ib.min_value), ctx + ": param min bits");
            check(sameBits(ia.max_value, ib.max_value), ctx + ": param max bits");
            check(sameBits(ia.default_value, ib.default_value), ctx + ": param default bits");
        }
        else
        {
            check(std::memcmp(&ia, &ib, sizeof(ia)) == 0, ctx + ": failed get_info leaves info equal");
        }
    }
    for(clap_id pid : {0u, 1u, 2u, 0xffffffffu})
    {
        double va = 123.0, vb = 123.0;
        bool oa = pc->get_value(pair.cpp.p, pid, &va);
        bool ob = pr->get_value(pair.rust.p, pid, &vb);
        check(oa == ob, fmt("%s: params get_value(%u) return", ctx.c_str(), pid));
        check(sameBits(va, vb), fmt("%s: params get_value(%u) value bits", ctx.c_str(), pid));
    }
    check((pc->text_to_value == nullptr) == (pr->text_to_value == nullptr), ctx + ": params text_to_value nullness");

    const double values[] = {-1e300, -1e9, -48.6, -48.0, -5.0, -0.5, -0.0, 0.0, 5.0, 12.34, 48.0, 48.6,
                             250.0, 2000.4, 1e9, 1e300, std::numeric_limits<double>::quiet_NaN(),
                             std::numeric_limits<double>::infinity(), -std::numeric_limits<double>::infinity()};
    for(clap_id pid : {0u, 1u, 2u})
    {
        for(double v : values)
        {
            for(uint32_t cap : {0u, 1u, 2u, 3u, 4u, 8u, 64u})
            {
                char ba[64], bb[64];
                std::memset(ba, 0x7f, sizeof(ba));
                std::memset(bb, 0x7f, sizeof(bb));
                bool oa = pc->value_to_text(pair.cpp.p, pid, v, ba, cap);
                bool ob = pr->value_to_text(pair.rust.p, pid, v, bb, cap);
                check(oa == ob, fmt("%s: value_to_text id=%u v=%g cap=%u return %d vs %d", ctx.c_str(), pid, v, cap, oa, ob));
                check(std::memcmp(ba, bb, sizeof(ba)) == 0,
                      fmt("%s: value_to_text id=%u v=%g cap=%u bytes [%s] vs [%s]", ctx.c_str(), pid, v, cap, dstr(ba).c_str(), dstr(bb).c_str()));
            }
        }
    }
    // Null output buffer with zero capacity is legal for snprintf.
    {
        bool oa = pc->value_to_text(pair.cpp.p, 1, 5.0, nullptr, 0);
        bool ob = pr->value_to_text(pair.rust.p, 1, 5.0, nullptr, 0);
        check(oa == ob && oa, ctx + ": value_to_text null buffer capacity 0");
    }

    const auto* sc = ext<clap_plugin_state_t>(pair.cpp.p, CLAP_EXT_STATE);
    const auto* sr = ext<clap_plugin_state_t>(pair.rust.p, CLAP_EXT_STATE);
    check(sc && sr, ctx + ": state extension");
    check((pc->flush != nullptr) == (pr->flush != nullptr), ctx + ": params flush present");
}

// Input/output event lists.
struct InputEvents
{
    struct Entry
    {
        bool null = false;
        std::array<uint8_t, 64> bytes{};
    };
    std::vector<Entry> entries;
};

uint32_t CLAP_ABI input_size(const clap_input_events_t* l)
{
    return static_cast<uint32_t>(static_cast<const InputEvents*>(l->ctx)->entries.size());
}
const clap_event_header_t* CLAP_ABI input_get(const clap_input_events_t* l, uint32_t i)
{
    const auto* in = static_cast<const InputEvents*>(l->ctx);
    if(i >= in->entries.size() || in->entries[i].null) return nullptr;
    return reinterpret_cast<const clap_event_header_t*>(in->entries[i].bytes.data());
}

struct OutputEvents
{
    struct Event
    {
        uint32_t size = 0;
        std::array<uint8_t, 64> bytes{};
    };
    std::vector<Event> events;
    size_t limit = std::numeric_limits<size_t>::max();
};

bool CLAP_ABI output_push(const clap_output_events_t* l, const clap_event_header_t* e)
{
    auto* out = static_cast<OutputEvents*>(l->ctx);
    if(!e || out->events.size() >= out->limit) return false;
    OutputEvents::Event ev{};
    ev.size = e->size;
    const size_t n = std::min<size_t>(e->size, 64);
    if(n) std::memcpy(ev.bytes.data(), e, n);
    out->events.push_back(ev);
    return true;
}

clap_event_header_t eventHeader(const OutputEvents::Event& e)
{
    clap_event_header_t h{};
    std::memcpy(&h, e.bytes.data(), std::min<size_t>(sizeof(h), sizeof(e.bytes)));
    return h;
}

std::string eventText(const OutputEvents::Event& e)
{
    const auto h = eventHeader(e);
    return fmt("size=%u time=%u space=%u type=%u flags=%u", e.size, h.time, h.space_id, h.type, h.flags);
}

void compareOutputs(const OutputEvents& a, const OutputEvents& b, const std::string& ctx)
{
    check(a.events.size() == b.events.size(), fmt("%s: output event count %zu vs %zu", ctx.c_str(), a.events.size(), b.events.size()));
    const size_t n = std::min(a.events.size(), b.events.size());
    for(size_t i = 0; i < n; ++i)
    {
        const auto& x = a.events[i];
        const auto& y = b.events[i];
        const bool sizeOk = x.size == y.size;
        const size_t bytes = std::min<size_t>(std::min(x.size, y.size), 64);
        const bool bytesOk = std::memcmp(x.bytes.data(), y.bytes.data(), bytes) == 0;
        if(!sizeOk || !bytesOk)
        {
            check(false, fmt("%s: event %zu differs C++{%s} Rust{%s} bytes[%s] vs [%s]", ctx.c_str(), i, eventText(x).c_str(),
                             eventText(y).c_str(), hex(x.bytes.data(), bytes).c_str(), hex(y.bytes.data(), bytes).c_str()));
        }
        else
            ++checks;
    }
}

InputEvents::Entry bytesOf(const void* p, size_t n)
{
    InputEvents::Entry e;
    e.bytes.fill(0);
    std::memcpy(e.bytes.data(), p, std::min<size_t>(n, 64));
    return e;
}

InputEvents::Entry nullEntry()
{
    InputEvents::Entry e;
    e.null = true;
    return e;
}

InputEvents::Entry noteEvent(uint16_t type, uint32_t time, int32_t note_id = -1, int16_t port = 0, int16_t channel = 0,
                             int16_t key = 60, double velocity = 0.8, uint32_t flags = 0, uint16_t space = 0,
                             int32_t sizeOverride = -1)
{
    clap_event_note_t e{};
    e.header = {sizeOverride >= 0 ? static_cast<uint32_t>(sizeOverride) : static_cast<uint32_t>(sizeof(e)), time, space, type, flags};
    e.note_id = note_id;
    e.port_index = port;
    e.channel = channel;
    e.key = key;
    e.velocity = velocity;
    return bytesOf(&e, sizeof(e));
}

InputEvents::Entry expressionEvent(uint32_t time, int32_t expression_id, int32_t note_id = -1, int16_t port = 0,
                                   int16_t channel = 0, int16_t key = 60, double value = 0.5, uint32_t flags = 0,
                                   uint16_t space = 0, int32_t sizeOverride = -1)
{
    clap_event_note_expression_t e{};
    e.header = {sizeOverride >= 0 ? static_cast<uint32_t>(sizeOverride) : static_cast<uint32_t>(sizeof(e)), time, space,
                CLAP_EVENT_NOTE_EXPRESSION, flags};
    e.expression_id = expression_id;
    e.note_id = note_id;
    e.port_index = port;
    e.channel = channel;
    e.key = key;
    e.value = value;
    return bytesOf(&e, sizeof(e));
}

InputEvents::Entry paramEvent(uint32_t time, clap_id param_id, double value, int32_t note_id = -1, int16_t port = -1,
                              int16_t channel = -1, int16_t key = -1, uint32_t flags = 0, uint16_t space = 0,
                              int32_t sizeOverride = -1)
{
    clap_event_param_value_t e{};
    e.header = {sizeOverride >= 0 ? static_cast<uint32_t>(sizeOverride) : static_cast<uint32_t>(sizeof(e)), time, space,
                CLAP_EVENT_PARAM_VALUE, flags};
    e.param_id = param_id;
    e.cookie = nullptr;
    e.note_id = note_id;
    e.port_index = port;
    e.channel = channel;
    e.key = key;
    e.value = value;
    return bytesOf(&e, sizeof(e));
}

InputEvents::Entry midiEvent(uint32_t time, uint8_t d0, uint8_t d1, uint8_t d2, uint16_t port = 0, uint32_t flags = 0,
                             uint16_t space = 0, int32_t sizeOverride = -1)
{
    clap_event_midi_t e{};
    e.header = {sizeOverride >= 0 ? static_cast<uint32_t>(sizeOverride) : static_cast<uint32_t>(sizeof(e)), time, space,
                CLAP_EVENT_MIDI, flags};
    e.port_index = port;
    e.data[0] = d0;
    e.data[1] = d1;
    e.data[2] = d2;
    return bytesOf(&e, sizeof(e));
}

InputEvents::Entry rawEvent(uint32_t time, uint16_t type, uint16_t space, uint32_t size, uint32_t flags, uint64_t seed)
{
    InputEvents::Entry e;
    e.bytes.fill(0);
    uint64_t x = seed;
    for(size_t i = 0; i < e.bytes.size(); ++i)
    {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        e.bytes[i] = static_cast<uint8_t>(x);
    }
    clap_event_header_t h{size, time, space, type, flags};
    std::memcpy(e.bytes.data(), &h, sizeof(h));
    return e;
}

clap_event_transport_t makeTransport(bool playing, double tempo, uint32_t extraFlags = 0)
{
    clap_event_transport_t t{};
    t.header.size = sizeof(t);
    t.header.type = CLAP_EVENT_TRANSPORT;
    t.header.space_id = CLAP_CORE_EVENT_SPACE_ID;
    t.flags = (playing ? CLAP_TRANSPORT_IS_PLAYING : 0) | extraFlags;
    t.tempo = tempo;
    return t;
}

struct Audio
{
    std::vector<float> in[2];
    std::vector<float> out[2];
};

float patternFloat(uint32_t i, uint32_t seed)
{
    uint32_t bits = seed ^ (i * 2654435761u) ^ (i << 7);
    if(i % 19 == 0) bits = 0x7fc00000u; // NaN
    else if(i % 23 == 0) bits = 0x7f800000u; // +Inf
    else if(i % 29 == 0) bits = 0x00000001u; // subnormal
    else if(i % 31 == 0) bits = 0x80000000u; // -0.0
    float f = 0;
    std::memcpy(&f, &bits, sizeof(f));
    return f;
}

Audio makeAudio(uint32_t frames, uint32_t seed)
{
    Audio a;
    for(int ch = 0; ch < 2; ++ch)
    {
        a.in[ch].resize(frames);
        a.out[ch].resize(frames);
        for(uint32_t i = 0; i < frames; ++i)
        {
            a.in[ch][i] = patternFloat(i, seed + static_cast<uint32_t>(ch) * 17u);
            a.out[ch][i] = patternFloat(i, seed ^ 0x5a5a5a5au);
        }
    }
    return a;
}

bool sameAudio(const std::vector<float>& a, const std::vector<float>& b)
{
    if(a.size() != b.size()) return false;
    if(a.empty()) return true;
    return std::memcmp(a.data(), b.data(), a.size() * sizeof(float)) == 0;
}

struct BlockResult
{
    clap_process_status status = CLAP_PROCESS_CONTINUE;
    OutputEvents events;
};

BlockResult runProcess(const clap_plugin_t* p, uint32_t frames, const InputEvents& input, size_t outLimit,
                       const clap_event_transport_t* transport, int64_t steadyTime, Audio& audio, bool useAudio)
{
    BlockResult result;
    OutputEvents out;
    out.limit = outLimit;
    clap_input_events_t inList{const_cast<InputEvents*>(&input), input_size, input_get};
    clap_output_events_t outList{&out, output_push};
    std::array<clap_audio_buffer_t, 1> inBufs{};
    std::array<clap_audio_buffer_t, 1> outBufs{};
    float* inPtrs[2]{nullptr, nullptr};
    float* outPtrs[2]{nullptr, nullptr};
    uint32_t audioCount = 0;
    if(useAudio)
    {
        for(int ch = 0; ch < 2; ++ch)
        {
            inPtrs[ch] = audio.in[ch].data();
            outPtrs[ch] = audio.out[ch].data();
        }
        inBufs[0].data32 = inPtrs;
        inBufs[0].channel_count = 2;
        outBufs[0].data32 = outPtrs;
        outBufs[0].channel_count = 2;
        audioCount = 1;
    }
    clap_process_t pr{};
    pr.steady_time = steadyTime;
    pr.frames_count = frames;
    pr.transport = transport;
    pr.audio_inputs = useAudio ? inBufs.data() : nullptr;
    pr.audio_outputs = useAudio ? outBufs.data() : nullptr;
    pr.audio_inputs_count = audioCount;
    pr.audio_outputs_count = audioCount;
    pr.in_events = &inList;
    pr.out_events = &outList;
    result.status = p->process(p, &pr);
    result.events = std::move(out);
    return result;
}

void runBlockPair(const PluginPair& pair, uint32_t frames, const InputEvents& input, const std::string& ctx,
                  const clap_event_transport_t* transport = nullptr, size_t outLimit = std::numeric_limits<size_t>::max(),
                  int64_t steadyTime = 12345)
{
    Audio a = makeAudio(frames, static_cast<uint32_t>(frames * 131 + checks));
    Audio b = a;
    const auto beforeA = a.in[0];
    const auto beforeB = a.in[1];
    const auto beforeC = b.in[0];
    const auto beforeD = b.in[1];
    BlockResult ra = runProcess(pair.cpp.p, frames, input, outLimit, transport, steadyTime, a, true);
    BlockResult rb = runProcess(pair.rust.p, frames, input, outLimit, transport, steadyTime, b, true);
    check(ra.status == rb.status, fmt("%s: process status %d vs %d", ctx.c_str(), ra.status, rb.status));
    compareOutputs(ra.events, rb.events, ctx);
    for(int ch = 0; ch < 2; ++ch)
    {
        check(sameAudio(a.in[ch], b.in[ch]), fmt("%s: audio input channel %d differs", ctx.c_str(), ch));
        check(sameAudio(a.out[ch], b.out[ch]), fmt("%s: audio output channel %d differs", ctx.c_str(), ch));
    }
    check(sameAudio(a.in[0], beforeA) && sameAudio(a.in[1], beforeB), ctx + ": C++ wrote input audio");
    check(sameAudio(b.in[0], beforeC) && sameAudio(b.in[1], beforeD), ctx + ": Rust wrote input audio");
}

double getValue(const clap_plugin_t* p, clap_id id = 1, bool* okOut = nullptr)
{
    const auto* params = ext<clap_plugin_params_t>(p, CLAP_EXT_PARAMS);
    double v = 987654.0;
    bool ok = false;
    if(params && params->get_value) ok = params->get_value(p, id, &v);
    if(okOut) *okOut = ok;
    return v;
}

void compareValue(const PluginPair& pair, const std::string& ctx)
{
    bool oa = false, ob = false;
    double va = getValue(pair.cpp.p, 1, &oa);
    double vb = getValue(pair.rust.p, 1, &ob);
    check(oa == ob && oa, ctx + ": get_value return");
    check(sameBits(va, vb), fmt("%s: value bits %.17g vs %.17g", ctx.c_str(), va, vb));
}

void flushPair(const PluginPair& pair, const InputEvents& input, const std::string& ctx)
{
    const auto* pc = ext<clap_plugin_params_t>(pair.cpp.p, CLAP_EXT_PARAMS);
    const auto* pr = ext<clap_plugin_params_t>(pair.rust.p, CLAP_EXT_PARAMS);
    check(pc && pr && pc->flush && pr->flush, ctx + ": params flush present");
    if(!pc || !pr || !pc->flush || !pr->flush) return;
    clap_input_events_t inList{const_cast<InputEvents*>(&input), input_size, input_get};
    pc->flush(pair.cpp.p, &inList, nullptr);
    pr->flush(pair.rust.p, &inList, nullptr);
    compareValue(pair, ctx);
}

struct OutStream
{
    std::vector<uint8_t> bytes;
    uint64_t chunk = std::numeric_limits<uint64_t>::max();
    int64_t failAfter = -1;
    int64_t failReturn = 0;
    bool overReport = false;
};

int64_t CLAP_ABI writeStream(const clap_ostream_t* s, const void* buffer, uint64_t size)
{
    auto* st = static_cast<OutStream*>(s->ctx);
    if(st->failAfter >= 0 && static_cast<int64_t>(st->bytes.size()) >= st->failAfter) return st->failReturn;
    const uint64_t k = std::min<uint64_t>(size, st->chunk);
    if(k == 0) return 0;
    const auto* p = static_cast<const uint8_t*>(buffer);
    st->bytes.insert(st->bytes.end(), p, p + k);
    if(st->overReport) return static_cast<int64_t>(size + 1);
    return static_cast<int64_t>(k);
}

struct InStream
{
    std::vector<uint8_t> bytes;
    size_t pos = 0;
    uint64_t chunk = std::numeric_limits<uint64_t>::max();
    int64_t failAfter = -1;
    int64_t failReturn = 0;
    bool overReport = false;
};

int64_t CLAP_ABI readStream(const clap_istream_t* s, void* buffer, uint64_t size)
{
    auto* st = static_cast<InStream*>(s->ctx);
    if(st->failAfter >= 0 && static_cast<int64_t>(st->pos) >= st->failAfter) return st->failReturn;
    if(st->pos >= st->bytes.size()) return 0;
    const uint64_t k = std::min<uint64_t>({size, st->chunk, static_cast<uint64_t>(st->bytes.size() - st->pos)});
    if(k == 0) return 0;
    std::memcpy(buffer, st->bytes.data() + st->pos, k);
    st->pos += static_cast<size_t>(k);
    if(st->overReport) return static_cast<int64_t>(size + 1);
    return static_cast<int64_t>(k);
}

bool saveOne(const clap_plugin_t* p, OutStream& out)
{
    const auto* state = ext<clap_plugin_state_t>(p, CLAP_EXT_STATE);
    if(!state || !state->save) return false;
    clap_ostream_t s{&out, writeStream};
    return state->save(p, &s);
}

bool loadOne(const clap_plugin_t* p, InStream& in)
{
    const auto* state = ext<clap_plugin_state_t>(p, CLAP_EXT_STATE);
    if(!state || !state->load) return false;
    clap_istream_t s{&in, readStream};
    return state->load(p, &s);
}

void savePair(const PluginPair& pair, OutStream cfg, const std::string& ctx)
{
    OutStream a = cfg, b = cfg;
    bool oa = saveOne(pair.cpp.p, a);
    bool ob = saveOne(pair.rust.p, b);
    check(oa == ob, fmt("%s: save return %d vs %d", ctx.c_str(), oa, ob));
    check(a.bytes == b.bytes, fmt("%s: save bytes [%s] vs [%s]", ctx.c_str(), hex(a.bytes.data(), a.bytes.size()).c_str(),
                                 hex(b.bytes.data(), b.bytes.size()).c_str()));
}

void loadPair(const PluginPair& pair, std::vector<uint8_t> data, InStream cfg, const std::string& ctx)
{
    InStream a = cfg, b = cfg;
    a.bytes = data;
    b.bytes = data;
    bool oa = loadOne(pair.cpp.p, a);
    bool ob = loadOne(pair.rust.p, b);
    check(oa == ob, fmt("%s: load return %d vs %d", ctx.c_str(), oa, ob));
    compareValue(pair, ctx + " after load");
}

// Scripted blocks.
struct Block
{
    uint32_t frames = 64;
    std::vector<InputEvents::Entry> events;
    bool hasTransport = false;
    clap_event_transport_t transport{};
};

void runScript(const LoadedModule& cppMod, const LoadedModule& rustMod, const char* id, const char* label, double rate,
               const std::vector<Block>& blocks, size_t outLimit = std::numeric_limits<size_t>::max())
{
    PluginPair pair;
    if(!createPair(cppMod, rustMod, id, pair)) return;
    bool aa = pair.cpp.p->activate(pair.cpp.p, rate, 1, 512);
    bool ab = pair.rust.p->activate(pair.rust.p, rate, 1, 512);
    check(aa == ab, fmt("%s: activate(%g) return %d vs %d", label, rate, aa, ab));
    bool sa = pair.cpp.p->start_processing ? pair.cpp.p->start_processing(pair.cpp.p) : true;
    bool sb = pair.rust.p->start_processing ? pair.rust.p->start_processing(pair.rust.p) : true;
    check(sa == sb, fmt("%s: start_processing return %d vs %d", label, sa, sb));
    for(size_t i = 0; i < blocks.size(); ++i)
    {
        const auto& b = blocks[i];
        InputEvents in;
        in.entries = b.events;
        const clap_event_transport_t* t = b.hasTransport ? &b.transport : nullptr;
        runBlockPair(pair, b.frames, in, fmt("%s block %zu", label, i), t, outLimit, static_cast<int64_t>(i) * 1000 + 7);
    }
    compareValue(pair, label);
    OutStream cfg;
    savePair(pair, cfg, std::string(label) + " final state");
    if(pair.cpp.p->on_main_thread) pair.cpp.p->on_main_thread(pair.cpp.p);
    if(pair.rust.p->on_main_thread) pair.rust.p->on_main_thread(pair.rust.p);
}

std::vector<Block> transposeScript(uint32_t blockSize)
{
    std::vector<Block> blocks;
    Block b;
    b.frames = blockSize;
    auto push = [&](Block& x) { blocks.push_back(std::move(x)); x = Block{}; x.frames = blockSize; };
    auto t = [&](uint32_t f) { return std::min(f, blockSize - 1); };
    // Block 0: parameter extremes, CLAP notes, expressions, MIDI notes/pressure/controllers, out-of-range.
    b.events = {
        paramEvent(t(0), 1, 12.0), noteEvent(CLAP_EVENT_NOTE_ON, t(0), 5, 0, 0, 60, 0.8),
        expressionEvent(t(1), CLAP_NOTE_EXPRESSION_VOLUME, 5, 0, 0, 60, 0.5),
        expressionEvent(t(1), CLAP_NOTE_EXPRESSION_PRESSURE, -1, 0, 0, 60, 0.25),
        expressionEvent(t(1), CLAP_NOTE_EXPRESSION_PAN, -1, -1, -1, -1, 0.75),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(2), 5, 0, 0, 60, 0.0),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(2), -1, 0, 0, 60, 0.0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(2), 9, 0, 0, 120, 0.5), // +12 = 132 suppressed
        midiEvent(t(3), 0x90, 60, 100), midiEvent(t(3), 0x90, 60, 110),
        midiEvent(t(3), 0xa0, 60, 64), midiEvent(t(3), 0xd0, 40, 0),
        midiEvent(t(3), 0x80, 60, 0), midiEvent(t(3), 0x80, 60, 0),
        midiEvent(t(3), 0xb0, 64, 127), midiEvent(t(3), 0xb0, 64, 0),
        midiEvent(t(3), 0xb0, 1, 64), midiEvent(t(3), 0xc0, 5, 0), midiEvent(t(3), 0xe0, 0, 64),
        midiEvent(t(3), 0xb0, 120, 0), midiEvent(t(3), 0xb0, 123, 0),
        midiEvent(t(3), 0x92, 60, 100), midiEvent(t(3), 0x82, 60, 0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(3), 11, -1, 0, 64, 0.5),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(3), 11, -1, 0, 64, 0.0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(3), 12, 0, 0, 60, std::numeric_limits<double>::quiet_NaN()),
        noteEvent(CLAP_EVENT_NOTE_ON, t(3), 12, 0, 0, 60, std::numeric_limits<double>::infinity()),
        noteEvent(CLAP_EVENT_NOTE_ON, t(3), 12, 1, 0, 60, 0.5),
        noteEvent(CLAP_EVENT_NOTE_ON, t(3), 12, 0, -1, 60, 0.5),
        expressionEvent(t(3), CLAP_NOTE_EXPRESSION_TUNING, 5, 1, 0, 60, 0.5),
        paramEvent(t(3), 1, 0.0, 0, 0, 0, 0), // polyphonic parameter event ignored
        paramEvent(t(3), 1, std::numeric_limits<double>::quiet_NaN()),
        paramEvent(t(3), 1, std::numeric_limits<double>::infinity()),
        paramEvent(t(3), 1, -1e9), paramEvent(t(3), 1, 1e9), paramEvent(t(3), 2, 5.0),
        paramEvent(t(3), 1, 7.0, -1, -1, -1, -1, 0, 1), // wrong event space
        rawEvent(t(3), CLAP_EVENT_PARAM_MOD, 0, 32, 0, 123), // ignored non-MIDI
        rawEvent(t(3), CLAP_EVENT_TRANSPORT, 0, sizeof(clap_event_transport_t), 0, 456),
        rawEvent(t(3), 99, 0, 65, 0, 789), // oversized header event ignored
        nullEntry(),
    };
    push(b);
    // Block 1: parameter min, held-note parameter change, sustain and releases.
    b.events = {
        paramEvent(t(0), 1, -48.0), noteEvent(CLAP_EVENT_NOTE_ON, t(0), 20, 0, 0, 60, 0.9),
        paramEvent(t(0), 1, 48.0), noteEvent(CLAP_EVENT_NOTE_OFF, t(0), 20, 0, 0, 60, 0.0),
        midiEvent(t(0), 0x90, 70, 100), midiEvent(t(0), 0xb0, 64, 127),
        midiEvent(t(0), 0x80, 70, 0), midiEvent(t(0), 0xb0, 64, 0),
        midiEvent(t(0), 0x90, 70, 100), midiEvent(t(0), 0xb0, 120, 0),
        midiEvent(t(0), 0x90, 70, 100), midiEvent(t(0), 0x80, 70, 0),
        // Sustain threshold is exactly 64 (CC 64 value >= 64 holds the release).
        midiEvent(t(0), 0x90, 72, 100), midiEvent(t(0), 0xb0, 64, 64),
        midiEvent(t(0), 0x80, 72, 0), midiEvent(t(0), 0xb0, 64, 63),
        midiEvent(t(0), 0x90, 73, 100), midiEvent(t(0), 0xb0, 64, 64),
        midiEvent(t(0), 0x80, 73, 0), midiEvent(t(0), 0xb0, 64, 0),
        // Poly pressure addresses one key while two keys are held on the same channel.
        midiEvent(t(0), 0x90, 74, 100), midiEvent(t(0), 0x90, 75, 100),
        midiEvent(t(0), 0xa0, 74, 64), midiEvent(t(0), 0xd0, 32, 0),
        midiEvent(t(0), 0x80, 74, 0), midiEvent(t(0), 0x80, 75, 0),
    };
    push(b);
    // Block 2: playing transport with a note, then stopped transport triggers recovery in the next block.
    b.events = {noteEvent(CLAP_EVENT_NOTE_ON, t(0), 30, 0, 0, 60, 0.5)};
    b.hasTransport = true;
    b.transport = makeTransport(true, 120.0);
    push(b);
    b.events = {midiEvent(t(0), 0x90, 64, 100)};
    b.hasTransport = true;
    b.transport = makeTransport(false, 120.0);
    push(b);
    // Block 3: live input while stopped still works; transport remains stopped.
    b.events = {midiEvent(t(0), 0x90, 64, 100), midiEvent(t(0), 0x80, 64, 0)};
    b.hasTransport = true;
    b.transport = makeTransport(false, 120.0);
    push(b);
    // Voice overflow: 130 note-ons in one block triggers bounded recovery.
    b.events.clear();
    for(int i = 0; i < 130; ++i)
        b.events.push_back(noteEvent(CLAP_EVENT_NOTE_ON, t(static_cast<uint32_t>(i % blockSize)), i + 1, 0, 0, static_cast<int16_t>(i % 128), 0.5));
    push(b);
    // Output rejection: limit 0 then limit 2 trigger recovery with partial output.
    return blocks;
}

std::vector<Block> delayScript(double rate, uint32_t blockSize)
{
    std::vector<Block> blocks;
    Block b;
    b.frames = blockSize;
    auto push = [&](Block& x) { blocks.push_back(std::move(x)); x = Block{}; x.frames = blockSize; };
    auto t = [&](uint32_t f) { return std::min(f, blockSize - 1); };
    // Block 0: 5 ms delay, note, expression, sustain, repeated MIDI keys, choke, controllers.
    b.events = {
        paramEvent(t(0), 1, 5.0), noteEvent(CLAP_EVENT_NOTE_ON, t(0), 5, 0, 0, 60, 0.8),
        expressionEvent(t(1), CLAP_NOTE_EXPRESSION_VOLUME, 5, 0, 0, 60, 0.5),
        midiEvent(t(1), 0x90, 64, 100), midiEvent(t(1), 0x90, 64, 110),
        midiEvent(t(1), 0xa0, 64, 64), midiEvent(t(1), 0xb0, 64, 127),
        midiEvent(t(1), 0x80, 64, 0), midiEvent(t(1), 0x80, 64, 0),
        midiEvent(t(1), 0xb0, 64, 0), midiEvent(t(1), 0xb0, 1, 64), midiEvent(t(1), 0xc0, 5, 0),
        midiEvent(t(1), 0xe0, 0, 64), midiEvent(t(1), 0xb0, 120, 0), midiEvent(t(1), 0xb0, 123, 0),
        // Two held keys on one channel: poly pressure addresses one key only.
        midiEvent(t(1), 0x90, 65, 100), midiEvent(t(1), 0x90, 66, 100),
        midiEvent(t(1), 0xa0, 65, 50), midiEvent(t(1), 0x80, 65, 0), midiEvent(t(1), 0x80, 66, 0),
        // Sustain threshold is exactly 64 (CC 64 value >= 64 holds the release).
        midiEvent(t(1), 0x90, 67, 100), midiEvent(t(1), 0xb0, 64, 64),
        midiEvent(t(1), 0x80, 67, 0), midiEvent(t(1), 0xb0, 64, 0),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(2), 5, 0, 0, 60, 0.0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(2), 6, 0, 0, 70, 0.5),
        noteEvent(CLAP_EVENT_NOTE_CHOKE, t(2), 6, 0, 0, 70, 0.0),
        paramEvent(t(2), 1, 0.0), // delay change waits for idle stream
        paramEvent(t(2), 1, 2000.0), paramEvent(t(2), 1, 12.5),
    };
    push(b);
    // Enough empty blocks for a 5 ms delay at 44.1/48/96 kHz; block size 1 gets more blocks.
    const uint32_t samples = static_cast<uint32_t>(std::llround(5.0 * rate / 1000.0));
    const uint32_t waitBlocks = std::min<uint32_t>(30000, samples / blockSize + 4);
    for(uint32_t i = 0; i < waitBlocks; ++i)
        push(b);
    // Idle parameter change now applies; schedule notes at 0 ms and 10 ms, sustain pedal-up, then idle.
    b.events = {
        paramEvent(t(0), 1, 0.0), noteEvent(CLAP_EVENT_NOTE_ON, t(0), 40, 0, 0, 62, 0.8),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(0), 40, 0, 0, 62, 0.0),
        midiEvent(t(0), 0x90, 67, 100), midiEvent(t(0), 0xb0, 64, 127), midiEvent(t(0), 0x80, 67, 0),
        midiEvent(t(0), 0xb0, 64, 0), midiEvent(t(0), 0x90, 69, 100), midiEvent(t(0), 0x80, 69, 0),
    };
    push(b);
    for(uint32_t i = 0; i < 4; ++i)
        push(b);
    // Playing -> stopped transport transition cancels queued events and chokes at sample 0.
    b.events = {noteEvent(CLAP_EVENT_NOTE_ON, t(0), 50, 0, 0, 60, 0.5)};
    b.hasTransport = true;
    b.transport = makeTransport(true, 120.0);
    push(b);
    b.events = {midiEvent(t(0), 0x90, 64, 100)};
    b.hasTransport = true;
    b.transport = makeTransport(false, 120.0);
    push(b);
    // Live input while stopped.
    b.events = {midiEvent(t(0), 0x90, 64, 100), midiEvent(t(0), 0x80, 64, 0)};
    b.hasTransport = true;
    b.transport = makeTransport(false, 120.0);
    push(b);
    // Queue overflow: more than 1024 queued events in one block.
    b.events.clear();
    b.hasTransport = false;
    for(int i = 0; i < 1100; ++i)
        b.events.push_back(midiEvent(t(0), 0xb0, 1, static_cast<uint8_t>(i & 127)));
    push(b);
    return blocks;
}

std::vector<Block> delayIdleChangeScript(double rate, uint32_t blockSize)
{
    std::vector<Block> blocks;
    Block b;
    b.frames = blockSize;
    auto push = [&](Block& x) { blocks.push_back(std::move(x)); x = Block{}; x.frames = blockSize; };
    auto t = [&](uint32_t f) { return std::min(f, blockSize - 1); };
    // 5 ms is active while a note is held and its note-on/release are queued. A change to 100 ms requested
    // now must wait for an idle stream, so the release and the next note keep 5 ms.
    b.events = {
        paramEvent(t(0), 1, 5.0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(0), 1, 0, 0, 60, 0.8),
        paramEvent(t(1), 1, 100.0),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(2), 1, 0, 0, 60, 0.0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(3), 2, 0, 0, 62, 0.8),
    };
    push(b);
    b.events = {noteEvent(CLAP_EVENT_NOTE_OFF, t(0), 2, 0, 0, 62, 0.0)};
    push(b);
    const uint32_t wait = std::min<uint32_t>(30000, static_cast<uint32_t>(std::llround(5.0 * rate / 1000.0)) / blockSize + 4);
    for(uint32_t i = 0; i < wait; ++i)
        push(b);
    // Now idle: the parameter change to 10 ms applies before the next note.
    b.events = {
        paramEvent(t(0), 1, 10.0),
        noteEvent(CLAP_EVENT_NOTE_ON, t(0), 3, 0, 0, 64, 0.8),
        noteEvent(CLAP_EVENT_NOTE_OFF, t(0), 3, 0, 0, 64, 0.0),
    };
    push(b);
    const uint32_t wait2 = std::min<uint32_t>(30000, static_cast<uint32_t>(std::llround(10.0 * rate / 1000.0)) / blockSize + 4);
    for(uint32_t i = 0; i < wait2; ++i)
        push(b);
    return blocks;
}

std::vector<Block> defaultDelayScript()
{
    std::vector<Block> blocks;
    Block b;
    b.frames = 64;
    b.events = {noteEvent(CLAP_EVENT_NOTE_ON, 0, 5, 0, 0, 60, 0.8), noteEvent(CLAP_EVENT_NOTE_OFF, 0, 5, 0, 0, 60, 0.0)};
    blocks.push_back(b);
    b = Block{};
    b.frames = 64;
    for(int i = 0; i < 190; ++i) blocks.push_back(b);
    return blocks;
}

// Deterministic generator.
struct Rng
{
    uint64_t s;
    explicit Rng(uint64_t seed) : s(seed) {}
    uint64_t next()
    {
        uint64_t z = (s += 0x9e3779b97f4a7c15ull);
        z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
        z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
        return z ^ (z >> 31);
    }
    uint32_t u32() { return static_cast<uint32_t>(next()); }
    uint32_t range(uint32_t n) { return n ? u32() % n : 0; }
    bool coin() { return (next() & 1) != 0; }
};

double specialDouble(Rng& rng)
{
    static const double vals[] = {-1e300, -1e9, -1.0, -0.5, 0.0, 0.5, 1.0, 5.0, 12.5, 48.5, 250.0, 2000.5, 1e9, 1e300,
                                  std::numeric_limits<double>::quiet_NaN(), std::numeric_limits<double>::infinity(),
                                  -std::numeric_limits<double>::infinity()};
    return vals[rng.range(sizeof(vals) / sizeof(vals[0]))];
}

InputEvents::Entry randomEntry(Rng& rng, uint32_t frames)
{
    const uint32_t kind = rng.range(8);
    const uint32_t time = rng.coin() ? rng.range(frames + 3) : (rng.coin() ? 0xffffffffu : rng.range(100000));
    const uint32_t flags = rng.coin() ? 0 : rng.u32();
    const uint16_t space = rng.coin() ? 0 : static_cast<uint16_t>(rng.range(3));
    const int32_t sizeOverride = [&]() -> int32_t {
        switch(rng.range(8))
        {
            case 0: return -1;
            case 1: return 0;
            case 2: return 1;
            case 3: return 16;
            case 4: return 24;
            case 5: return 40;
            case 6: return 64;
            default: return 65 + static_cast<int32_t>(rng.range(20));
        }
    }();
    switch(kind)
    {
        case 0: return nullEntry();
        case 1:
        {
            const uint16_t types[] = {CLAP_EVENT_NOTE_ON, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_CHOKE, CLAP_EVENT_NOTE_END, 99};
            const int32_t nid = rng.coin() ? -1 : static_cast<int32_t>(rng.range(5));
            const int16_t port = static_cast<int16_t>(static_cast<int32_t>(rng.range(5)) - 2);
            const int16_t ch = static_cast<int16_t>(static_cast<int32_t>(rng.range(20)) - 2);
            const int16_t key = static_cast<int16_t>(static_cast<int32_t>(rng.range(132)) - 2);
            return noteEvent(types[rng.range(5)], time, nid, port, ch, key, specialDouble(rng), flags, space, sizeOverride);
        }
        case 2:
        {
            const int32_t expr = static_cast<int32_t>(rng.range(8)) - 1;
            const int32_t nid = rng.coin() ? -1 : static_cast<int32_t>(rng.range(5));
            const int16_t port = static_cast<int16_t>(static_cast<int32_t>(rng.range(5)) - 2);
            const int16_t ch = static_cast<int16_t>(static_cast<int32_t>(rng.range(20)) - 2);
            const int16_t key = static_cast<int16_t>(static_cast<int32_t>(rng.range(132)) - 2);
            return expressionEvent(time, expr, nid, port, ch, key, specialDouble(rng), flags, space, sizeOverride);
        }
        case 3:
        {
            const clap_id pid = rng.coin() ? 1 : rng.u32();
            const int32_t nid = rng.coin() ? -1 : static_cast<int32_t>(rng.range(3));
            const int16_t port = static_cast<int16_t>(static_cast<int32_t>(rng.range(4)) - 1);
            const int16_t ch = static_cast<int16_t>(static_cast<int32_t>(rng.range(20)) - 2);
            const int16_t key = static_cast<int16_t>(static_cast<int32_t>(rng.range(132)) - 2);
            return paramEvent(time, pid, specialDouble(rng), nid, port, ch, key, flags, space, sizeOverride);
        }
        case 4:
        {
            const uint8_t d0 = static_cast<uint8_t>(rng.range(256));
            const uint8_t d1 = rng.coin() ? static_cast<uint8_t>(rng.range(128)) : static_cast<uint8_t>(rng.range(256));
            const uint8_t d2 = rng.coin() ? static_cast<uint8_t>(rng.range(128)) : static_cast<uint8_t>(rng.range(256));
            const uint16_t port = rng.coin() ? 0 : static_cast<uint16_t>(rng.range(3));
            return midiEvent(time, d0, d1, d2, port, flags, space, sizeOverride);
        }
        case 5:
        {
            const uint16_t type = static_cast<uint16_t>(rng.range(25));
            const uint32_t size = rng.coin() ? rng.range(66) : static_cast<uint32_t>(sizeOverride >= 0 ? sizeOverride : 32);
            return rawEvent(time, type, space, size, flags, rng.next());
        }
        case 6:
            return noteEvent(CLAP_EVENT_NOTE_ON, time, static_cast<int32_t>(rng.range(4)), 0,
                             static_cast<int16_t>(rng.range(3)), static_cast<int16_t>(rng.range(128)), 0.7, flags, space, -1);
        default:
        {
            const uint8_t d0 = static_cast<uint8_t>(rng.range(256));
            return midiEvent(time, d0, static_cast<uint8_t>(rng.range(128)), static_cast<uint8_t>(rng.range(128)), 0, flags, space, -1);
        }
    }
}

void hostileCase(const LoadedModule& cppMod, const LoadedModule& rustMod, const char* id, Rng& rng, uint64_t caseIndex)
{
    const std::string ctx = fmt("%s hostile case %llu", id, static_cast<unsigned long long>(caseIndex));
    PluginPair pair;
    if(!createPair(cppMod, rustMod, id, pair)) return;
    static const double invalidRates[] = {0.0, -1.0, std::numeric_limits<double>::quiet_NaN(),
                                          std::numeric_limits<double>::infinity()};
    const double badRate = invalidRates[rng.range(sizeof(invalidRates) / sizeof(invalidRates[0]))];
    bool badA = pair.cpp.p->activate(pair.cpp.p, badRate, 0, 0);
    bool badB = pair.rust.p->activate(pair.rust.p, badRate, 0, 0);
    check(badA == badB && !badA, fmt("%s: activate(%g) invalid return %d vs %d", ctx.c_str(), badRate, badA, badB));
    static const double rates[] = {44100.0, 48000.0, 96000.0};
    const double rate = rates[rng.range(sizeof(rates) / sizeof(rates[0]))];
    bool aa = pair.cpp.p->activate(pair.cpp.p, rate, 0, 0);
    bool ab = pair.rust.p->activate(pair.rust.p, rate, 0, 0);
    check(aa == ab && aa, fmt("%s: activate(%g) return %d vs %d", ctx.c_str(), rate, aa, ab));

    // State load before processing, including empty, oversized and malformed blobs.
    {
        std::vector<uint8_t> data;
        const uint32_t mode = rng.range(5);
        if(mode == 0) data = {};
        else if(mode == 1)
        {
            const size_t n = rng.range(20);
            data.resize(n);
            for(auto& b : data) b = static_cast<uint8_t>(rng.u32());
        }
        else
        {
            data = {'O', 'M', 'F', 'X', static_cast<uint8_t>(rng.coin() ? 1 : rng.range(4)),
                    static_cast<uint8_t>(rng.coin() ? (std::strcmp(id, "org.oscairn.midi-delay") == 0 ? 1 : 0) : rng.range(3)),
                    static_cast<uint8_t>(rng.range(256)), static_cast<uint8_t>(rng.range(256))};
            if(mode == 3) for(size_t i = 0; i < 1 + rng.range(40); ++i) data.push_back(static_cast<uint8_t>(rng.u32()));
        }
        InStream cfg;
        cfg.chunk = rng.coin() ? std::numeric_limits<uint64_t>::max() : 1 + rng.range(4);
        if(rng.range(6) == 0)
        {
            cfg.failAfter = static_cast<int64_t>(rng.range(9));
            cfg.failReturn = rng.coin() ? 0 : -1;
        }
        if(rng.range(12) == 0) cfg.overReport = true;
        loadPair(pair, data, cfg, ctx + " pre-state");
    }

    bool playing = rng.coin();
    const uint32_t blockCount = 1 + rng.range(4);
    for(uint32_t bi = 0; bi < blockCount; ++bi)
    {
        static const uint32_t frameChoices[] = {0, 1, 2, 3, 5, 17, 37, 64, 65, 127};
        const uint32_t frames = frameChoices[rng.range(sizeof(frameChoices) / sizeof(frameChoices[0]))];
        InputEvents in;
        const uint32_t eventCount = rng.range(12);
        for(uint32_t i = 0; i < eventCount; ++i) in.entries.push_back(randomEntry(rng, frames));
        if(rng.coin() && eventCount > 1) std::swap(in.entries[0], in.entries[eventCount - 1]);
        bool hasTransport = rng.coin();
        clap_event_transport_t tr{};
        if(hasTransport)
        {
            if(rng.coin()) playing = !playing;
            tr = makeTransport(playing, specialDouble(rng), rng.coin() ? rng.u32() : 0);
        }
        static const size_t limits[] = {std::numeric_limits<size_t>::max(), 0, 1, 2, 5, 20};
        const size_t limit = limits[rng.range(sizeof(limits) / sizeof(limits[0]))];
        runBlockPair(pair, frames, in, fmt("%s block %u", ctx.c_str(), bi), hasTransport ? &tr : nullptr, limit,
                     static_cast<int64_t>(rng.u32()));
        compareValue(pair, fmt("%s block %u value", ctx.c_str(), bi));
    }

    // Flush with hostile parameter events.
    {
        InputEvents in;
        const uint32_t n = rng.range(5);
        for(uint32_t i = 0; i < n; ++i)
        {
            const uint32_t kind = rng.range(6);
            if(kind == 0) in.entries.push_back(nullEntry());
            else if(kind == 1)
                in.entries.push_back(paramEvent(rng.u32(), rng.coin() ? 1 : rng.u32(), specialDouble(rng), rng.coin() ? -1 : static_cast<int32_t>(rng.range(3)),
                                                -1, -1, rng.coin() ? -1 : static_cast<int16_t>(rng.range(2)), rng.coin() ? 0 : rng.u32(),
                                                rng.coin() ? 0 : 1, rng.coin() ? -1 : static_cast<int32_t>(rng.range(64))));
            else
                in.entries.push_back(randomEntry(rng, 16));
        }
        flushPair(pair, in, ctx + " flush");
    }
    // Save with hostile stream behaviour, and load its own bytes back.
    {
        OutStream cfg;
        cfg.chunk = rng.coin() ? std::numeric_limits<uint64_t>::max() : 1 + rng.range(4);
        if(rng.range(6) == 0)
        {
            cfg.failAfter = static_cast<int64_t>(rng.range(9));
            cfg.failReturn = rng.coin() ? 0 : -1;
        }
        if(rng.range(12) == 0) cfg.overReport = true;
        savePair(pair, cfg, ctx + " save");
        OutStream full;
        std::vector<uint8_t> bytes;
        if(saveOne(pair.cpp.p, full))
        {
            bytes = full.bytes;
            InStream cfgIn;
            cfgIn.chunk = rng.coin() ? std::numeric_limits<uint64_t>::max() : 1 + rng.range(4);
            if(rng.range(8) == 0)
            {
                cfgIn.failAfter = static_cast<int64_t>(rng.range(9));
                cfgIn.failReturn = rng.coin() ? 0 : -1;
            }
            if(rng.range(12) == 0) cfgIn.overReport = true;
            loadPair(pair, bytes, cfgIn, ctx + " reload");
        }
    }
}

} // namespace

int main(int argc, char** argv)
{
    if(argc != 5)
    {
        std::fprintf(stderr, "usage: %s CPP_TRANSPOSE CPP_DELAY RUST_TRANSPOSE RUST_DELAY\n", argv[0]);
        return 2;
    }
    LoadedModule cppT, cppD, rustT, rustD;
    if(!cppT.open(argv[1]) || !cppD.open(argv[2]) || !rustT.open(argv[3]) || !rustD.open(argv[4])) return 2;
    check(cppT.initOk == rustT.initOk && cppT.initOk, "transpose entry init");
    check(cppD.initOk == rustD.initOk && cppD.initOk, "delay entry init");
    check(cppT.entry->clap_version.major == rustT.entry->clap_version.major &&
              cppT.entry->clap_version.minor == rustT.entry->clap_version.minor &&
              cppT.entry->clap_version.revision == rustT.entry->clap_version.revision,
          "transpose entry clap_version");
    check(cppT.entry->get_factory("oscairn.unknown") == nullptr && rustT.entry->get_factory("oscairn.unknown") == nullptr,
          "entry unknown factory null");

    struct Mode
    {
        const char* id;
        const char* label;
        LoadedModule* cpp;
        LoadedModule* rust;
        bool delay;
    } modes[] = {
        {"org.oscairn.transpose", "transpose", &cppT, &rustT, false},
        {"org.oscairn.midi-delay", "delay", &cppD, &rustD, true},
    };

    for(const auto& m : modes)
    {
        PluginPair pair;
        if(!createPair(*m.cpp, *m.rust, m.id, pair)) continue;
        compareMetadata(pair, *m.cpp, *m.rust, m.label);
        // Parameter flush and state stream behaviour in both modes.
        {
            InputEvents in;
            in.entries = {
                paramEvent(0, 1, m.delay ? 300.0 : 12.0),
                paramEvent(0, 1, std::numeric_limits<double>::quiet_NaN()),
                paramEvent(0, 1, std::numeric_limits<double>::infinity()),
                paramEvent(0, 1, -1e9),
                paramEvent(0, 1, 1e9),
                paramEvent(0, 1, m.delay ? 1999.9 : 47.9),
                paramEvent(0, 1, m.delay ? 2000.9 : 48.9),
                paramEvent(0, 1, m.delay ? -0.5 : -48.9),
                paramEvent(0, 1, m.delay ? 12.5 : -12.5, 0, -1, -1, -1),
                paramEvent(0, 2, 5.0),
                nullEntry(),
            };
            flushPair(pair, in, std::string(m.label) + " flush scripted");
            OutStream cfg;
            savePair(pair, cfg, std::string(m.label) + " save after flush");
            // Partial writes, errors and over-reported writes.
            for(uint64_t chunk : {1ull, 2ull, 3ull, 5ull, 8ull})
            {
                OutStream c;
                c.chunk = chunk;
                savePair(pair, c, fmt("%s save chunk %llu", m.label, static_cast<unsigned long long>(chunk)));
            }
            for(int64_t failAt : {0, 1, 3, 7})
            {
                for(int64_t failRet : {0, -1})
                {
                    OutStream c;
                    c.failAfter = failAt;
                    c.failReturn = failRet;
                    savePair(pair, c, fmt("%s save failAt %lld ret %lld", m.label, static_cast<long long>(failAt), static_cast<long long>(failRet)));
                }
            }
            {
                OutStream c;
                c.overReport = true;
                savePair(pair, c, std::string(m.label) + " save over-report");
            }
            // Loads: valid, partial reads, errors, over-report, hostile blobs.
            std::vector<uint8_t> saved;
            {
                OutStream full;
                saveOne(pair.cpp.p, full);
                saved = full.bytes;
            }
            std::vector<std::vector<uint8_t>> blobs = {
                saved,
                {},
                {saved.begin(), saved.begin() + std::min<size_t>(1, saved.size())},
                {saved.begin(), saved.begin() + std::min<size_t>(7, saved.size())},
                {'O', 'M', 'F', 'X', 2, saved[5], saved[6], saved[7]},
                {'O', 'M', 'F', 'X', 1, static_cast<uint8_t>(saved[5] ^ 1), saved[6], saved[7]},
                {'O', 'M', 'F', 'X', 1, saved[5], 0xff, 0xff},
                {'X', 'M', 'F', 'X', 1, saved[5], saved[6], saved[7]},
            };
            {
                auto oversized = saved;
                for(int i = 0; i < 40; ++i) oversized.push_back(static_cast<uint8_t>(i * 7));
                blobs.push_back(oversized);
            }
            for(size_t i = 0; i < blobs.size(); ++i)
            {
                InStream cfg;
                loadPair(pair, blobs[i], cfg, fmt("%s load blob %zu", m.label, i));
                for(uint64_t chunk : {1ull, 2ull, 3ull, 5ull, 8ull})
                {
                    InStream c;
                    c.chunk = chunk;
                    loadPair(pair, blobs[i], c, fmt("%s load blob %zu chunk %llu", m.label, i, static_cast<unsigned long long>(chunk)));
                }
                for(int64_t failAt : {0, 1, 3, 7})
                {
                    for(int64_t failRet : {0, -1})
                    {
                        InStream c;
                        c.failAfter = failAt;
                        c.failReturn = failRet;
                        loadPair(pair, blobs[i], c, fmt("%s load blob %zu failAt %lld ret %lld", m.label, i,
                                                        static_cast<long long>(failAt), static_cast<long long>(failRet)));
                    }
                }
                {
                    InStream c;
                    c.overReport = true;
                    loadPair(pair, blobs[i], c, fmt("%s load blob %zu over-report", m.label, i));
                }
            }
            // Restore a known state for the remaining metadata checks.
            InStream restore;
            loadPair(pair, saved, restore, std::string(m.label) + " restore");
        }
    }

    // Scripted behaviour for both modes at 44100, 48000 and 96000, block sizes 1, 64 and odd 37.
    for(double rate : {44100.0, 48000.0, 96000.0})
    {
        for(uint32_t bs : {1u, 64u, 37u})
        {
            runScript(cppT, rustT, "org.oscairn.transpose", fmt("transpose rate %.0f block %u", rate, bs).c_str(), rate, transposeScript(bs));
            runScript(cppD, rustD, "org.oscairn.midi-delay", fmt("delay rate %.0f block %u", rate, bs).c_str(), rate, delayScript(rate, bs));
            runScript(cppD, rustD, "org.oscairn.midi-delay", fmt("delay idle-change rate %.0f block %u", rate, bs).c_str(), rate,
                      delayIdleChangeScript(rate, bs));
        }
    }
    runScript(cppD, rustD, "org.oscairn.midi-delay", "delay default 250ms 48k block 64", 48000.0, defaultDelayScript());

    // C++ saved state loaded into Rust must give the same output as C++ loaded with its own bytes.
    for(const auto& m : modes)
    {
        for(double value : {m.delay ? 0.0 : -48.0, m.delay ? 250.0 : 0.0, m.delay ? 2000.0 : 48.0, m.delay ? 12.5 : 12.5})
        {
            PluginPair source;
            if(!createPair(*m.cpp, *m.rust, m.id, source)) continue;
            InputEvents setIn;
            setIn.entries = {paramEvent(0, 1, value)};
            flushPair(source, setIn, fmt("%s cross set %g", m.label, value));
            OutStream cs, rs;
            bool okc = saveOne(source.cpp.p, cs);
            bool okr = saveOne(source.rust.p, rs);
            check(okc && okr, fmt("%s cross save ok", m.label));
            check(cs.bytes == rs.bytes, fmt("%s cross save bytes", m.label));
            PluginPair target;
            if(!createPair(*m.cpp, *m.rust, m.id, target)) continue;
            InStream ic, ir;
            ic.bytes = rs.bytes;
            ir.bytes = cs.bytes;
            bool lc = loadOne(target.cpp.p, ic);
            bool lr = loadOne(target.rust.p, ir);
            check(lc && lr, fmt("%s cross load Rust state into C++ and C++ state into Rust", m.label));
            bool so = false, to = false;
            double sv = getValue(source.cpp.p, 1, &so);
            double tv = getValue(target.cpp.p, 1, &to);
            check(so && to && sameBits(sv, tv), fmt("%s cross C++ value after Rust state %.17g vs %.17g", m.label, sv, tv));
            compareValue(target, fmt("%s cross value %g", m.label, value));
            bool ac = target.cpp.p->activate(target.cpp.p, 48000.0, 1, 512);
            bool ar = target.rust.p->activate(target.rust.p, 48000.0, 1, 512);
            check(ac == ar, fmt("%s cross activate", m.label));
            InputEvents in;
            in.entries = {
                noteEvent(CLAP_EVENT_NOTE_ON, 0, 7, 0, 0, 60, 0.75),
                midiEvent(0, 0x90, 64, 100),
                expressionEvent(0, CLAP_NOTE_EXPRESSION_PRESSURE, -1, 0, 0, 60, 0.4),
                midiEvent(0, 0x80, 64, 0),
                noteEvent(CLAP_EVENT_NOTE_OFF, 0, 7, 0, 0, 60, 0.0),
            };
            for(int bi = 0; bi < 220; ++bi)
                runBlockPair(target, 64, in, fmt("%s cross block %d", m.label, bi));
        }
    }

    // Explicit reset/deactivate recovery and output rejection.
    for(const auto& m : modes)
    {
        PluginPair pair;
        if(!createPair(*m.cpp, *m.rust, m.id, pair)) continue;
        pair.cpp.p->activate(pair.cpp.p, 48000.0, 1, 512);
        pair.rust.p->activate(pair.rust.p, 48000.0, 1, 512);
        pair.cpp.p->start_processing(pair.cpp.p);
        pair.rust.p->start_processing(pair.rust.p);
        InputEvents in;
        in.entries = {noteEvent(CLAP_EVENT_NOTE_ON, 0, 1, 0, 0, 60, 0.5)};
        runBlockPair(pair, 64, in, std::string(m.label) + " pre-reset");
        pair.cpp.p->reset(pair.cpp.p);
        pair.rust.p->reset(pair.rust.p);
        runBlockPair(pair, 64, in, std::string(m.label) + " reset recovery");
        pair.cpp.p->deactivate(pair.cpp.p);
        pair.rust.p->deactivate(pair.rust.p);
        runBlockPair(pair, 64, in, std::string(m.label) + " deactivate recovery");
        for(size_t limit : {0u, 1u, 2u, 17u, 18u, 19u})
        {
            PluginPair q;
            if(!createPair(*m.cpp, *m.rust, m.id, q)) continue;
            q.cpp.p->activate(q.cpp.p, 48000.0, 1, 512);
            q.rust.p->activate(q.rust.p, 48000.0, 1, 512);
            InputEvents ev;
            ev.entries = {noteEvent(CLAP_EVENT_NOTE_ON, 0, 1, 0, 0, 60, 0.5), noteEvent(CLAP_EVENT_NOTE_OFF, 0, 1, 0, 0, 60, 0.0)};
            runBlockPair(q, 64, ev, fmt("%s reject limit %zu", m.label, limit), nullptr, limit);
            runBlockPair(q, 64, InputEvents{}, fmt("%s reject limit %zu next", m.label, limit), nullptr, limit);
        }
    }

    // At least 200 generated hostile inputs per mode (400 total).
    Rng rng(0x0f5ca1ab1e123456ull);
    for(uint64_t i = 0; i < 250; ++i)
    {
        hostileCase(cppT, rustT, "org.oscairn.transpose", rng, i);
        hostileCase(cppD, rustD, "org.oscairn.midi-delay", rng, i);
    }

    if(failures)
    {
        std::printf("midi-effects differential: %d checks, %d failures\n", checks, failures);
        return 1;
    }
    std::printf("midi-effects differential: %d checks, 0 failures\n", checks);
    return 0;
}
