// SPDX-License-Identifier: AGPL-3.0-or-later
//
// C++ oracle for hosts/audio/rust/tests/audio_configuration.rs. Commands use hex-encoded strings;
// `-` is the empty string. It only exercises AudioConfiguration.h and never opens a device.
#include "AudioConfiguration.h"

#include <cstdint>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

using oscairn::host::AudioConfiguration;

namespace
{
    std::string hexEncode( const std::string& text )
    {
        if( text.empty() ) return "-";
        static const char digits[] = "0123456789abcdef";
        std::string result;
        for( const unsigned char byte : text )
        {
            result.push_back( digits[byte >> 4] );
            result.push_back( digits[byte & 15] );
        }
        return result;
    }

    std::string hexDecode( const std::string& text )
    {
        if( text == "-" ) return {};
        std::string result;
        for( size_t at = 0; at + 1 < text.size(); at += 2 )
        {
            const auto digit = []( char c ) -> unsigned {
                if( c >= '0' && c <= '9' ) return unsigned( c - '0' );
                if( c >= 'a' && c <= 'f' ) return unsigned( c - 'a' + 10 );
                return unsigned( c - 'A' + 10 );
            };
            result.push_back( char( ( digit( text[at] ) << 4 ) | digit( text[at + 1] ) ) );
        }
        return result;
    }

    void stringField( const std::string& value ) { std::cout << ' ' << hexEncode( value ); }
    void channelsField( const std::vector<uint32_t>& values )
    {
        std::cout << ' ' << values.size();
        for( const auto value : values ) std::cout << ' ' << value;
    }

    void dump( const AudioConfiguration& config )
    {
        std::cout << "dump";
        stringField( config.inputDevice );
        stringField( config.outputDevice );
        channelsField( config.inputs );
        channelsField( config.outputs );
        std::cout << ' ' << config.explicitOutputs << ' ' << config.bufferFrames << ' ' << config.deviceChannels << ' ' << config.sampleRate;
        stringField( config.panelDevice );
        stringField( config.panelMap );
        stringField( config.keyboardDevice );
        std::cout << ' ' << config.keyboardLocalOff;
        stringField( config.inputKeys );
        std::cout << ' ' << config.inputKeyMap.size();
        for( const auto& [code, function] : config.inputKeyMap )
        {
            std::cout << ' ' << code;
            stringField( function );
        }
        stringField( config.profile );
        std::cout << ' ' << config.controllers.size();
        for( const auto& controller : config.controllers ) stringField( controller );
        std::cout << ' ' << config.nullDevice << '\n';
    }

    void error( const std::exception& exception ) { std::cout << "err " << hexEncode( exception.what() ) << '\n'; }
}

int main()
{
    AudioConfiguration config;
    std::string line;
    while( std::getline( std::cin, line ) )
    {
        std::istringstream input( line );
        std::string command;
        input >> command;
        try
        {
            if( command == "reset" )
            {
                config = AudioConfiguration{};
                std::cout << "reset\n";
            }
            else if( command == "option" )
            {
                std::string name, value;
                input >> name >> value;
                config.setOption( hexDecode( name ), hexDecode( value ) );
                std::cout << "ok\n";
            }
            else if( command == "validate" )
            {
                config.validate();
                std::cout << "ok\n";
            }
            else if( command == "args" )
            {
                const auto arguments = config.arguments();
                std::cout << "args";
                for( const auto& argument : arguments ) stringField( argument );
                std::cout << '\n';
            }
            else if( command == "dump" ) dump( config );
            else if( command == "parse-channels" )
            {
                std::string text;
                input >> text;
                const auto values = AudioConfiguration::parseChannels( hexDecode( text ) );
                std::cout << "ok " << values.size();
                for( const auto value : values ) std::cout << ' ' << value;
                std::cout << '\n';
            }
            else if( command == "parse-key-map" )
            {
                std::string text;
                input >> text;
                const auto values = AudioConfiguration::parseKeyMap( hexDecode( text ) );
                std::cout << "ok " << values.size();
                for( const auto& [code, function] : values )
                {
                    std::cout << ' ' << code;
                    stringField( function );
                }
                std::cout << '\n';
            }
            else if( command == "number" )
            {
                uint32_t low, high;
                std::string value;
                input >> low >> high >> value;
                const auto number = AudioConfiguration::number( hexDecode( value ), low, high, "number error" );
                std::cout << "ok " << number << '\n';
            }
            else if( command == "is-option" )
            {
                std::string name;
                input >> name;
                std::cout << AudioConfiguration::isOption( hexDecode( name ) ) << '\n';
            }
            else if( command == "exit" ) break;
        }
        catch( const std::exception& exception ) { error( exception ); }
    }
    return 0;
}
