// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once

#include <algorithm>
#include <filesystem>
#include <string>

// Whether a loaded build is in a folder. A host names its build by its canonical path, which the Rust hosts give on Windows
// with the extended-length prefix (\\?\D:\..., \\?\UNC\server\...); no folder is written with it, and a folder may be
// written through a link, a short name or in another case. So both are made plain and real before they are compared.
namespace oscairn::detail
{
    // A Windows path without the extended-length prefix, its separators backslashes.
    inline std::wstring plainPath(std::wstring path)
    {
        std::replace(path.begin(), path.end(), L'/', L'\\');
        if(path.rfind(L"\\\\?\\UNC\\", 0) == 0) return L"\\\\" + path.substr(8);
        if(path.rfind(L"\\\\?\\", 0) == 0) return path.substr(4);
        return path;
    }
    // How a path is written, to place it: lexically normal, and plain on Windows.
    inline std::filesystem::path written(const std::filesystem::path& path)
    {
#ifdef _WIN32
        return std::filesystem::path(plainPath(path.native())).lexically_normal();
#else
        return path.lexically_normal();
#endif
    }
    // Where a folder really is, to hold build paths against.
    inline std::filesystem::path realFolder(const std::filesystem::path& folder)
    {
        std::error_code e;
        const auto real = std::filesystem::weakly_canonical(folder, e);
        return written(e ? folder : real);
    }
    // Strictly inside root (never root itself), as both are written.
    inline bool inside(const std::filesystem::path& at, const std::filesystem::path& root)
    {
        const auto relative = at.lexically_relative(root);
        return !relative.empty() && relative != "." && *relative.begin() != "..";
    }
}
