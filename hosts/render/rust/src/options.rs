// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line, bounded: nothing it can say makes the render loop endless or its buffers overflow.

use std::ffi::OsString;
use std::path::PathBuf;

/// Graph's largest block.
const MAX_BLOCK: u32 = 1_048_576;
const MAX_RATE: f64 = 768_000.0;
const MAX_TEMPO: f64 = 100_000.0;
/// Stereo float frames a WAV file's 32-bit sizes hold, its headers counted.
const MAX_FRAMES: f64 = ((u32::MAX - 64) / 8) as f64;

#[derive(Debug, PartialEq)]
pub struct Options {
    pub output: PathBuf,
    pub seconds: f64,
    pub tempo: f64,
    pub rate: f64,
    /// 0: the transport's own clock.
    pub clock_bpm: f64,
    pub block: u32,
    /// `seconds` at `rate`.
    pub frames: usize,
    pub plugins: Vec<String>,
    pub maps: Vec<String>,
}

impl Options {
    /// None: the usage is what to say.
    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Options> {
        let mut o = Options {
            output: args.next()?.into(),
            seconds: 8.0,
            tempo: 120.0,
            rate: 48_000.0,
            clock_bpm: 0.0,
            block: 512,
            frames: 0,
            plugins: Vec::new(),
            maps: Vec::new(),
        };
        while let Some(arg) = args.next() {
            let arg = arg.into_string().ok()?;
            if !arg.starts_with("--") {
                o.plugins.push(arg);
                continue;
            }
            let value = args.next()?.into_string().ok()?;
            match arg.as_str() {
                "--seconds" => o.seconds = value.parse().ok()?,
                "--tempo" => o.tempo = value.parse().ok()?,
                "--block" => o.block = value.parse().ok()?,
                "--rate" => o.rate = value.parse().ok()?,
                "--midi-clock" => o.clock_bpm = value.parse().ok()?,
                "--map" => o.maps.push(value),
                _ => return None,
            }
        }
        // Ranges, which NaN is in none of.
        let positive = |x: f64, most: f64| x > 0.0 && x <= most;
        let frames = (o.seconds * o.rate).round();
        let valid = positive(o.seconds, f64::MAX)
            && positive(o.tempo, MAX_TEMPO)
            && (1.0..=MAX_RATE).contains(&o.rate)
            && (0.0..=MAX_TEMPO).contains(&o.clock_bpm)
            && (1..=MAX_BLOCK).contains(&o.block)
            && (0.0..=MAX_FRAMES).contains(&frames)
            && !o.plugins.is_empty();
        o.frames = frames as usize;
        valid.then_some(o)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Option<Options> {
        Options::parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn reads_the_options() {
        let o = parse("o.wav --seconds 4 --block 37 --rate 44100 --midi-clock 140 --map 0.0=1.Cutoff a.clap b.lv2#urn:x").unwrap();
        assert_eq!((o.seconds, o.tempo, o.rate, o.clock_bpm, o.block, o.frames), (4.0, 120.0, 44_100.0, 140.0, 37, 176_400));
        assert_eq!((o.plugins, o.maps), (vec!["a.clap".to_owned(), "b.lv2#urn:x".to_owned()], vec!["0.0=1.Cutoff".to_owned()]));
    }

    #[test]
    fn refuses_what_has_no_plugin_value_or_range() {
        for line in [
            "", "o.wav", "o.wav --seconds 4", "o.wav a.clap --seconds", "o.wav a.clap --loud 1", "o.wav a.clap --seconds 0", "o.wav a.clap --seconds nan",
            "o.wav a.clap --seconds inf", "o.wav a.clap --seconds 1e9", "o.wav a.clap --rate 0.5", "o.wav a.clap --rate 1e300", "o.wav a.clap --block 0",
            "o.wav a.clap --block -1", "o.wav a.clap --block 1048577", "o.wav a.clap --tempo -1", "o.wav a.clap --midi-clock 1e300",
        ] {
            assert_eq!(parse(line), None, "{line}");
        }
    }
}
