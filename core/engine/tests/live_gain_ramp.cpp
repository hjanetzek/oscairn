// SPDX-License-Identifier: AGPL-3.0-or-later
// Graph::rampLiveGain, sample by sample: a live gain ramped over many blocks on the audio thread (the Performance
// switch's fade, issue 350). The route carries a constant 1 through slot 1, so the output is the gain itself.
#include "oscairn/graph.h"
#include "AllocationGuard.h"
#include <array>
#include <cmath>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

namespace oscairn
{
    // A request caught half published: what a writer has stored before the step that publishes it, as a control
    // thread preempted inside rampLiveGain would leave it.
    struct LiveGainProbe
    {
        static void half( Graph& g, uint32_t slot, float from, float )
        {
            g.liveRampFrom_[slot].store( from, std::memory_order_relaxed ); // the target and length go in one word after
        }
    };
}

using namespace oscairn;
namespace
{
    constexpr uint32_t block = 128;
    void check( bool ok, const std::string& message ) { if( !ok ) throw std::runtime_error( message ); }
    bool near( float a, float b ) { return std::abs( a - b ) <= 1e-6f; }

    struct Rig
    {
        Graph g{ 48000, block, ProcessingMode::Realtime, {}, AudioLayout{ { { 0, "In", 1, 0 } }, { { 0, "Out", 1, 0 } } } };
        std::array<float, block> input{}, output{};
        std::vector<float> heard; // every sample rendered
        bool routed = true;
        Rig()
        {
            input.fill( 1.f );
            g.connectAudio( { { graphInput, 0, 0 }, { graphOutput, 0, 0 }, 1, 1, { 1, 0, 0, 0 } } );
            g.commit();
        }
        // One block; checks it starts where the last ended (as the graph ramps) and ends on the slot's gain.
        void run( uint32_t n = block )
        {
            const float* in[]{ input.data() };
            float* out[]{ output.data() };
            forbidAllocation = true;
            const bool ok = g.process( in, 1, out, 1, n, nullptr );
            forbidAllocation = false;
            check( ok, "render" );
            check( !routed || near( output[n - 1], g.liveGainTo( 1 ) ), "a block ends on the slot's gain" );
            heard.insert( heard.end(), output.begin(), output.begin() + n );
        }
        // The largest change between neighboring samples since `from`.
        float largestStep( size_t from ) const
        {
            float most = 0;
            for( size_t i = from + 1; i < heard.size(); ++i ) most = std::max( most, std::abs( heard[i] - heard[i - 1] ) );
            return most;
        }
    };
}

int main()
{
    try
    {
        // 1 to 0 over 600 samples: four full blocks and 88 samples of a fifth. Each block ends where a straight line from
        // 1 to 0 over 600 samples stands (the fifth, past its end, on 0: the graph ramps a block at a time, so the last
        // block's slope is gentler), and no two samples differ by more than that line's slope.
        {
            Rig r;
            r.run();
            check( near( r.g.liveGainTo( 1 ), 1 ), "starts at 1" );
            const size_t start = r.heard.size();
            r.g.rampLiveGain( 1, 1, 0, 600 );
            for( uint32_t k = 1; k <= 6; ++k )
            {
                r.run();
                const float expect = std::max( 0.f, 1.f - float( k * block ) / 600.f );
                check( near( r.g.liveGainTo( 1 ), expect ), "ramp across blocks, block " + std::to_string( k ) + ": " +
                       std::to_string( r.g.liveGainTo( 1 ) ) + " against " + std::to_string( expect ) );
            }
            check( r.largestStep( start - 1 ) <= 1.f / 600.f + 1e-6f, "no step larger than the ramp's slope: " + std::to_string( r.largestStep( start - 1 ) ) );
            size_t zero = start;
            while( zero < r.heard.size() && r.heard[zero] > 0 ) ++zero;
            check( zero - start == 639, "reaches 0 at the end of the block the ramp ends in: " + std::to_string( zero - start ) );
            check( near( r.g.liveGain( 1 ), 0 ), "the slot's gain is the ramp's target" );
        }
        // A ramp requested while another runs takes over from its own `from`: from where the first stands, it goes on
        // without a step to its own target over its own length.
        {
            Rig r;
            r.g.rampLiveGain( 1, 1, 0, 1000 );
            r.run();
            r.run();
            const float at = r.g.liveGainTo( 1 );
            check( near( at, 1.f - 256.f / 1000.f ), "first ramp under way" );
            const size_t start = r.heard.size();
            r.g.rampLiveGain( 1, at, .5f, 256 );
            r.run();
            check( near( r.g.liveGainTo( 1 ), at + ( .5f - at ) * .5f ), "the second ramp half way after one block" );
            r.run();
            check( near( r.g.liveGainTo( 1 ), .5f ), "the second ramp done after two" );
            r.run();
            check( near( r.g.liveGainTo( 1 ), .5f ), "and stays" );
            check( r.largestStep( start - 1 ) <= ( at - .5f ) / 256.f + 1e-6f, "no step at the hand-over" );
        }
        // A zero-length ramp is a one-block ramp from where the slot stands, never a jump.
        {
            Rig r;
            r.run();
            const size_t start = r.heard.size();
            r.g.rampLiveGain( 1, 1, 0, 0 );
            r.run();
            check( near( r.g.liveGainTo( 1 ), 0 ), "a zero-length ramp lands in one block" );
            check( r.largestStep( start - 1 ) <= 1.f / block + 1e-6f, "and does not jump" );
        }
        // A route taken off the slot mid-ramp: the ramp is the slot's, so it runs on with no route, and a route put back
        // hears it where it stands on schedule. setLiveGain mid-ramp ends the ramp with a one-block ramp to its gain.
        {
            Rig r;
            r.g.rampLiveGain( 1, 1, 0, 1024 );
            r.run();
            r.g.disconnectAudio( { { graphInput, 0, 0 }, { graphOutput, 0, 0 }, 1 } );
            r.g.commit();
            r.routed = false;
            r.run();
            r.routed = true;
            check( r.output[0] == 0 && r.output[block - 1] == 0, "no route, no sound" );
            check( near( r.g.liveGainTo( 1 ), 1.f - 256.f / 1024.f ), "the slot's ramp runs on without a route" );
            r.g.connectAudio( { { graphInput, 0, 0 }, { graphOutput, 0, 0 }, 1, 1, { 1, 0, 0, 0 } } );
            r.g.commit();
            r.run();
            check( near( r.g.liveGainTo( 1 ), 1.f - 384.f / 1024.f ), "a route put back hears the ramp on schedule" );
            const float at = r.g.liveGainTo( 1 );
            const size_t start = r.heard.size();
            r.g.setLiveGain( 1, .9f );
            r.run();
            check( near( r.g.liveGainTo( 1 ), .9f ), "setLiveGain ends the ramp in one block" );
            check( r.largestStep( start - 1 ) <= ( .9f - at ) / block + 1e-6f, "without a step" );
            r.run();
            check( near( r.g.liveGainTo( 1 ), .9f ), "and the old ramp does not come back" );
        }
        // Torn publish: a writer preempted part way through rampLiveGain. Until the request is whole the audio thread
        // keeps the slot as it was; once whole, the fade runs from its start. Before issue 350's fix the target was
        // stored first, so these blocks fell to 0 in one block and stepped back to 1.
        {
            Rig r;
            r.run();
            LiveGainProbe::half( r.g, 1, .25f, 0 ); // a `from` that would be heard as a step
            for( int i = 0; i < 3; ++i ) r.run();
            for( float v : r.heard ) check( v == 1.f, "a half-published ramp leaves the gain as it was: " + std::to_string( v ) );
            const size_t start = r.heard.size();
            r.g.rampLiveGain( 1, 1, 0, 512 );
            for( uint32_t k = 1; k <= 4; ++k ) r.run();
            check( near( r.g.liveGainTo( 1 ), 0 ), "then the whole fade" );
            check( r.largestStep( start - 1 ) <= 1.f / 512.f + 1e-6f, "without a step" );
        }
        std::cout << "ok: live gain ramps\n";
        return 0;
    }
    catch( const std::exception& e )
    {
        std::cerr << "FAIL: " << e.what() << '\n';
        return 1;
    }
}
