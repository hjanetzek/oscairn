// SPDX-License-Identifier: AGPL-3.0-or-later
#include "oscairn/backup.h"
#include "oscairn/library.h"
#include "oscairn/samples.h"
#include "JsonInput.h"
#include "sheredom/json.h"
#include <cstdlib>
#include <memory>
#include <stdexcept>

extern "C" char* rust_package_call(const char* request);
extern "C" void rust_package_free(char* answer);

namespace oscairn::backup
{
    namespace
    {
        using V = const json_value_s*;
        using Doc = std::unique_ptr<json_value_s, decltype(&std::free)>;
        std::string text(V v)
        {
            if(!v || v->type != json_type_string) return {};
            const auto* s = static_cast<const json_string_s*>(v->payload);
            return {s->string, s->string_size};
        }
        std::vector<std::string> list(V v)
        {
            std::vector<std::string> out;
            if(v && v->type == json_type_array) for(auto* e = static_cast<const json_array_s*>(v->payload)->start; e; e = e->next) out.push_back(text(e->value));
            return out;
        }
        std::string ask(const std::string& op, const std::string& more, Doc& doc)
        {
            char* raw = rust_package_call(("{\"op\":" + detail::quote(op) + ",\"home\":" + detail::quote(dataHome().string()) + more + '}').c_str());
            const std::string answer(raw ? raw : "");
            rust_package_free(raw);
            doc = Doc{json_parse(answer.data(), answer.size()), &std::free};
            if(!doc) throw std::runtime_error("the backup library gave no answer");
            return answer;
        }
    }

    std::string call(const std::string& method, const std::string& params)
    {
        Doc doc{nullptr, &std::free};
        auto answer = ask("backup", ",\"method\":" + detail::quote(method) + ",\"params\":" + params, doc);
        if(const V r = detail::member(doc.get(), "refused"))
        {
            const V code = detail::member(r, "code");
            const auto* n = code && code->type == json_type_number ? static_cast<const json_number_s*>(code->payload) : nullptr;
            throw Refused{n ? std::atoi(std::string(n->number, n->number_size).c_str()) : -32005, text(detail::member(r, "message")), text(detail::member(r, "reason"))};
        }
        return answer;
    }

    std::vector<std::string> applyRestore()
    {
        std::vector<std::string> notes;
        try
        {
            Doc doc{nullptr, &std::free};
            ask("restoreApply", "", doc);
            if(const V staged = detail::member(doc.get(), "staged"); !staged || staged->type != json_type_true) return notes;
            notes = list(detail::member(doc.get(), "notes"));
            assets::SamplePacks packs(dataHome() / "assets" / "samples");
            assets::Waveforms waveforms(dataHome() / "assets" / "waveforms");
            // One at a time: a damaged one is left out and named, and the others come in.
            for(const auto& file : list(detail::member(doc.get(), "packs"))) try { packs.adopt(file); } catch(const std::exception& e) { notes.push_back(e.what()); }
            for(const auto& file : list(detail::member(doc.get(), "waveforms"))) try { waveforms.install({file}); } catch(const std::exception& e) { notes.push_back(e.what()); }
            ask("restoreFinish", "", doc);
            if(const V error = detail::member(doc.get(), "error")) notes.push_back(text(error));
        }
        catch(const std::exception& e) { notes.push_back(e.what()); }
        return notes;
    }
}
