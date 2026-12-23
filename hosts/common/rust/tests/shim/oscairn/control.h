// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// For profile_oracle.cpp: the part of core/control's Control that SessionSetup.cpp calls, printing each call. The structs'
// fields are in the real header's order, as SessionSetup.cpp fills them by place.
#include <cstdint>
#include <iomanip>
#include <iostream>
#include <string>
#include <vector>

namespace oscairn
{
    std::string hex(const std::string& text);

    class Control
    {
    public:
        struct Budget { double cpu = 0; uint64_t memory = 0; uint64_t device = 0, system = 0, floor = 0, margin = 0, available = 0, appCap = 0; };
        struct AppMemory { std::string app; uint64_t reserve = 0; };
        struct Repository { std::string address, name, key, origin; bool enabled = true; };
        void setBudget(const Budget& b)
        {
            std::cout << "budget " << std::fixed << std::setprecision(20) << b.cpu << std::defaultfloat << std::setprecision(6) << ' ' << b.memory << ' ' << b.device << ' ' << b.system << ' ' << b.floor << ' '
                      << b.margin << ' ' << b.available << ' ' << b.appCap << '\n';
        }
        void setShellMemory(uint64_t bytes) { std::cout << "shell " << bytes << '\n'; }
        void setDeviceRepositories(const std::vector<Repository>& list, bool hideOfficial)
        {
            for(const auto& r : list) std::cout << "repository " << hex(r.address) << ' ' << hex(r.name) << ' ' << hex(r.key) << ' ' << r.origin << '\n';
            std::cout << "hideOfficial " << hideOfficial << '\n';
        }
        void setAlwaysAvailable(const std::vector<AppMemory>& apps) { for(const auto& a : apps) std::cout << "always " << hex(a.app) << ' ' << a.reserve << '\n'; }
        void setCaptureBufferPolicy(double seconds, double most) { std::cout << "capture " << seconds << ' ' << most << '\n'; }
    };
}
