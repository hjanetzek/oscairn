// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for Profile::desktop and executableFile; the real DesktopProfile.cpp is linked.
// Profile::desktop itself is compiled from the untouched DesktopProfile.cpp.
#include "../../Profile.h"
#include "../../Executable.h"
#include <iostream>
#include <string>
#include <vector>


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

    void list(const char* label, const std::vector<std::string>& values)
    {
        std::cout << label << ' ' << values.size() << '\n';
        for(const auto& value : values) std::cout << value << '\n';
    }

    void dump(const oscairn::standalone::Profile& p)
    {
        std::cout << "id " << p.id << "\nname " << p.name << "\nos " << p.platform.os << "\ncpu " << p.platform.cpu
                  << "\nruntime " << p.platform.runtime << "\nboard " << p.platform.board << "\ncores " << p.compute.cores
                  << "\nmemory " << p.compute.memory << "\ncaptureSeconds " << p.compute.captureSeconds
                  << "\naudioInputs " << p.audio.inputs << "\naudioOutputs " << p.audio.outputs << "\naudioBlock " << p.audio.block
                  << "\nheadphones " << p.audio.headphones << "\nreliability " << p.reliability << "\ninstall "
                  << p.install.method << ' ' << p.install.update << ' ' << p.install.userData << ' ' << p.install.systems << '\n';
        list("apps", p.apps);
        list("alwaysAvailable", p.alwaysAvailable);
        std::cout << "onScreenKeyboard " << p.onScreenKeyboard << "\nrolandNextBoot " << p.rolandNextBoot << "\nend\n";
    }
}

int main(int argc, char**)
{
    if(argc > 1)
    {
        std::cout << hex(oscairn::standalone::executableFile().string()) << "\nend\n";
        return 0;
    }
    dump(oscairn::standalone::Profile::desktop());
    return 0;
}
