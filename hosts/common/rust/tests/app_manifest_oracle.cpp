// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for AppManifest.cpp. The platform() definition is package.cpp:160-175's mapping;
// the manifest reader itself is compiled from the untouched hosts/common/AppManifest.cpp.
#include "../../AppManifest.h"
#include <exception>
#include <iostream>
#include <string>

namespace oscairn
{
    std::string platform()
    {
#if defined(__APPLE__)
        const std::string os = "macos";
#elif defined(_WIN32)
        const std::string os = "windows";
#else
        const std::string os = "linux";
#endif
#if defined(__aarch64__) || defined(_M_ARM64)
        return os + "-arm64";
#elif defined(__x86_64__) || defined(_M_X64)
        return os + "-x86_64";
#else
        return os + "-other";
#endif
    }
}

namespace
{
    std::string hex(const std::string& text)
    {
        static const char digits[] = "0123456789abcdef";
        std::string out;
        for(const unsigned char c : text)
        {
            out += digits[c >> 4];
            out += digits[c & 15];
        }
        return out;
    }

    void strings(const char* label, const std::vector<std::string>& values)
    {
        std::cout << label << ' ' << values.size() << '\n';
        for(const auto& value : values) std::cout << hex(value) << '\n';
    }

    void dump(const oscairn::standalone::AppManifest& manifest)
    {
        using namespace oscairn::standalone;
        std::cout << "ok\nid " << hex(manifest.id) << "\nname " << hex(manifest.name) << "\nversion " << hex(manifest.version)
                  << "\nfolder " << hex(manifest.folder.string()) << "\nexecutable " << hex(manifest.executable.string()) << '\n';
        std::cout << "offers " << manifest.offers.size() << '\n';
        for(const auto& offer : manifest.offers) std::cout << hex(offer.action) << ' ' << hex(offer.name) << '\n';
        strings("asks", manifest.asks);
        std::cout << "reserve " << manifest.reserve << "\nmaximum " << manifest.maximum << '\n';
        strings("permissions", manifest.permissions);
        std::cout << "end\n";
    }
}

int main(int argc, char** argv)
{
    if(argc != 3) return 2;
    const std::string mode = argv[1];
    const std::filesystem::path folder = argv[2];
    if(mode == "apps")
    {
        std::cout << hex(oscairn::standalone::appsFolder().string()) << "\nend\n";
        return 0;
    }
    try
    {
        if(mode == "read") dump(oscairn::standalone::readAppManifest(folder));
        else if(mode == "find")
            for(const auto& manifest : oscairn::standalone::findApps(folder)) dump(manifest);
        else return 2;
    }
    catch(const std::exception& error)
    {
        std::cout << "error " << hex(error.what()) << "\nend\n";
    }
    return 0;
}
