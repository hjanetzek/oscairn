// SPDX-License-Identifier: AGPL-3.0-or-later
// C++ oracle for hosts/common/Json.h. Input is a sequence of uint32_t-length-prefixed byte strings.
#include "../../Json.h"
#include <cstdint>
#include <cstring>
#include <iostream>
#include <string>

namespace
{
    std::string hex(const std::string& text)
    {
        static const char digits[] = "0123456789abcdef";
        std::string out;
        out.reserve(text.size() * 2);
        for(const unsigned char c : text)
        {
            out += digits[c >> 4];
            out += digits[c & 15];
        }
        return out;
    }

    uint64_t bits(double number)
    {
        uint64_t out;
        std::memcpy(&out, &number, sizeof out);
        return out;
    }

    void dump(const oscairn::standalone::json::Value& value)
    {
        using namespace oscairn::standalone::json;
        std::cout << "kind " << static_cast<int>(value.kind()) << "\n";
        switch(value.kind())
        {
            case Value::Kind::Bool: std::cout << "bool " << value.asBool() << "\n"; break;
            case Value::Kind::Int:
            case Value::Kind::Double:
                std::cout << "number " << bits(double(value)) << " int " << value.asInt() << " text " << hex(value.toString()) << "\n";
                break;
            case Value::Kind::String: std::cout << "string " << hex(value.toString()) << "\n"; break;
            case Value::Kind::Array:
                std::cout << "size " << value.size() << "\n";
                for(const auto& item : value.items()) dump(item);
                break;
            case Value::Kind::Object:
                std::cout << "members " << value.members().size() << "\n";
                for(const auto& member : value.members())
                {
                    std::cout << "name " << hex(member.name) << "\n";
                    dump(member.value);
                }
                break;
            case Value::Kind::Void: break;
        }
        std::string encoded;
        write(value, encoded);
        std::cout << "write " << hex(encoded) << "\nend\n";
    }
}

int main()
{
    std::ios::sync_with_stdio(false);
    for(;;)
    {
        uint32_t size = 0;
        if(!std::cin.read(reinterpret_cast<char*>(&size), sizeof size)) return 0;
        std::string input(size, '\0');
        if(size && !std::cin.read(input.data(), size)) return 2;
        oscairn::standalone::json::Value value;
        if(!oscairn::standalone::json::parse(input, value)) std::cout << "error\nend\n";
        else dump(value);
    }
}
