// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
#include <string>
#include <vector>

// Backup and restore (RFC 0038; core/package/rust/src/backup) for the C++ control layer and the engine's start.
namespace oscairn::backup
{
    struct Refused { int code; std::string message, reason; };
    // `system.<method>` with its parameters as a JSON object; the reply's JSON. Throws Refused.
    std::string call(const std::string& method, const std::string& params);
    // A restore staged for this start moved into place, before anything reads the data folder; what was not restored, to
    // log. Nothing staged: nothing done. Never throws: what fails is tried again at the next start.
    std::vector<std::string> applyRestore();
}
