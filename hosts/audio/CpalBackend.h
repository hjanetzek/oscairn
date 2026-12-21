// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
// The system's audio devices through cpal, in the shared library hosts/audio-device builds (loaded when the engine starts,
// found beside the program, else where it was built): ALSA on Linux (the FANTOM's device by its address, hw:1,0), Core Audio on macOS.

#include "AudioBackend.h"
#include "BufferSizes.h"
#include "oscairn_audio_device.h"

#include <cstdint>
#include <sstream>
#include <string>
#include <vector>

namespace oscairn::host
{
    /// The non-empty lines in CpalBackend's bounded, NUL-terminated listing buffer.
    inline std::vector<std::string> parseDeviceList(const std::string& buffer, int32_t count)
    {
        std::vector<std::string> names;
        if(count <= 0) return names;
        std::istringstream lines(buffer.c_str());
        for(std::string line; std::getline(lines,line);) if(!line.empty()) names.push_back(line);
        return names;
    }

    /// CpalBackend::describe's conversion, including its 16-rate bound.
    inline AudioCaps audioCaps(const OscairnAudioCaps& c)
    {
        AudioCaps caps;
        caps.channels = c.maxChannels;
        for(uint32_t i = 0; i < c.rateCount && i < 16; ++i) caps.rates.push_back(c.rates[i]);
        caps.bufferSizes = commonBufferSizes(c.bufferMin,c.bufferMax);
        return caps;
    }

    /// Throws std::runtime_error saying what is wrong when the library cannot be loaded.
    std::unique_ptr<AudioBackend> makeCpalBackend();
}
