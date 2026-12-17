// SPDX-License-Identifier: AGPL-3.0-or-later
// #23 stage 9's oracle: the C++ capabilities reader (core/hardware/src/capabilities.cpp) as a program.
// It reads one profile from stdin and prints every field of the result, or "refused <text>"; the Rust
// port's test (capabilities.rs) builds and runs this, and prints the Rust result in the same format.
// Built by that test with the system C++ compiler, as core/lv2-host/rust/tests/differential.rs builds
// its oracles; nothing opens a device.
#include <oscairn/hardware.h>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <iterator>
#include <string>

namespace {

void field(const char* tag, const std::string& s)
{
    std::printf("%s %zu:", tag, s.size());
    std::fwrite(s.data(), 1, s.size(), stdout);
}

void optional(const char* tag, const std::optional<double>& v)
{
    if (v)
        std::printf(" %s=%.17g", tag, *v);
    else
        std::printf(" %s=-", tag);
}

void optional(const char* tag, const std::optional<uint32_t>& v)
{
    if (v)
        std::printf(" %s=%u", tag, *v);
    else
        std::printf(" %s=-", tag);
}

void optional(const char* tag, const std::optional<uint64_t>& v)
{
    if (v)
        std::printf(" %s=%llu", tag, static_cast<unsigned long long>(*v));
    else
        std::printf(" %s=-", tag);
}

const char* evidence(oscairn::hardware::Evidence e)
{
    return e == oscairn::hardware::Evidence::measured ? "measured" : "documented";
}

} // namespace

int main()
{
    const std::string text((std::istreambuf_iterator<char>(std::cin)), std::istreambuf_iterator<char>());
    try
    {
        const auto c = oscairn::hardware::fromProfile(text);
        std::printf("clocks %zu\n", c.clocks.size());
        for (const auto& d : c.clocks)
        {
            field("clock", d.id);
            std::printf(" rate=%.17g", d.rate);
            optional("drift", d.driftPpm);
            optional("lead", d.leadMicros);
            optional("queue", d.queue);
            std::printf(" cancel=%d evidence=%s\n", d.cancel ? 1 : 0, evidence(d.evidence));
        }
        std::printf("accelerators %zu\n", c.accelerators.size());
        for (const auto& a : c.accelerators)
        {
            field("accelerator", a.id);
            std::printf(" kind=");
            field("", a.kind);
            std::printf(" abi=");
            field("", a.abi);
            std::printf(" device=");
            field("", a.device);
            std::printf(" firmware=");
            field("", a.firmware.id);
            std::printf("/");
            field("", a.firmware.version);
            std::printf(" operations=%zu banks=%zu regions=%zu", a.operations.size(), a.banks.size(), a.regions.size());
            optional("voices", a.voices);
            optional("parts", a.parts);
            optional("memory", a.memory);
            std::printf(" clock=");
            field("", a.clock);
            std::printf(" pipeline=%u offline=%d evidence=%s\n", a.pipelineFrames, a.offline ? 1 : 0, evidence(a.evidence));
            for (const auto& o : a.operations)
            {
                std::printf("operation ");
                field("", o);
                std::printf("\n");
            }
            for (const auto& b : a.banks)
            {
                std::printf("bank ");
                field("", b);
                std::printf("\n");
            }
            for (const auto& r : a.regions)
            {
                std::printf("region ");
                field("", r);
                std::printf("\n");
            }
        }
    }
    catch (const std::invalid_argument& e)
    {
        std::printf("refused %s\n", e.what());
    }
    return 0;
}