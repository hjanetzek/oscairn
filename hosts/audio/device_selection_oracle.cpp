// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ side of hosts/audio/rust/tests/device_selection_oracle.rs. Each invocation is
// one pure operation; strings are hex and doubles are their exact 64-bit bits.
// Fixtures come from device_selection_test.cpp:44-55 and device_channels_test.cpp:44-67.
#include "CpalBackend.h"
#include "DeviceSelection.h"
#include "NullBackend.h"

#include <charconv>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <optional>
#include <string>
#include <vector>

using namespace oscairn;
using namespace oscairn::host;

static std::string hex_encode(const std::string& value)
{
    static const char digits[] = "0123456789abcdef";
    std::string out;
    for(unsigned char byte : value) { out += digits[byte >> 4]; out += digits[byte & 15]; }
    return out;
}

static std::string hex_decode(const std::string& value)
{
    std::string out;
    for(size_t i = 0; i + 1 < value.size(); i += 2)
    {
        auto digit = [](char c) -> unsigned { return c <= '9' ? unsigned(c - '0') : unsigned((c | 32) - 'a' + 10); };
        out += char((digit(value[i]) << 4) | digit(value[i + 1]));
    }
    return out;
}

static std::string name_arg(const char* value) { return std::string(value) == "-" ? std::string() : hex_decode(value); }
static std::optional<std::string> optional_arg(const char* value)
{
    if(std::string(value) == "-") return std::nullopt;
    return hex_decode(value);
}

static uint32_t u32_arg(const char* value)
{
    uint32_t out = 0;
    const auto result = std::from_chars(value, value + std::strlen(value), out);
    if(result.ec != std::errc{} || result.ptr != value + std::strlen(value)) throw std::invalid_argument("u32 argument");
    return out;
}

static int32_t i32_arg(const char* value)
{
    int32_t out = 0;
    const auto result = std::from_chars(value, value + std::strlen(value), out);
    if(result.ec != std::errc{} || result.ptr != value + std::strlen(value)) throw std::invalid_argument("i32 argument");
    return out;
}

static uint64_t bits_arg(const char* value)
{
    uint64_t out = 0;
    const auto result = std::from_chars(value, value + std::strlen(value), out, 16);
    if(result.ec != std::errc{} || result.ptr != value + std::strlen(value)) throw std::invalid_argument("bits argument");
    return out;
}

static double double_arg(const char* value)
{
    const uint64_t bits = bits_arg(value);
    double out = 0;
    std::memcpy(&out, &bits, sizeof out);
    return out;
}

static std::string bits(double value)
{
    uint64_t out = 0;
    std::memcpy(&out, &value, sizeof out);
    static const char digits[] = "0123456789abcdef";
    std::string text(16, '0');
    for(int i = 15; i >= 0; --i) { text[i] = digits[out & 15]; out >>= 4; }
    return text;
}

static bool bool_arg(const char* value) { return std::string(value) == "1"; }

static std::vector<uint32_t> channels_arg(const char* value)
{
    std::vector<uint32_t> out;
    if(std::string(value) == "-" || !*value) return out;
    const std::string text(value);
    size_t start = 0;
    while(start <= text.size())
    {
        const size_t comma = text.find(',', start);
        out.push_back(u32_arg(text.substr(start, comma - start).c_str()));
        if(comma == std::string::npos) break;
        start = comma + 1;
    }
    return out;
}

struct Sink final : AudioSink
{
    void process(const float* const*, uint32_t, float* const*, uint32_t, uint32_t) override {}
};

int main(int argc, char** argv)
{
    try
    {
        if(argc < 2) return 2;
        const std::string command = argv[1];
        if(command == "list" && argc == 4)
        {
            for(const auto& name : parseDeviceList(hex_decode(argv[3]), i32_arg(argv[2]))) std::cout << hex_encode(name) << ' ';
            std::cout << '\n';
            return 0;
        }
        if(command == "caps" && argc == 23)
        {
            OscairnAudioCaps raw{};
            raw.maxChannels = u32_arg(argv[2]); raw.defaultRate = u32_arg(argv[3]); raw.rateCount = u32_arg(argv[4]);
            for(uint32_t i = 0; i < 16; ++i) raw.rates[i] = u32_arg(argv[5 + i]);
            raw.bufferMin = u32_arg(argv[21]); raw.bufferMax = u32_arg(argv[22]);
            const auto caps = audioCaps(raw);
            std::cout << "caps " << caps.channels;
            for(double rate : caps.rates) std::cout << " r" << bits(rate);
            for(uint32_t size : caps.bufferSizes) std::cout << " b" << size;
            std::cout << '\n';
            return 0;
        }
        if(command == "candidates" && argc == 11)
        {
            AudioConfiguration config;
            config.inputs = channels_arg(argv[2]); config.outputs = channels_arg(argv[3]);
            config.explicitOutputs = bool_arg(argv[4]); config.deviceChannels = u32_arg(argv[5]);
            config.inputDevice = name_arg(argv[6]); config.outputDevice = name_arg(argv[7]); config.nullDevice = bool_arg(argv[8]);
            Control::AudioSetting choice; choice.output = optional_arg(argv[9]); choice.input = optional_arg(argv[10]);
            const auto candidates = deviceCandidates(config, choice);
            std::cout << "candidates " << candidates.size();
            for(const auto& candidate : candidates)
                std::cout << ' ' << hex_encode(candidate.source) << ':' << hex_encode(candidate.output) << ':' << hex_encode(candidate.input);
            std::cout << '\n';
            return 0;
        }
        if(command == "request" && argc == 10)
        {
            AudioConfiguration config;
            config.inputs = channels_arg(argv[2]); config.outputs = channels_arg(argv[3]);
            config.explicitOutputs = bool_arg(argv[4]); config.deviceChannels = u32_arg(argv[5]);
            const auto request = makeStreamRequest(config, name_arg(argv[6]), name_arg(argv[7]), double_arg(argv[8]), u32_arg(argv[9]));
            std::cout << "request " << request.inputChannels << ' ' << request.outputChannels << ' ' << request.exactChannels << ' '
                      << hex_encode(request.output) << ' ' << hex_encode(request.input) << ' ' << bits(request.rate) << ' ' << request.frames << '\n';
            return 0;
        }
        if(command == "validate" && argc == 11)
        {
            Control::AudioDevices now;
            if(std::string(argv[2]) != "-")
            {
                now.outputs = {
                    { "Studio", { 44100, 48000, 96000 }, { 64, 128, 256, 512 } },
                    { "Headphones", { 48000 }, { 128, 256 } },
                    { "Broken", { 44100, 48000, 96000 }, { 64, 128, 256, 512 } },
                };
            }
            now.output = name_arg(argv[2]); now.input = name_arg(argv[3]);
            AudioConfiguration config; config.inputs = channels_arg(argv[4]); config.nullDevice = bool_arg(argv[5]);
            if(!config.inputs.empty()) now.inputs = { { "Microphone", { 48000 }, { 128 } } };
            Control::AudioSetting setting;
            setting.output = optional_arg(argv[7]); setting.input = optional_arg(argv[8]);
            if(std::string(argv[9]) != "-") setting.sampleRate = double_arg(argv[9]);
            if(std::string(argv[10]) != "-") setting.bufferSize = u32_arg(argv[10]);
            try
            {
                validateDeviceSetting(now, setting, config, bool_arg(argv[6]));
                std::cout << "ok\n";
            }
            catch(const std::exception& error) { std::cout << "err " << hex_encode(error.what()) << '\n'; }
            return 0;
        }
        if(command == "null" && argc == 12)
        {
            std::vector<NullBackend::Device> outputs, inputs;
            if(std::string(argv[2]) != "-") outputs.push_back({ name_arg(argv[2]), { 48000 }, { 128 }, u32_arg(argv[3]) });
            if(std::string(argv[4]) != "-") inputs.push_back({ name_arg(argv[4]), { 48000 }, { 128 }, u32_arg(argv[5]) });
            NullBackend backend(outputs, inputs, false);
            if(std::string(argv[11]) != "-")
            {
                const std::string refused = name_arg(argv[11]);
                backend.refuse = [&](const std::string& name) { return name == refused ? "the fake device refuses to open" : std::string(); };
            }
            StreamRequest request;
            request.output = name_arg(argv[2]); request.input = name_arg(argv[4]);
            request.outputChannels = u32_arg(argv[6]); request.inputChannels = u32_arg(argv[7]); request.exactChannels = bool_arg(argv[8]);
            request.rate = double_arg(argv[9]); request.frames = u32_arg(argv[10]);
            Sink sink; std::string error; auto stream = backend.open(request, sink, error);
            if(!stream) std::cout << "err " << hex_encode(error) << '\n';
            else
            {
                const auto info = stream->info();
                std::cout << "ok " << hex_encode(info.output) << ' ' << hex_encode(info.input) << ' ' << info.outputChannels << ' '
                          << info.inputChannels << ' ' << bits(info.rate) << ' ' << info.frames << '\n';
            }
            return 0;
        }
        return 2;
    }
    catch(const std::exception& error) { std::cerr << error.what() << '\n'; return 3; }
}
