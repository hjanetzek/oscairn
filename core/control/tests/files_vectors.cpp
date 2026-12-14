// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0049 step 2: the file readers' recorded vectors. Each case is a document (a fixture the
// tests build, or one generated from it: every value replaced, removed, given twice or given an
// unknown neighbor, and hostile text: bad UTF-8, deep nesting, over every size limit) read by the
// C++ reader, and what it read, or its error, written out whole. The Rust port reads the same
// cases and must give the same bytes (core/control/rust/tests/files_vectors.rs), so the vectors
// stay as the C++'s behavior once its readers are deleted.
//
// oscairn-files-vectors-test <folder>: checks the vectors in <folder> are what the C++ gives now.
// --record <folder>: writes them.
#include "oscairn/item_types.h"
#include "oscairn/library.h"
#include "oscairn/setlist.h"
#include "oscairn/signing.h"
#include "sheredom/json.h"
#include "../src/JsonInput.h"
#include <cstdio>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <functional>
#include <memory>
#include <random>
#include <set>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>
#ifdef _WIN32
#include "../src/local_transport.h" // writePrivateFile
#else
#include <fcntl.h>
#include <unistd.h>
#endif

using namespace oscairn;
namespace fs = std::filesystem;

namespace
{
    using V = const json_value_s*;

    // ---- the cases' documents

    std::string performanceDocument()
    {
        return R"({"format":"oscairn.performance","version":13,"info":{"id":"5f2b9c0d1e3a4b67","name":"Bass Split","description":"Left hand bass, right hand piano","tags":["split","Live"],"color":"#E5484D","revision":"3","parent":"2","hash":"","origin":null},)"
               R"("tempo":120,"nodes":[{"id":1,"plugin":"org.oscairn.sampler","name":"Piano"}],"parts":[{"name":"Bass","zone":{"low":0,"high":59}}]})";
    }
    std::string soundDocument()
    {
        return R"({"format":"oscairn.sound","version":8,"info":{"id":"0123456789abcdef","name":"Warm Pad","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":{"library":"org.example.pads","item":"fedcba9876543210","hash":"00ff"}},"plugin":"org.oscairn.va","state":"AAEC"})";
    }
    std::string setlistDocument()
    {
        return R"({"format":"oscairn.setlist","version":2,"info":{"id":"7d0c5e2a9b13f4c8","name":"Hand","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null},)" "\n"
               R"( "display": {"mode": "list", "columns": 4, "rows": 3},)" "\n"
               R"( "pages": [{"name": "Set", "slots": [{"id": "5f2b9c0d1e3a4b67", "name": "Bass Split", "color": "", "label": ""}, null, {"id": "", "name": "CP80", "color": "", "label": "Placeholder"}, {"id": "feedfacefeedface", "name": "Missing", "color": "#00aa00", "label": ""}]}]})" "\n";
    }
    std::string gridSetlist()
    {
        return R"({"format":"oscairn.setlist","version":2,"info":{"id":"aa00bb11cc22dd33","name":"Tour 2026","description":"Two sets","tags":["tour"],"color":"#123abc","revision":"7","parent":"6","hash":"","origin":{"library":"org.example.sets","item":"aa00bb11cc22dd33","hash":"beef"}},)"
               R"("display":{"mode":"grid","columns":2,"rows":2},"pages":[{"name":"First","slots":[{"id":"1111111111111111","name":"Open","color":"","label":"1"},{"id":"2222222222222222","name":"Ballad","color":"","label":""},{"id":"1111111111111111","name":"Open again","color":"","label":""}]},{"name":"Encore","slots":[]}]})";
    }
    std::string version1Setlist()
    {
        return R"({"format":"oscairn.setlist","version":1,"name":"Old","display":{"mode":"grid","columns":2,"rows":1},"entries":[{"id":"aaaaaaaaaaaaaaaa","name":"One","color":"#e5484d"},{"id":"bbbbbbbbbbbbbbbb","name":"Two","color":""},{"id":"cccccccccccccccc","name":"Three","color":""}]})";
    }
    std::vector<std::string> typeManifests()
    {
        return {
            R"({"format":"oscairn.type","version":1,"id":"org.example.pattern","name":"Pattern","plural":"Patterns","recognize":{"folder":".opattern","document":"pattern.json","format":"org.example.pattern","version":1},"storage":"managed","folder":"Patterns","identity":"id","fields":[{"id":"steps","name":"Steps","facet":true}]})",
            // core/control/types/org.oscairn.sample-types/sample.json
            R"({"format": "oscairn.type", "version": 1, "id": "org.oscairn.sample-types.sample", "name": "Sample", "plural": "Samples",)" "\n"
            R"( "recognize": {"extensions": [".osp"]}, "storage": "content", "folder": "Samples", "identity": "content", "handler": "sample", "fields": []})" "\n",
            R"({"format":"oscairn.type","version":1,"id":"org.example.recordings","name":"Recording","plural":"Recordings","recognize":{"extensions":[".wav",".flac"]},"storage":"in-place","folder":"Recordings","identity":"payload","extractor":"audio","fields":[{"id":"length","name":"Length"},{"id":"key","name":"Key","facet":false}]})",
        };
    }

    // ---- generated cases: one value of a document changed, by a JSON writer over sheredom's tree

    size_t count(V v)
    {
        size_t n = 1;
        if(v->type == json_type_object) for(auto* e = static_cast<const json_object_s*>(v->payload)->start; e; e = e->next) n += count(e->value);
        if(v->type == json_type_array) for(auto* e = static_cast<const json_array_s*>(v->payload)->start; e; e = e->next) n += count(e->value);
        return n;
    }
    // What becomes of the value numbered `target` (in document order): replaced by one of these, or
    // as a member removed, given twice (null first), or as an object given a member no format has.
    const char* const replacements[] = {"null", "\"x\"", "9", "-1", "[]", "{}", "true", "\"\\u0000\""};
    enum { removed = 100, twice, neighbor, longText };
    void emit(V v, std::string& out, size_t& index, size_t target, int change)
    {
        const size_t mine = index++;
        if(mine == target && change < removed) { out += replacements[change]; index += count(v) - 1; return; }
        if(mine == target && change == longText) { out += '"' + std::string(255, 'a') + "\xc3\xa9\""; index += count(v) - 1; return; }
        switch(v->type)
        {
        case json_type_string: { const auto* s = static_cast<const json_string_s*>(v->payload); out += detail::quote({s->string, s->string_size}); break; }
        case json_type_number: { const auto* n = static_cast<const json_number_s*>(v->payload); out.append(n->number, n->number_size); break; }
        case json_type_true: out += "true"; break;
        case json_type_false: out += "false"; break;
        case json_type_null: out += "null"; break;
        case json_type_array:
        {
            out += '[';
            bool first = true;
            for(auto* e = static_cast<const json_array_s*>(v->payload)->start; e; e = e->next) { if(!first) out += ','; first = false; emit(e->value, out, index, target, change); }
            out += ']';
            break;
        }
        case json_type_object:
        {
            out += '{';
            bool first = true;
            for(auto* e = static_cast<const json_object_s*>(v->payload)->start; e; e = e->next)
            {
                const auto name = detail::quote({e->name->string, e->name->string_size});
                if(index == target && change == removed) { index += count(e->value); continue; }
                if(!first) out += ',';
                first = false;
                if(index == target && change == twice) out += name + ":null,";
                out += name + ':';
                emit(e->value, out, index, target, change);
            }
            if(mine == target && change == neighbor) out += std::string(first ? "" : ",") + "\"zz\":1";
            out += '}';
            break;
        }
        }
    }
    // A seed's mutations: each (target, change) whose text is new, so the vectors can name them
    // instead of holding their text (the Rust test makes the same text from the seed).
    struct Mutation { size_t target; int change; std::string text; };
    const int changes[] = {0, 1, 2, 3, 4, 5, 6, 7, removed, twice, neighbor, longText};
    std::vector<Mutation> mutations(const std::string& seed)
    {
        const std::unique_ptr<json_value_s, decltype(&std::free)> doc{json_parse(seed.data(), seed.size()), &std::free};
        if(!doc) throw std::logic_error("a seed that is not JSON");
        std::vector<Mutation> out;
        std::set<std::string> seen{seed};
        const size_t n = count(doc.get());
        for(size_t target = 0; target < n; ++target)
            for(int change : changes)
            {
                std::string text;
                size_t index = 0;
                emit(doc.get(), text, index, target, change);
                if(seen.insert(text).second) out.push_back({target, change, std::move(text)});
            }
        return out;
    }
    // Hostile text around any document: cut short, bad UTF-8, nesting, a byte-order mark, not an object.
    std::vector<std::string> hostile(const std::string& seed)
    {
        std::vector<std::string> out = {"", " ", "[]", "null", "{", "{}", "\"oscairn\"", "\xef\xbb\xbf" + seed};
        for(size_t at = 1; at < 8; ++at) out.push_back(seed.substr(0, seed.size() * at / 8));
        const auto brace = seed.find('{', 1);
        out.push_back(seed.substr(0, brace) + std::string(40, '[') + std::string(40, ']') + "," + seed.substr(brace));
        out.push_back(seed.substr(0, brace) + std::string(7, '[') + std::string(7, ']') + "," + seed.substr(brace));
        if(const auto quote = seed.find("\":\"", seed.find("\"name\"")); quote != std::string::npos)
            for(const char* bytes : {"\xff", "\xc3", "\xed\xa0\x80", "\x01", "\\ud800", "\\udc00x", "\\ud83d\\ude00", "\xf0\x9f\x98\x80"})
                out.push_back(seed.substr(0, quote + 3) + bytes + seed.substr(quote + 3));
        return out;
    }

    // ---- what the C++ reads, written out whole

    std::string typeDump(const ItemType& t)
    {
        std::string fields, extensions;
        for(const auto& f : t.fields) fields += std::string(fields.empty() ? "" : ",") + "{\"id\":" + detail::quote(f.id) + ",\"name\":" + detail::quote(f.name) + ",\"facet\":" + (f.facet ? "true" : "false") + '}';
        for(const auto& x : t.extensions) extensions += std::string(extensions.empty() ? "" : ",") + detail::quote(x);
        return "{\"id\":" + detail::quote(t.id) + ",\"name\":" + detail::quote(t.name) + ",\"plural\":" + detail::quote(t.plural) + ",\"suffix\":" + detail::quote(t.suffix) +
               ",\"document\":" + detail::quote(t.document) + ",\"format\":" + detail::quote(t.format) + ",\"version\":" + std::to_string(t.version) + ",\"extensions\":[" + extensions +
               "],\"storage\":" + detail::quote(t.storage) + ",\"folder\":" + detail::quote(t.folder) + ",\"identity\":" + detail::quote(t.identity) + ",\"fields\":[" + fields +
               "],\"owner\":" + detail::quote(t.owner) + ",\"extractor\":" + detail::quote(t.extractor) + ",\"handler\":" + detail::quote(t.handler) + ",\"kind\":" + detail::quote(t.kind()) +
               ",\"indexed\":" + (t.indexed() ? "true" : "false") + ",\"inPlace\":" + (t.inPlace() ? "true" : "false") + '}';
    }
    std::string attempt(const std::function<std::string()>& f)
    {
        try { return f(); }
        catch(const std::exception& e) { return std::string("error: ") + e.what(); }
    }
    std::string join(const std::vector<std::string>& ids)
    {
        std::string out;
        for(const auto& id : ids) out += (out.empty() ? "" : ",") + id;
        return out;
    }

    // A case: its text whole, or the seed it is a mutation of (seed, target, change).
    struct Case { std::string op, format, in; size_t pad = 0; bool needId = true; std::string seed = {}; size_t target = 0; int change = -1; };

    fs::path scratch;
    std::string slurp(const fs::path& f) { std::ifstream in(f, std::ios::binary); std::ostringstream s; s << in.rdbuf(); return s.str(); }
    void put(const fs::path& f, const std::string& text) { fs::create_directories(f.parent_path()); std::ofstream(f, std::ios::binary) << text; }
    // A file only this user may read, as a key must be.
    void privateFile(const fs::path& f, const std::string& text)
    {
#ifdef _WIN32
        if(local::writePrivateFile(f.wstring(), text) <= 0) throw std::logic_error("cannot write " + f.string());
#else
        const int fd = ::open(f.c_str(), O_WRONLY | O_CREAT | O_EXCL, 0600);
        if(fd < 0 || ::write(fd, text.data(), text.size()) != ssize_t(text.size())) throw std::logic_error("cannot write " + f.string());
        ::close(fd);
#endif
    }
    std::string hex(const std::string& s)
    {
        constexpr char digits[] = "0123456789abcdef";
        std::string out;
        for(unsigned char c : s) { out += digits[c >> 4]; out += digits[c & 15]; }
        return out;
    }
    // The scratch folder's path is the machine's: written as <dir>, with forward slashes.
    std::string placeless(std::string text)
    {
        auto dir = scratch.string();
        for(size_t at; (at = text.find(dir)) != std::string::npos;)
        {
            text.replace(at, dir.size(), "<dir>");
#ifdef _WIN32
            for(size_t i = at; i < text.size() && text[i] != '\n'; ++i) if(text[i] == '\\') text[i] = '/';
#endif
        }
        return text;
    }

    std::string run(const Case& c)
    {
        const std::string in = c.in + std::string(c.pad, ' ');
        if(c.op == "type")
            return attempt([&] {
                const auto t = readItemType(in);
                const auto dot = t.id.rfind('.');
                const auto owner = t.id.substr(0, dot);
                auto added = t;
                if(added.owner.empty()) added.owner = "test"; // so it can be removed again
                const auto add = attempt([&] { addItemType(added); removeItemType(added.id); return std::string("added"); });
                return typeDump(t) + "\nadd: " + add + "\ndeclared by " + owner + ": " + attempt([&] { return typeDump(readDeclaredType(in, owner)); });
            });
        if(c.op == "info") return attempt([&] { return infoJson(readInfo(std::string_view(in), c.format, c.needId)); });
        if(c.op == "setlist")
            return attempt([&] { const auto s = readSetlist(in); return setlistJson(s) + "\n" + join(setlistPerformances(s)); });
        if(c.op == "setlist1")
            return attempt([&] { const auto s = setlistFromVersion1(in); return setlistJson(s) + "\n" + join(setlistPerformances(s)); });
        if(c.op == "setlistWrite")
        {
            const auto folder = scratch / "Write.osetlist";
            fs::remove_all(folder);
            fs::create_directories(folder / "nodes" / "a");
            put(folder / "nodes" / "a" / "b.bin", "one");
            put(folder / "nodes" / "a-b.bin", "two");
            return placeless(attempt([&] { const auto info = writeSetlist(folder, readSetlist(in)); return infoJson(info) + "\n" + slurp(folder / "setlist.json"); }));
        }
        if(c.op == "file")
        {
            // A document file: its info read, its content hash, and the file after its info is written over.
            const auto folder = scratch / "File.oscairn";
            fs::remove_all(folder);
            put(folder / "performance.json", in);
            put(folder / "nodes" / "a" / "b.bin", "one");
            put(folder / "nodes" / "a-b.bin", "two");
            put(folder / "nodes" / "c.txt", "three");
            const auto file = folder / "performance.json";
            Control::PerformanceInfo info;
            info.id = "0000000000000001"; info.name = "Written \"over\"\n"; info.tags = {"a", "b"}; info.hash = "h";
            std::string out = attempt([&] { return infoJson(readInfo(file, c.format)); }) + "\n" + attempt([&] { return contentHash(file); }) + "\n";
            out += attempt([&] { writeInfo(file, info); return slurp(file); });
            return placeless(out);
        }
        if(c.op == "sign")
        {
            // A key from its seed (format), its ID, the signed messages, a signature over the text and checks of it.
            const auto keyFile = scratch / "sign.key";
            fs::remove(keyFile);
            privateFile(keyFile, "oscairn-key-1\n" + c.format + "\n");
            const auto key = signing::loadKey(keyFile);
            const auto s = signing::Signature{key.publicKey, signing::sign(key, in)};
            auto flipped = [&](size_t at) { auto t = s; t.signature[at] = t.signature[at] == '0' ? '1' : '0'; return t; };
            std::string out = key.publicKey + "\n" + signing::keyId(key.publicKey) + "\n" + s.signature + "\n" + hex(signing::buildMessage(in, "id", "1.0", "linux-x86_64", "digest")) + "\n" +
                              hex(signing::archiveMessage(in)) + "\n" + hex(signing::itemMessage(in)) + "\n" + hex(signing::indexMessage(in)) + "\n";
            for(const auto& [t, message] : std::vector<std::pair<signing::Signature, std::string>>{{s, in}, {s, in + "x"}, {flipped(0), in}, {flipped(63), in}, {flipped(64), in}, {flipped(127), in},
                                                                                                 {{s.key, s.signature + "00"}, in}, {{s.key.substr(2), s.signature}, in}})
                out += signing::verify(t, message) ? '1' : '0';
            return out;
        }
        if(c.op == "verify")
        {
            // "<key> <signature> <message>": a signature made elsewhere, checked.
            const auto a = in.find(' '), b = in.find(' ', a + 1);
            return signing::verify({in.substr(0, a), in.substr(a + 1, b - a - 1)}, in.substr(b + 1)) ? "1" : "0";
        }
        if(c.op == "sigfile")
        {
            // A .sig file read, and the list written again.
            const auto file = scratch / "Synth.clap.sig", again = scratch / "again.sig";
            fs::remove(file);
            fs::remove(again);
            put(file, in);
            return placeless(attempt([&] {
                const auto list = signing::readSignatures(file);
                signing::writeSignatures(again, list);
                return slurp(again);
            }));
        }
        if(c.op == "keyfile")
        {
            // A key file, made readable only by the user: its public key, or why it is refused.
            const auto file = scratch / "Keys" / "author.key";
            fs::remove_all(file.parent_path());
            fs::create_directories(file.parent_path());
            privateFile(file, in);
            return placeless(attempt([&] { return signing::loadKey(file).publicKey; }));
        }
        throw std::logic_error("no op " + c.op);
    }

    std::vector<Case> cases()
    {
        std::vector<Case> out;
        auto all = [&](const std::string& op, const std::string& format, const std::string& name, const std::string& seed) {
            out.push_back({"seed", name, seed});
            out.push_back({op, format, seed});
            for(auto& m : mutations(seed)) out.push_back({op, format, std::move(m.text), 0, true, name, m.target, m.change});
            for(auto& h : hostile(seed)) out.push_back({op, format, std::move(h)});
        };
        for(size_t i = 0; i < typeManifests().size(); ++i) all("type", "", "type" + std::to_string(i), typeManifests()[i]);
        out.push_back({"type", "", typeManifests()[0], 64 * 1024 - typeManifests()[0].size()});
        out.push_back({"type", "", typeManifests()[0], 64 * 1024 - typeManifests()[0].size() + 1});
        all("info", "oscairn.performance", "performance", performanceDocument());
        all("info", "oscairn.sound", "sound", soundDocument());
        out.push_back({"info", "oscairn.setlist", setlistDocument(), 0, false});
        out.push_back({"info", "oscairn.setlist", setlistDocument()});
        out.push_back({"info", "oscairn.sound", performanceDocument()});
        out.push_back({"info", "org.example.pattern", performanceDocument()});
        out.push_back({"info", "oscairn.performance", performanceDocument(), 4 * 1024 * 1024 - performanceDocument().size()});
        out.push_back({"info", "oscairn.performance", performanceDocument(), 4 * 1024 * 1024 - performanceDocument().size() + 1});
        all("setlist", "", "setlist", setlistDocument());
        all("setlist", "", "grid", gridSetlist());
        out.push_back({"setlist", "", setlistDocument(), 1024 * 1024 - setlistDocument().size()});
        out.push_back({"setlist", "", setlistDocument(), 1024 * 1024 - setlistDocument().size() + 1});
        all("setlist1", "", "version1", version1Setlist());
        for(const auto& seed : {setlistDocument(), gridSetlist()}) out.push_back({"setlistWrite", "", seed});
        // A document file: its info block found by its key, outside strings, to its matching brace.
        out.push_back({"file", "oscairn.performance", performanceDocument()});
        for(auto& h : hostile(performanceDocument())) out.push_back({"file", "oscairn.performance", std::move(h)});
        for(const char* doc : {R"({"format":"oscairn.performance","version":13,"tempo":1,"info":{"id":"0000000000000002","name":"}{\"\\","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null},"x":"{"})",
                               R"({"format":"oscairn.performance","version":13,"x":",\"info\":{","info":{"id":"0000000000000002","name":"n","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null}})",
                               R"({"info":{"id":"0000000000000002"},"format":"oscairn.performance","version":13})",
                               R"({"format":"oscairn.performance","version":13,"info":{"id":"0000000000000002","name":"{{{"})",
                               R"({"format":"oscairn.performance","version":13,"info" : {"id":"0000000000000002"}})"})
            out.push_back({"file", "oscairn.performance", doc});
        out.push_back({"file", "oscairn.performance", performanceDocument(), 4 * 1024 * 1024 - performanceDocument().size() + 1});
        // An info block and a type's fields at their limits, then one over.
        for(size_t n : {31, 32, 33})
        {
            std::string fields;
            for(size_t i = 0; i < n; ++i) fields += std::string(i ? "," : "") + "{\"id\":\"f" + std::to_string(i) + "\",\"name\":\"F\"}";
            auto m = typeManifests()[0];
            m.replace(m.find("[{\"id\":\"steps\""), m.size() - m.find("[{\"id\":\"steps\"") - 1, "[" + fields + "]");
            out.push_back({"type", "", m});
            std::string tags;
            for(size_t i = 0; i < n; ++i) tags += std::string(i ? "," : "") + "\"t\"";
            auto d = performanceDocument();
            d.replace(d.find("[\"split\",\"Live\"]"), 16, "[" + tags + "]");
            out.push_back({"info", "oscairn.performance", d});
        }
        for(const auto& [key, sizes] : std::vector<std::pair<std::string, std::vector<size_t>>>{{"id", {64, 65}}, {"name", {256, 257}}, {"description", {4096, 4097}}, {"tags", {64, 65}}})
            for(size_t n : sizes)
            {
                auto d = performanceDocument();
                const auto at = d.find("\"" + key + "\":") + key.size() + 3;
                const std::string text = key == "tags" ? "[\"" + std::string(n, 't') + "\"]" : "\"" + std::string(n, 'x') + "\"";
                const auto end = key == "tags" ? d.find(']', at) + 1 : d.find('"', at + 1) + 1;
                d.replace(at, end - at, text);
                out.push_back({"info", "oscairn.performance", d});
            }
        // Signing: keys from seeds over messages (RFC 8032's first test among them), signatures made elsewhere, .sig files and key files.
        for(const char* seed : {"9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60", "0000000000000000000000000000000000000000000000000000000000000000",
                                "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff", "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb"})
            for(const auto& message : std::vector<std::string>{std::string(), std::string("r"), std::string(1, '\0') + "x", performanceDocument(), std::string(70000, 'm')})
                out.push_back({"sign", seed, message});
        {
            const std::string key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
            const std::string good = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";
            const std::string highS = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901554c8c7872aa064e049dbb3013fbf29380d25bf5f0595bbe24655141438e7a101b";
            const std::string identity = "0100000000000000000000000000000000000000000000000000000000000000";
            for(const auto& v : std::vector<std::string>{key + " " + good + " ", key + " " + highS + " ", key + " " + good + " x", identity + " " + identity + std::string(64, '0') + " ",
                                 identity + " " + identity + std::string(64, '0') + " anything", key + " " + std::string(128, '0') + " ", std::string(64, 'f') + " " + good + " "})
                out.push_back({"verify", "", v});
            const std::string one = "{\"key\":\"" + key + "\",\"signature\":\"" + good + "\"}";
            std::string many;
            for(int i = 0; i < 64; ++i) many += (i ? "," : "") + one;
            for(const auto& f : std::vector<std::string>{"[" + one + "]", "[" + one + "," + one + "]\n", std::string("[]"), std::string("null"), std::string("{}"), "[" + many + "]", "[" + many + "," + one + "]",
                                 "[" + many + ",1]", "[{\"key\":\"" + key + "\"}]", "[{\"key\":\"" + key + "\",\"signature\":\"" + std::string(128, 'z') + "\"}]",
                                 "[{\"key\":\"" + key + "\",\"signature\":\"" + good + "0\"}]", "[{\"key\":\"" + key.substr(1) + "\",\"signature\":\"" + good + "\"}]",
                                 "[{\"signature\":\"" + good + "\",\"key\":\"" + key + "\",\"extra\":1}]", "[{\"key\":\"x\",\"key\":\"" + key + "\",\"signature\":\"" + good + "\"}]",
                                 "[[[[[]]]]]", "[" + one, std::string("\xff"), std::string(), std::string(" ")})
                out.push_back({"sigfile", "", f});
            out.push_back({"sigfile", "", "[" + one + "]", 64 * 1024 - one.size() - 2});
            out.push_back({"sigfile", "", "[" + one + "]", 64 * 1024 - one.size() - 1});
            const std::string seed = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
            for(const auto& k : std::vector<std::string>{"oscairn-key-1\n" + seed + "\n", "oscairn-key-1\n" + seed, "oscairn-key-1\n" + seed + "trailing", "oscairn-key-1\r\n" + seed + "\n", "oscairn-key-2\n" + seed + "\n",
                                 "oscairn-key-1\n" + seed.substr(1) + "\n", "oscairn-key-1\n9D61" + seed.substr(4) + "\n", std::string(), "oscairn-key-1\n" + seed + "\n" + std::string(300, '#'),
                                 std::string(250, ' ') + "oscairn-key-1\n" + seed + "\n"})
                out.push_back({"keyfile", "", k});
        }
        // At the limits: 1000 slots and 100 pages, then one more of each; names at 256 bytes, then 257.
        {
            auto pages = [](size_t n, size_t slots) {
                std::string p;
                for(size_t i = 0; i < n; ++i)
                {
                    std::string s;
                    for(size_t j = 0; j < slots; ++j) s += std::string(j ? "," : "") + "null";
                    p += std::string(i ? "," : "") + "{\"name\":\"P\",\"slots\":[" + s + "]}";
                }
                return R"({"format":"oscairn.setlist","version":2,"info":{"id":"","name":"","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null},"display":{"mode":"scroll","columns":8,"rows":1},"pages":[)" + p + "]}";
            };
            out.push_back({"setlist", "", pages(100, 10)});
            out.push_back({"setlist", "", pages(101, 0)});
            out.push_back({"setlist", "", pages(10, 101)});
            out.push_back({"setlist", "", pages(1, 1000)});
            const auto doc = setlistDocument();
            for(const auto& name : {std::string(254, 'n') + "\xc3\xa9", std::string(255, 'n') + "\xc3\xa9", std::string(256, 'n'), std::string(257, 'n')})
            {
                auto d = doc;
                d.replace(d.find("\"Set\""), 5, detail::quote(name));
                out.push_back({"setlist", "", d});
                auto e = doc;
                e.replace(e.find("\"CP80\""), 6, detail::quote(name));
                out.push_back({"setlist", "", e});
            }
        }
        return out;
    }

    // ---- the vectors file: one case a line, as JSON; text that is not UTF-8 in hex

    std::string field(const char* name, const std::string& text)
    {
        // UTF-8, as the vectors' JSON must be (a control character inside quotes goes to hex too).
        if(detail::jsonPreflight(text, SIZE_MAX).empty()) return ",\"" + std::string(name) + "\":" + detail::quote(text);
        return ",\"" + std::string(name) + "Hex\":\"" + hex(text) + '"';
    }
    std::string line(const Case& c)
    {
        if(c.op == "seed") return "{\"seed\":" + detail::quote(c.format) + field("in", c.in) + "}\n";
        std::string out = "{\"op\":" + detail::quote(c.op);
        if(!c.format.empty()) out += ",\"format\":" + detail::quote(c.format);
        if(!c.needId) out += ",\"needId\":false";
        if(c.seed.empty()) out += field("in", c.in);
        else out += ",\"seed\":" + detail::quote(c.seed) + ",\"target\":" + std::to_string(c.target) + ",\"change\":" + std::to_string(c.change);
        if(c.pad) out += ",\"pad\":" + std::to_string(c.pad);
        return out + field("out", run(c)) + "}\n";
    }
}

int main(int argc, char** argv)
{
    const bool record = argc == 3 && std::string(argv[1]) == "--record";
    if(argc != 2 && !record) { std::fprintf(stderr, "usage: %s [--record] <vectors folder>\n", argv[0]); return 2; }
    const fs::path file = fs::path(argv[argc - 1]) / "files.txt";
    scratch = fs::temp_directory_path() / ("oscairn-files-vectors-" + std::to_string(std::random_device{}()));
    fs::create_directories(scratch);
    std::string all;
    try { for(const auto& c : cases()) all += line(c); }
    catch(const std::exception& e) { std::fprintf(stderr, "FAIL: %s\n", e.what()); fs::remove_all(scratch); return 1; }
    fs::remove_all(scratch);
    if(record) { std::ofstream(file, std::ios::binary) << all; std::printf("recorded %s\n", file.string().c_str()); return 0; }
    const auto kept = slurp(file);
    if(kept == all) { std::printf("files vectors: the C++ gives what is recorded\n"); return 0; }
    std::istringstream a(kept), b(all);
    std::string x, y;
    for(size_t n = 1;; ++n)
    {
        const bool more = bool(std::getline(a, x)), now = bool(std::getline(b, y));
        if(!more && !now) break;
        if(!more || !now || x != y) { std::fprintf(stderr, "FAIL: line %zu differs from %s\nrecorded: %s\nC++ now:  %s\n", n, file.string().c_str(), more ? x.c_str() : "(none)", now ? y.c_str() : "(none)"); return 1; }
    }
    return 1;
}
