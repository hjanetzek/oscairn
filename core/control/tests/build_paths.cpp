// SPDX-License-Identifier: AGPL-3.0-or-later
// A loaded build placed in a folder (build_paths.h): Windows' extended-length prefix, either separator, and a folder
// written another way than it really is.
#include "build_paths.h"
#include "../../plugin-host/src/StateFiles.h"
#include <cstdio>
#include <fstream>

using namespace oscairn;
namespace fs = std::filesystem;

namespace
{
    int failures = 0;
    void check(bool ok, const char* what) { std::printf("%s: %s\n", ok ? "ok" : "FAIL", what); if(!ok) ++failures; }
}

int main()
{
    using namespace detail;
    // The text alone, so every host checks it.
    const std::wstring drive = L"C:\\Oscairn\\Plugins\\a.clap", share = L"\\\\server\\share\\a.clap";
    check(plainPath(L"\\\\?\\C:\\Oscairn\\Plugins\\a.clap") == drive, "the extended-length prefix goes from a drive's path");
    check(plainPath(L"C:/Oscairn/Plugins/a.clap") == drive, "forward slashes are backslashes");
    check(plainPath(L"//?/C:/Oscairn\\Plugins/a.clap") == drive, "both at once, mixed");
    check(plainPath(L"\\\\?\\UNC\\server\\share\\a.clap") == share, "a share keeps its two backslashes");
    check(plainPath(drive) == drive && plainPath(share) == share, "a plain path stays as it is");

    state_files::TemporaryDirectory temp;
    const auto store = temp.path / "Plugins", build = store / "a.clap";
    fs::create_directories(store); fs::create_directories(temp.path / "Plugins-old");
    std::ofstream(build) << "a build";
    check(inside(written(fs::canonical(build)), realFolder(store)), "a build is inside its folder");
    check(!inside(written(store), realFolder(store)), "a folder is not inside itself");
    check(!inside(written(temp.path / "Plugins-old" / "a.clap"), realFolder(store)), "nor is a folder whose name only starts the same");
    check(!inside(written(store / ".." / "a.clap"), realFolder(store)), "nor a path that climbs out");
#ifdef _WIN32
    const auto plain = fs::canonical(build).wstring();
    check(inside(written(L"\\\\?\\" + plain), realFolder(store)), "a build named with the prefix is inside its folder");
    check(inside(written(fs::path(plain).generic_wstring()), realFolder(store)), "and with forward slashes");
    auto upper = store.wstring(); for(auto& c : upper) if(c >= L'a' && c <= L'z') c = wchar_t(c - L'a' + L'A');
    check(inside(written(L"\\\\?\\" + plain), realFolder(upper)), "and in a folder written in another case");
#else
    fs::create_directory_symlink(temp.path, temp.path / "link");
    check(inside(written(fs::canonical(build)), realFolder(temp.path / "link" / "Plugins")), "a build is inside a folder written through a link");
#endif
    if(failures) return 1;
    std::puts("build paths: ok");
    return 0;
}
