// SPDX-License-Identifier: AGPL-3.0-or-later
// Thin C++ PluginHost adapter over the Rust LV2 host (core/lv2-host/lv2_host.h), mirroring
// ClapHost in core/plugin-host/src/plugin_host.cpp.
#include "lv2_host.h"
#include "oscairn/plugin_host.h"
#include <cstring>
#include <exception>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

namespace oscairn
{
namespace
{
std::string copyString(const char* ptr, size_t len)
{
    return (ptr && len) ? std::string(ptr, len) : std::string();
}

[[noreturn]] void fail()
{
    int kind = 0;
    const std::string message = rust_lv2_error(&kind);
    if (kind == OSCAIRN_LV2_INVALID_ARGUMENT)
        throw std::invalid_argument(message);
    throw std::runtime_error(message);
}

void check(bool ok)
{
    if (!ok)
        fail();
}

int assetCreate(void* context, const char* path, size_t pathLen,
                void (*ok)(void* dst, const oscairn_lv2_asset* reference),
                void (*err)(void* dst, const char* msg, size_t msgLen),
                void* dst) noexcept
{
    try
    {
        auto* resolver = static_cast<kick::clap::AssetResolver*>(context);
        const auto ref = resolver->create(copyString(path, pathLen));
        const oscairn_lv2_asset raw{
            ref.library.data(), ref.library.size(),
            ref.path.data(), ref.path.size(),
            ref.sha256.data(), ref.sha256.size(),
            ref.optional,
        };
        ok(dst, &raw);
        return 0;
    }
    catch (const std::exception& e)
    {
        const char* msg = e.what();
        err(dst, msg, msg ? std::strlen(msg) : 0);
        return 1;
    }
    catch (...)
    {
        return 2;
    }
}

int assetResolve(void* context, const char* library, size_t libraryLen,
                 const char* path, size_t pathLen,
                 const char* sha256, size_t sha256Len,
                 void (*ok)(void* dst, const char* localPath, size_t localPathLen, const char* sha256, size_t sha256Len),
                 void (*err)(void* dst, const char* msg, size_t msgLen),
                 void* dst) noexcept
{
    try
    {
        auto* resolver = static_cast<kick::clap::AssetResolver*>(context);
        std::string hash = copyString(sha256, sha256Len);
        const auto local = resolver->resolve(copyString(library, libraryLen), copyString(path, pathLen), hash);
        ok(dst, local.data(), local.size(), hash.data(), hash.size());
        return 0;
    }
    catch (const std::exception& e)
    {
        const char* msg = e.what();
        err(dst, msg, msg ? std::strlen(msg) : 0);
        return 1;
    }
    catch (...)
    {
        return 2;
    }
}

PropertyType toPropertyType(uint32_t t) noexcept
{
    return t <= static_cast<uint32_t>(PropertyType::Path) ? static_cast<PropertyType>(t) : PropertyType::Unknown;
}

std::optional<PropertyValue> fromRawValue(const oscairn_lv2_property_value& v)
{
    switch (v.type)
    {
    case 1: return v.bool_value;
    case 2: return v.int_value;
    case 3: return v.long_value;
    case 4: return v.float_value;
    case 5: return v.double_value;
    case 6: return copyString(v.text, v.text_len);
    case 7: return FilePath{copyString(v.text, v.text_len)};
    default: return std::nullopt;
    }
}

class RustLv2Host final : public PluginHost
{
    oscairn_lv2_host* host_;
    kick::clap::Descriptor descriptor_;
    std::vector<kick::clap::Parameter> parameters_;
    std::vector<kick::clap::Port> inputs_;
    std::vector<kick::clap::Port> outputs_;

public:
    explicit RustLv2Host(oscairn_lv2_host* host) : host_(host)
    {
        const oscairn_lv2_description to{
            this,
            [](void* c, const oscairn_lv2_descriptor* d) {
                auto& self = *static_cast<RustLv2Host*>(c);
                self.descriptor_ = {
                    copyString(d->path, d->path_len),
                    copyString(d->id, d->id_len),
                    copyString(d->name, d->name_len),
                    copyString(d->vendor, d->vendor_len),
                    copyString(d->version, d->version_len),
                    copyString(d->description, d->description_len),
                    {},
                    false,
                    {},
                    {},
                };
            },
            [](void* c, const char* f, size_t len) {
                static_cast<RustLv2Host*>(c)->descriptor_.features.push_back(copyString(f, len));
            },
            [](void* c, bool input, const oscairn_lv2_port* p) {
                auto& self = *static_cast<RustLv2Host*>(c);
                (input ? self.inputs_ : self.outputs_).push_back({p->id, copyString(p->name, p->name_len), p->channels, p->flags});
            },
            [](void* c, const oscairn_lv2_parameter* p) {
                static_cast<RustLv2Host*>(c)->parameters_.push_back({
                    p->id,
                    copyString(p->name, p->name_len),
                    copyString(p->module, p->module_len),
                    p->minimum,
                    p->maximum,
                    p->default_value,
                    p->flags,
                });
            },
        };
        rust_lv2_describe(host_, &to);
    }

    ~RustLv2Host() override { rust_lv2_free(host_); }
    RustLv2Host(const RustLv2Host&) = delete;
    RustLv2Host& operator=(const RustLv2Host&) = delete;

    void service() override { rust_lv2_service(host_); }

    std::vector<PropertyInfo> properties() const override
    {
        std::vector<PropertyInfo> out;
        rust_lv2_properties(host_, [](void* ctx, const oscairn_lv2_property_info* info) {
            static_cast<std::vector<PropertyInfo>*>(ctx)->push_back({
                copyString(info->uri, info->uri_len),
                copyString(info->name, info->name_len),
                toPropertyType(info->type),
                info->readable,
                info->writable,
            });
        }, &out);
        return out;
    }

    bool setProperty(const std::string& uri, const PropertyValue& value) override
    {
        oscairn_lv2_property_value raw{};
        std::visit([&](const auto& v) {
            using T = std::decay_t<decltype(v)>;
            if constexpr (std::is_same_v<T, bool>) { raw.type = 1; raw.bool_value = v; }
            else if constexpr (std::is_same_v<T, int32_t>) { raw.type = 2; raw.int_value = v; }
            else if constexpr (std::is_same_v<T, int64_t>) { raw.type = 3; raw.long_value = v; }
            else if constexpr (std::is_same_v<T, float>) { raw.type = 4; raw.float_value = v; }
            else if constexpr (std::is_same_v<T, double>) { raw.type = 5; raw.double_value = v; }
            else if constexpr (std::is_same_v<T, std::string>) { raw.type = 6; raw.text = v.data(); raw.text_len = v.size(); }
            else if constexpr (std::is_same_v<T, FilePath>) { raw.type = 7; raw.text = v.value.data(); raw.text_len = v.value.size(); }
        }, value);
        return rust_lv2_set_property(host_, uri.data(), uri.size(), &raw);
    }

    bool requestProperty(const std::string& uri) override
    {
        return rust_lv2_request_property(host_, uri.data(), uri.size());
    }

    std::optional<PropertyValue> propertyValue(const std::string& uri) const override
    {
        std::optional<PropertyValue> out;
        rust_lv2_property_value(host_, uri.data(), uri.size(), [](void* ctx, const oscairn_lv2_property_value* v) {
            if (v)
                *static_cast<std::optional<PropertyValue>*>(ctx) = fromRawValue(*v);
        }, &out);
        return out;
    }

    bool supportsState() const noexcept override { return rust_lv2_supports_state(host_); }

    void saveState(const std::string& directory) override
    {
        check(rust_lv2_save_state(host_, directory.data(), directory.size()));
    }

    void setAssets(kick::clap::AssetResolver* assets) noexcept override
    {
        if (!assets)
        {
            rust_lv2_set_assets(host_, nullptr);
            return;
        }
        const oscairn_lv2_assets table{assets, assetCreate, assetResolve};
        rust_lv2_set_assets(host_, &table);
    }

    std::vector<kick::clap::AssetReference> assetDependencies() const override
    {
        std::vector<kick::clap::AssetReference> out;
        rust_lv2_asset_dependencies(host_, [](void* ctx, const oscairn_lv2_asset* a) {
            static_cast<std::vector<kick::clap::AssetReference>*>(ctx)->push_back({
                copyString(a->library, a->library_len),
                copyString(a->path, a->path_len),
                copyString(a->sha256, a->sha256_len),
                a->optional,
            });
        }, &out);
        return out;
    }

    void loadState(const std::string& directory) override
    {
        check(rust_lv2_load_state(host_, directory.data(), directory.size()));
    }

    std::vector<PresetInfo> presets() override
    {
        std::vector<PresetInfo> out;
        rust_lv2_presets(host_, [](void* ctx, const char* uri, size_t uriLen, const char* name, size_t nameLen) {
            static_cast<std::vector<PresetInfo>*>(ctx)->push_back({copyString(uri, uriLen), copyString(name, nameLen)});
        }, &out);
        return out;
    }

    void loadPreset(const std::string& id) override
    {
        check(rust_lv2_load_preset(host_, id.data(), id.size()));
    }

    const kick::clap::Descriptor& descriptor() const noexcept override { return descriptor_; }
    const std::vector<kick::clap::Parameter>& parameters() const noexcept override { return parameters_; }

    std::vector<uint32_t> mainAudioPorts(bool input) const override
    {
        uint32_t ids[2]{};
        uint32_t count = 0;
        check(rust_lv2_main_audio_ports(host_, input, ids, &count));
        return std::vector<uint32_t>(ids, ids + count);
    }

    const std::vector<kick::clap::Port>& inputPorts() const noexcept override { return inputs_; }
    const std::vector<kick::clap::Port>& outputPorts() const noexcept override { return outputs_; }
    void panic() noexcept override { rust_lv2_panic(host_); }
    uint32_t noteInputPorts() const noexcept override { return rust_lv2_note_input_ports(host_); }
    uint32_t noteOutputPorts() const noexcept override { return rust_lv2_note_output_ports(host_); }
    double parameterValue(clap_id id) const noexcept override { return rust_lv2_parameter_value(host_, id); }

    std::string parameterText(clap_id id, double value) const override
    {
        std::string out;
        rust_lv2_parameter_text(host_, id, value, [](void* ctx, const char* text, size_t len) {
            static_cast<std::string*>(ctx)->assign(text, len);
        }, &out);
        return out;
    }

    bool setParameter(clap_id id, double value) noexcept override { return rust_lv2_set_parameter(host_, id, value); }
    bool parameterGesture(clap_id id, bool begin) noexcept override { return rust_lv2_parameter_gesture(host_, id, begin); }
    bool popOutput(kick::clap::Event&) noexcept override { return rust_lv2_pop_output(host_); }
    uint64_t outputEventDrops() const noexcept override { return rust_lv2_output_event_drops(host_); }
    const kick::clap::Event* outputEvents(uint32_t& count) const noexcept override { return rust_lv2_output_events(host_, &count); }

    kick::clap::Statistics statistics() const noexcept override
    {
        kick::clap::Statistics s{};
        rust_lv2_statistics(host_, &s);
        return s;
    }

    bool process(const float* const* inputs, uint32_t ni, float* const* outputs, uint32_t no, uint32_t frames,
                 const kick::clap::Event* events, uint32_t count, const clap_event_transport_t* transport) noexcept override
    {
        return rust_lv2_process(host_, inputs, ni, outputs, no, frames, events, count, transport);
    }
};
} // namespace

std::shared_ptr<PluginHost> loadLv2Plugin(const std::string& path, const std::string& id, double rate, uint32_t frames,
                                          ProcessingMode mode, Lv2BufferLimits limits)
{
    const oscairn_lv2_buffer_limits rawLimits{limits.defaultBytes, limits.maxPortBytes, limits.maxTotalBytes};
    auto* host = rust_lv2_new(path.c_str(), id.c_str(), rate, frames, mode == ProcessingMode::Offline, &rawLimits);
    if (!host)
        fail();
    return std::make_shared<RustLv2Host>(host);
}
} // namespace oscairn
