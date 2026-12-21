// SPDX-License-Identifier: AGPL-3.0-or-later
//
// For the tests: a library package of format 4 (RFC 0050), written through the Rust writer
// (writePackage4), in place of version 3's writePackage. `root`'s files become one required library
// part with the package's ID, `version` and name, listing `p`'s items; `p`'s package dependencies
// are the package's. Signed whole by `key` when given.
#pragma once
#include "oscairn/package.h"
#include <cstdio>
#include <string>

namespace oscairn::test
{
    inline std::string jsonText(const std::string& s)
    {
        std::string out = "\"";
        for(const unsigned char c : s)
        {
            if(c == '"' || c == '\\') { out += '\\'; out += char(c); }
            else if(c < 32) { char u[7]; std::snprintf(u, sizeof u, "\\u%04x", c); out += u; }
            else out += char(c);
        }
        return out + '"';
    }

    inline void writeLibrary4(const std::filesystem::path& archive, const Package& p, const std::filesystem::path& root, const signing::Key* key = nullptr, const std::string& version = "1", const std::string& partId = "")
    {
        std::string items, needs;
        for(const auto& i : p.items)
        {
            std::string signatures;
            for(const auto& s : i.signatures) signatures += (signatures.empty() ? "" : ",") + ("{\"key\":" + jsonText(s.key) + ",\"signature\":" + jsonText(s.signature) + "}");
            items += (items.empty() ? "" : ",") + ("{\"kind\":" + jsonText(i.kind) + ",\"id\":" + jsonText(i.id) + ",\"name\":" + jsonText(i.name) + ",\"path\":" + jsonText(i.path) +
                     (signatures.empty() ? "" : ",\"signatures\":[" + signatures + "]") + "}");
        }
        for(const auto& d : p.packageDependencies) needs += (needs.empty() ? "" : ",") + ("{\"id\":" + jsonText(d.id) + ",\"version\":" + jsonText(d.version) + "}");
        // The listing and installed size are placeholders: the writer fills them in from the folder.
        const auto manifest = "{\"format\":\"oscairn.package\",\"version\":4,\"id\":" + jsonText(p.id) + ",\"name\":" + jsonText(p.name) + ",\"release\":" + jsonText(version) +
                              (needs.empty() ? "" : ",\"dependencies\":{\"packages\":[" + needs + "]}") + ",\"plugins\":[],\"parts\":[{\"kind\":\"library\",\"role\":\"required\",\"id\":" +
                              jsonText(partId.empty() ? p.id : partId) + ",\"version\":" + jsonText(version) + ",\"name\":" + jsonText(p.name) + ",\"listing\":{\"sha256\":\"" + std::string(63, '0') + "1\",\"size\":1},\"installed\":1,\"items\":[" + items + "]}]}";
        writePackage4(archive, manifest, {root}, key);
    }
}
