// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-render: plays a chain of CLAP and LV2 plugins against the Oscairn transport faster than real time and writes
//! the result to a WAV file.
//!
//!   oscairn-render out.wav [--seconds 8] [--tempo 120] [--block 512] [--rate 48000]
//!                  [--midi-clock BPM] [--map SRC.LANE=DST.PARAM ...] plugin.clap[#plugin-id] | bundle.lv2[#URI] ...
//!
//! Plugins are chained in order: each one plays the notes of the one before it, so "sequencer.clap synth.clap" has the
//! sequencer playing the synth.
//!
//! --midi-clock BPM simulates an external MIDI clock source at that tempo (start, then 24 pulses per beat) and makes the
//! transport follow it instead of --tempo.
//!
//! --map SRC.LANE=DST.PARAM routes oscairn.param-target lane LANE of the plugin at chain position SRC (0-based) to
//! parameter PARAM (its name or ID) of the plugin at position DST, e.g. --map 0.0=1.Brightness for the sequencer's Lock A
//! on the synth's brightness.

mod chain;
mod options;
mod wav;

use chain::Chain;
use options::Options;
use oscairn_engine_core::transport::{ClockSource, Transport};
use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "usage: oscairn-render out.wav [--seconds S] [--tempo BPM] [--block N] [--rate HZ] [--midi-clock BPM] [--map SRC.LANE=DST.PARAM] plugin.clap[#id] or bundle.lv2[#URI] ...";

fn main() -> ExitCode {
    let Some(options) = Options::parse(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match render(&options) {
        Ok(peak) if peak > 0.0 => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE, // silence means something went wrong
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A line on stdout; a reader that went away does not stop the render (println! would panic).
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn render(o: &Options) -> Result<f32, String> {
    let mut chain = Chain::new(o.rate, o.block)?;
    for spec in &o.plugins {
        let (path, id) = spec.split_once('#').unwrap_or((spec, ""));
        let at = chain.add(path, id)?;
        say(&format!("loaded {} ({})", chain.name(at), chain.id(at)));
    }
    for map in &o.maps {
        say(&chain.map(map)?);
    }
    chain.commit()?;

    let mut transport = Transport::new(o.rate, o.tempo);
    if o.clock_bpm > 0.0 {
        transport.set_clock_source(ClockSource::MidiClock);
    }
    let clock_interval = if o.clock_bpm > 0.0 { o.rate * 60.0 / (o.clock_bpm * 24.0) } else { 0.0 };
    let mut next_pulse = 0i64;

    let block = o.block as usize;
    let (mut left, mut right) = (vec![0f32; block], vec![0f32; block]);
    let mut interleaved: Vec<f32> = Vec::new();
    interleaved.try_reserve_exact(o.frames * 2).map_err(|_| "not enough memory for a render this long".to_owned())?;
    let mut position = 0usize;
    while position < o.frames {
        let frames = block.min(o.frames - position);
        if !chain.process(&mut left, &mut right, frames as u32, &transport.current()) {
            eprintln!("warning: a plugin reported an error at sample {position}");
        }
        interleaved.extend(left.iter().zip(&right).take(frames).flat_map(|(l, r)| [*l, *r]));
        if o.clock_bpm > 0.0 {
            // The simulated clock's messages in this block: start at sample 0, then pulses.
            if position == 0 {
                transport.midi_clock(0xFA, 0, 0);
            }
            loop {
                let at = (next_pulse as f64 * clock_interval).round() as i64;
                if at >= (position + frames) as i64 {
                    break;
                }
                transport.midi_clock(0xF8, at, 0);
                next_pulse += 1;
            }
        }
        transport.advance(frames as u32);
        position += frames;
    }

    let peak = interleaved.iter().fold(0f32, |peak, s| peak.max(s.abs()));
    wav::write(&o.output, &interleaved, 2, o.rate as u32).map_err(|e| format!("{}: {e}", o.output.display()))?;
    let (tempo, source) = if o.clock_bpm > 0.0 { (o.clock_bpm, " (MIDI clock)") } else { (o.tempo, "") };
    say(&format!("wrote {}: {:.2} s at {:.0} Hz, {tempo:.0} BPM{source}, block {}, peak {peak:.3}", o.output.display(), o.seconds, o.rate, o.block));
    Ok(peak)
}
