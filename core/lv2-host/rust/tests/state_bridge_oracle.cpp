// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ StateBridge (core/lv2-host/StateBridge.h) as a program reading a script from stdin, one
// command per line, and printing one result per line, so tests/state_bridge.rs can feed the same
// script through both and compare every line. Nothing opens a device or a plugin.
//
// The fake plugin's save/restore callbacks inspect the features the bridge passes, run the scripted
// store/retrieve/map operations, and return the scripted status. The fake AssetResolver and the
// original LV2_State_Map_Path print every call and return scripted results or throw, as the C++
// host's implementations do.

#include "StateBridge.h"
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <map>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

using oscairn::lv2::StateBridge;

namespace
{
void emit(const std::string& line) { std::cout << line << '\n'; }

std::string hex_bytes(const std::string& bytes)
{
    static const char* digits = "0123456789abcdef";
    std::string out;
    out.reserve(bytes.size() * 2);
    for (unsigned char byte : bytes)
    {
        out.push_back(digits[byte >> 4]);
        out.push_back(digits[byte & 15]);
    }
    return out;
}

std::string bstr(const std::string& bytes) { return std::to_string(bytes.size()) + ":" + hex_bytes(bytes); }
std::string bstr(const char* text) { return text ? bstr(std::string(text)) : "null"; }
std::string num(uint64_t value) { return std::to_string(value); }
std::string inum(int value) { return std::to_string(value); }
std::string flag(bool value) { return value ? "1" : "0"; }

std::string unhex(const std::string& hex)
{
    std::string out;
    out.reserve(hex.size() / 2);
    for (size_t at = 0; at + 1 < hex.size(); at += 2)
        out.push_back(static_cast<char>(std::stoul(hex.substr(at, 2), nullptr, 16)));
    return out;
}

std::string bytes_token(const std::string& token) { return token == "-" ? std::string() : unhex(token); }

enum class OrigMode { Prefix, Null };
enum class CreateMode { Ok, Echo, Fail, FailUnknown };
enum class ResolveMode { Ok, Mut, Fail, FailUnknown };

struct Op
{
    enum class Kind { Store, Retrieve, Abstract, Absolute } kind = Kind::Store;
    uint32_t key = 0, type = 0, flags = 0, mask = 0;
    std::string bytes;
    bool null = false;
};

struct Stored
{
    std::string bytes;
    uint32_t type = 0, flags = 0;
};

struct HostState
{
    std::map<uint32_t, Stored> values;
    int storeStatus = LV2_STATE_SUCCESS;
};

struct Driver;
struct FakeResolver final : kick::clap::AssetResolver
{
    Driver* driver = nullptr;
    kick::clap::AssetReference create(const std::string& path) override;
    std::string resolve(const std::string& library, const std::string& path, std::string& sha256) override;
};

struct Driver
{
    HostState host;
    FakeResolver resolver;
    std::map<std::string, kick::clap::AssetReference> table;
    std::unique_ptr<StateBridge> bridge;
    LilvInstance instance{};
    LV2_Descriptor baseDescriptor{};
    LV2_State_Interface pluginInterface{};
    LV2_State_Map_Path originalMap{};
    uint32_t marker = 0, pimplMarker = 0;
    int sentinel = 0;
    std::vector<Op> ops;
    int pluginSaveStatus = 0, pluginRestoreStatus = 0;
    OrigMode origAbstractMode = OrigMode::Prefix, origAbsoluteMode = OrigMode::Prefix;
    std::string origAbstractPrefix, origAbsolutePrefix;
    CreateMode createMode = CreateMode::Echo;
    std::string createLib = "lib", createPath, createMsg;
    std::string createSha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    bool createOptional = false;
    ResolveMode resolveMode = ResolveMode::Ok;
    std::string resolvePath, resolveSha, resolveMsg;
};

Driver* g = nullptr;

const void* originalExtension(const char*) { static int value = 0; return &value; }

kick::clap::AssetReference FakeResolver::create(const std::string& path)
{
    Driver& d = *driver;
    switch (d.createMode)
    {
        case CreateMode::Ok:
        {
            kick::clap::AssetReference ref{d.createLib, d.createPath, d.createSha, d.createOptional};
            emit("resolver create path=" + bstr(path) + " -> ok library=" + bstr(ref.library) + " path=" +
                 bstr(ref.path) + " sha256=" + bstr(ref.sha256) + " optional=" + flag(ref.optional));
            return ref;
        }
        case CreateMode::Echo:
        {
            kick::clap::AssetReference ref{d.createLib, path, d.createSha, d.createOptional};
            emit("resolver create path=" + bstr(path) + " -> ok library=" + bstr(ref.library) + " path=" +
                 bstr(ref.path) + " sha256=" + bstr(ref.sha256) + " optional=" + flag(ref.optional));
            return ref;
        }
        case CreateMode::Fail:
            emit("resolver create path=" + bstr(path) + " -> fail msg=" + bstr(d.createMsg));
            throw std::runtime_error(d.createMsg);
        case CreateMode::FailUnknown:
            emit("resolver create path=" + bstr(path) + " -> fail-unknown");
            throw 42;
    }
    return {};
}

std::string FakeResolver::resolve(const std::string& library, const std::string& path, std::string& sha256)
{
    Driver& d = *driver;
    const std::string before = sha256;
    const std::string prefix = "resolver resolve library=" + bstr(library) + " path=" + bstr(path) + " sha256=" + bstr(before);
    switch (d.resolveMode)
    {
        case ResolveMode::Ok:
            emit(prefix + " -> ok path=" + bstr(d.resolvePath));
            return d.resolvePath;
        case ResolveMode::Mut:
            sha256 = d.resolveSha;
            emit(prefix + " -> ok path=" + bstr(d.resolvePath) + " sha256=" + bstr(sha256));
            return d.resolvePath;
        case ResolveMode::Fail:
            emit(prefix + " -> fail msg=" + bstr(d.resolveMsg));
            throw std::runtime_error(d.resolveMsg);
        case ResolveMode::FailUnknown:
            emit(prefix + " -> fail-unknown");
            throw 42;
    }
    return {};
}

char* originalAbstract(void* handle, const char* path)
{
    Driver& d = *static_cast<Driver*>(handle);
    if (!path || d.origAbstractMode == OrigMode::Null)
    {
        emit(std::string("orig abstract input=") + (path ? bstr(path) : "null") + " -> null");
        return nullptr;
    }
    const std::string result = d.origAbstractPrefix + path;
    emit("orig abstract input=" + bstr(path) + " -> " + bstr(result));
    return ::strdup(result.c_str());
}

char* originalAbsolute(void* handle, const char* path)
{
    Driver& d = *static_cast<Driver*>(handle);
    if (!path || d.origAbsoluteMode == OrigMode::Null)
    {
        emit(std::string("orig absolute input=") + (path ? bstr(path) : "null") + " -> null");
        return nullptr;
    }
    const std::string result = d.origAbsolutePrefix + path;
    emit("orig absolute input=" + bstr(path) + " -> " + bstr(result));
    return ::strdup(result.c_str());
}

LV2_State_Status hostStore(void* context, uint32_t key, const void* value, size_t size, uint32_t type, uint32_t flags)
{
    auto& host = *static_cast<HostState*>(context);
    std::string bytes;
    if (value) bytes.assign(static_cast<const char*>(value), size);
    const int status = host.storeStatus;
    emit("host-store key=" + num(key) + " type=" + num(type) + " flags=" + num(flags) + " value=" +
         (value ? bstr(bytes) : "null") + " status=" + inum(status));
    host.values[key] = Stored{bytes, type, flags};
    return static_cast<LV2_State_Status>(status);
}

const void* hostRetrieve(void* context, uint32_t key, size_t* size, uint32_t* type, uint32_t* flags)
{
    auto& host = *static_cast<HostState*>(context);
    const auto found = host.values.find(key);
    emit("host-retrieve key=" + num(key) + " found=" + flag(found != host.values.end()));
    if (found == host.values.end()) return nullptr;
    if (size) *size = found->second.bytes.size();
    if (type) *type = found->second.type;
    if (flags) *flags = found->second.flags;
    static const char empty = 0;
    return found->second.bytes.empty() ? &empty : found->second.bytes.data();
}

const LV2_Feature* findMapFeature(const LV2_Feature* const* features)
{
    if (!features) return nullptr;
    for (auto f = features; *f; ++f)
        if ((*f)->URI && !std::strcmp((*f)->URI, LV2_STATE__mapPath)) return *f;
    return nullptr;
}

void printFeatures(Driver& d, const LV2_Feature* const* features)
{
    if (!features) return;
    uint64_t index = 0;
    for (auto f = features; *f; ++f, ++index)
    {
        const LV2_Feature* feature = *f;
        const char* kind = "other";
        if (!feature->data) kind = "null";
        else if (feature->data == &d.originalMap) kind = "original-map";
        else if (feature->data == &d.sentinel) kind = "sentinel";
        else if (feature->URI && !std::strcmp(feature->URI, LV2_STATE__mapPath)) kind = "replacement";
        emit("feature idx=" + num(index) + " uri=" + (feature->URI ? bstr(feature->URI) : "null") + " data=" + kind);
    }
}

void executeOp(Driver& d, const Op& op, const LV2_Feature* const* features, LV2_State_Store_Function store,
               LV2_State_Retrieve_Function retrieve, LV2_State_Handle context)
{
    static const char empty = 0;
    switch (op.kind)
    {
        case Op::Kind::Store:
        {
            if (!store) { emit("op store no-callback"); break; }
            const void* value = op.null ? nullptr : (op.bytes.empty() ? &empty : op.bytes.data());
            const LV2_State_Status status = store(context, op.key, value, op.bytes.size(), op.type, op.flags);
            emit("op store key=" + num(op.key) + " -> " + inum(static_cast<int>(status)));
            break;
        }
        case Op::Kind::Retrieve:
        {
            if (!retrieve) { emit("op retrieve no-callback"); break; }
            size_t size = 0xdeadbeefULL;
            uint32_t type = 0xfeedfaceU, flags = 0xcafebabeU;
            size_t* sizePtr = (op.mask & 1) ? &size : nullptr;
            uint32_t* typePtr = (op.mask & 2) ? &type : nullptr;
            uint32_t* flagsPtr = (op.mask & 4) ? &flags : nullptr;
            const void* value = retrieve(context, op.key, sizePtr, typePtr, flagsPtr);
            std::string valueText = "null";
            if (value)
            {
                if (sizePtr) valueText = bstr(std::string(static_cast<const char*>(value), size));
                else valueText = "nonnull";
            }
            emit("op retrieve key=" + num(op.key) + " mask=" + num(op.mask) + " -> " + valueText + " size=" +
                 (sizePtr ? num(size) : "-") + " type=" + (typePtr ? num(type) : "-") + " flags=" +
                 (flagsPtr ? num(flags) : "-"));
            break;
        }
        case Op::Kind::Abstract:
        case Op::Kind::Absolute:
        {
            const bool abstract = op.kind == Op::Kind::Abstract;
            const std::string name = abstract ? "abstract" : "absolute";
            const std::string pathText = op.null ? "null" : bstr(op.bytes);
            const LV2_Feature* map = findMapFeature(features);
            if (!map) { emit("op " + name + " path=" + pathText + " -> nofeature"); break; }
            const auto* paths = static_cast<const LV2_State_Map_Path*>(map->data);
            if (!paths) { emit("op " + name + " path=" + pathText + " -> nomap"); break; }
            const auto callback = abstract ? paths->abstract_path : paths->absolute_path;
            if (!callback) { emit("op " + name + " path=" + pathText + " -> nocallback"); break; }
            const char* path = op.null ? nullptr : op.bytes.c_str();
            char* result = callback(paths->handle, path);
            std::string resultText = "null";
            if (result)
            {
                resultText = bstr(result);
                std::free(result);
            }
            emit("op " + name + " path=" + pathText + " -> " + resultText);
            break;
        }
    }
}

LV2_State_Status pluginSave(LV2_Handle handle, LV2_State_Store_Function store, LV2_State_Handle context,
                            uint32_t flags, const LV2_Feature* const* features)
{
    Driver& d = *g;
    emit("plugin-save handle=" + flag(handle == &d.marker) + " flags=" + num(flags) + " features-null=" + flag(!features));
    printFeatures(d, features);
    std::vector<Op> ops;
    ops.swap(d.ops);
    for (const auto& op : ops) executeOp(d, op, features, store, nullptr, context);
    return static_cast<LV2_State_Status>(d.pluginSaveStatus);
}

LV2_State_Status pluginRestore(LV2_Handle handle, LV2_State_Retrieve_Function retrieve, LV2_State_Handle context,
                               uint32_t flags, const LV2_Feature* const* features)
{
    Driver& d = *g;
    emit("plugin-restore handle=" + flag(handle == &d.marker) + " flags=" + num(flags) + " features-null=" + flag(!features));
    printFeatures(d, features);
    std::vector<Op> ops;
    ops.swap(d.ops);
    for (const auto& op : ops) executeOp(d, op, features, nullptr, retrieve, context);
    return static_cast<LV2_State_Status>(d.pluginRestoreStatus);
}

void reset(Driver& d)
{
    d.bridge = std::make_unique<StateBridge>(&d.instance, &d.pluginInterface);
    d.table.clear();
    d.host.values.clear();
    d.host.storeStatus = 0;
    d.ops.clear();
    d.pluginSaveStatus = 0;
    d.pluginRestoreStatus = 0;
    d.origAbstractMode = OrigMode::Prefix;
    d.origAbstractPrefix.clear();
    d.origAbsoluteMode = OrigMode::Prefix;
    d.origAbsolutePrefix.clear();
    d.createMode = CreateMode::Echo;
    d.createLib = "lib";
    d.createPath.clear();
    d.createSha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    d.createMsg.clear();
    d.createOptional = false;
    d.resolveMode = ResolveMode::Ok;
    d.resolvePath.clear();
    d.resolveSha.clear();
    d.resolveMsg.clear();
}

struct Features
{
    std::vector<LV2_Feature> storage;
    std::vector<const LV2_Feature*> pointers;
    bool null = false;

    const LV2_Feature* const* data() const { return null ? nullptr : pointers.data(); }
};

Features buildFeatures(Driver& d, const std::string& spec)
{
    Features features;
    if (spec == "null")
    {
        features.null = true;
        return features;
    }
    if (spec != "none")
    {
        std::istringstream parts(spec);
        std::string part;
        while (std::getline(parts, part, ','))
        {
            LV2_Feature feature{};
            if (part == "map") { feature.URI = LV2_STATE__mapPath; feature.data = &d.originalMap; }
            else if (part == "mapnull") { feature.URI = LV2_STATE__mapPath; feature.data = nullptr; }
            else if (part == "unknown") { feature.URI = "urn:oscairn:test:unknown"; feature.data = &d.sentinel; }
            else if (part == "unknownnull") { feature.URI = "urn:oscairn:test:unknown"; feature.data = nullptr; }
            features.storage.push_back(feature);
        }
    }
    for (auto& feature : features.storage) features.pointers.push_back(&feature);
    features.pointers.push_back(nullptr);
    return features;
}

uint32_t u32(const std::string& token) { return static_cast<uint32_t>(std::stoull(token)); }
}

int main()
{
    Driver d;
    d.resolver.driver = &d;
    d.baseDescriptor.URI = "urn:oscairn:test:plugin";
    d.baseDescriptor.extension_data = originalExtension;
    d.instance.lv2_descriptor = &d.baseDescriptor;
    d.instance.lv2_handle = &d.marker;
    d.instance.pimpl = &d.pimplMarker;
    d.pluginInterface.save = pluginSave;
    d.pluginInterface.restore = pluginRestore;
    d.originalMap.handle = &d;
    d.originalMap.abstract_path = originalAbstract;
    d.originalMap.absolute_path = originalAbsolute;
    g = &d;

    std::string line;
    while (std::getline(std::cin, line))
    {
        std::istringstream in(line);
        std::string command;
        if (!(in >> command)) continue;
        if (command == "reset") reset(d);
        else if (command == "directory")
        {
            std::string token; in >> token;
            d.bridge->directory = bytes_token(token);
        }
        else if (command == "assets")
        {
            std::string mode; in >> mode;
            if (mode == "none") { d.bridge->assets = nullptr; d.bridge->table = nullptr; }
            else if (mode == "both") { d.bridge->assets = &d.resolver; d.bridge->table = &d.table; }
            else if (mode == "resolver") { d.bridge->assets = &d.resolver; d.bridge->table = nullptr; }
            else if (mode == "table") { d.bridge->assets = nullptr; d.bridge->table = &d.table; }
        }
        else if (command == "asset-table")
        {
            std::string key, library, path, sha, optional;
            in >> key >> library >> path >> sha >> optional;
            d.table[bytes_token(key)] = kick::clap::AssetReference{bytes_token(library), bytes_token(path), bytes_token(sha), optional == "1"};
        }
        else if (command == "asset-table-clear") d.table.clear();
        else if (command == "resolver-create")
        {
            std::string mode; in >> mode;
            if (mode == "ok")
            {
                std::string library, path, sha, optional;
                in >> library >> path >> sha >> optional;
                d.createMode = CreateMode::Ok;
                d.createLib = bytes_token(library);
                d.createPath = bytes_token(path);
                d.createSha = bytes_token(sha);
                d.createOptional = optional == "1";
            }
            else if (mode == "echo")
            {
                std::string library, sha, optional;
                in >> library >> sha >> optional;
                d.createMode = CreateMode::Echo;
                d.createLib = bytes_token(library);
                d.createSha = bytes_token(sha);
                d.createOptional = optional == "1";
            }
            else if (mode == "fail")
            {
                std::string message; in >> message;
                d.createMode = CreateMode::Fail;
                d.createMsg = bytes_token(message);
            }
            else if (mode == "fail-unknown") d.createMode = CreateMode::FailUnknown;
        }
        else if (command == "resolver-resolve")
        {
            std::string mode; in >> mode;
            if (mode == "ok")
            {
                std::string path; in >> path;
                d.resolveMode = ResolveMode::Ok;
                d.resolvePath = bytes_token(path);
            }
            else if (mode == "mut")
            {
                std::string path, sha; in >> path >> sha;
                d.resolveMode = ResolveMode::Mut;
                d.resolvePath = bytes_token(path);
                d.resolveSha = bytes_token(sha);
            }
            else if (mode == "fail")
            {
                std::string message; in >> message;
                d.resolveMode = ResolveMode::Fail;
                d.resolveMsg = bytes_token(message);
            }
            else if (mode == "fail-unknown") d.resolveMode = ResolveMode::FailUnknown;
        }
        else if (command == "orig-abstract")
        {
            std::string mode; in >> mode;
            if (mode == "prefix")
            {
                std::string prefix; in >> prefix;
                d.origAbstractMode = OrigMode::Prefix;
                d.origAbstractPrefix = bytes_token(prefix);
            }
            else if (mode == "null") d.origAbstractMode = OrigMode::Null;
        }
        else if (command == "orig-absolute")
        {
            std::string mode; in >> mode;
            if (mode == "prefix")
            {
                std::string prefix; in >> prefix;
                d.origAbsoluteMode = OrigMode::Prefix;
                d.origAbsolutePrefix = bytes_token(prefix);
            }
            else if (mode == "null") d.origAbsoluteMode = OrigMode::Null;
        }
        else if (command == "op")
        {
            std::string kind; in >> kind;
            Op op;
            if (kind == "store")
            {
                std::string value;
                in >> op.key >> op.type >> op.flags >> value;
                op.kind = Op::Kind::Store;
                if (value == "null") op.null = true;
                else { op.null = false; op.bytes = bytes_token(value); }
            }
            else if (kind == "retrieve")
            {
                op.kind = Op::Kind::Retrieve;
                in >> op.key >> op.mask;
            }
            else if (kind == "abstract")
            {
                std::string path; in >> path;
                op.kind = Op::Kind::Abstract;
                op.bytes = bytes_token(path);
            }
            else if (kind == "abstract-null") op.kind = Op::Kind::Abstract, op.null = true;
            else if (kind == "absolute")
            {
                std::string path; in >> path;
                op.kind = Op::Kind::Absolute;
                op.bytes = bytes_token(path);
            }
            else if (kind == "absolute-null") op.kind = Op::Kind::Absolute, op.null = true;
            d.ops.push_back(op);
        }
        else if (command == "ops-clear") d.ops.clear();
        else if (command == "plugin-save-status") { int status; in >> status; d.pluginSaveStatus = status; }
        else if (command == "plugin-restore-status") { int status; in >> status; d.pluginRestoreStatus = status; }
        else if (command == "store-status") { in >> d.host.storeStatus; }
        else if (command == "save" || command == "restore")
        {
            std::string flagsToken, spec;
            in >> flagsToken >> spec;
            const uint32_t flags = u32(flagsToken);
            Features features = buildFeatures(d, spec);
            if (command == "save")
            {
                const LV2_State_Status result = StateBridge::save(d.bridge.get(), hostStore, &d.host, flags, features.data());
                emit("save result=" + inum(static_cast<int>(result)));
            }
            else
            {
                const LV2_State_Status result = StateBridge::restore(d.bridge.get(), hostRetrieve, &d.host, flags, features.data());
                emit("restore result=" + inum(static_cast<int>(result)));
            }
        }
        else if (command == "host")
        {
            for (const auto& [key, stored] : d.host.values)
                emit("host key=" + num(key) + " type=" + num(stored.type) + " flags=" + num(stored.flags) + " value=" + bstr(stored.bytes));
        }
        else if (command == "host-clear") d.host.values.clear();
        else if (command == "report")
        {
            emit("report status=" + inum(static_cast<int>(d.bridge->status)) + " missing=" + flag(d.bridge->missingPath) +
                 " assetError=" + bstr(d.bridge->assetError) + " originalPaths=" + flag(d.bridge->originalPaths != nullptr) +
                 " directory=" + bstr(d.bridge->directory) + " assets=" + flag(d.bridge->assets != nullptr) +
                 " table=" + flag(d.bridge->table != nullptr));
        }
        else if (command == "table")
        {
            for (const auto& [name, ref] : d.table)
                emit("table name=" + bstr(name) + " library=" + bstr(ref.library) + " path=" + bstr(ref.path) +
                     " sha256=" + bstr(ref.sha256) + " optional=" + flag(ref.optional));
        }
        else if (command == "proxy")
        {
            const auto& proxy = d.bridge->proxy;
            emit("proxy handle=" + flag(proxy.lv2_handle == d.bridge.get()) +
                 " descriptor=" + flag(proxy.lv2_descriptor == &d.bridge->descriptor) +
                 " pimpl=" + flag(proxy.pimpl == d.instance.pimpl) +
                 " uri=" + bstr(proxy.lv2_descriptor ? proxy.lv2_descriptor->URI : nullptr));
        }
        else if (command == "ext")
        {
            std::string token; in >> token;
            const std::string uri = bytes_token(token);
            const void* fromDescriptor = d.bridge->descriptor.extension_data ? d.bridge->descriptor.extension_data(uri.c_str()) : nullptr;
            const void* fromProxy = d.bridge->proxy.lv2_descriptor->extension_data ? d.bridge->proxy.lv2_descriptor->extension_data(uri.c_str()) : nullptr;
            emit("ext uri=" + bstr(uri) + " descriptor=" + flag(fromDescriptor != nullptr) + " proxy=" + flag(fromProxy != nullptr) +
                 " callbacks=" + flag(fromDescriptor == &StateBridge::callbacks && fromProxy == &StateBridge::callbacks));
        }
    }
    return 0;
}
