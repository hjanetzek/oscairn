// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line, as hosts/engine/main.cpp takes it.

use oscairn_audio_host::channel_map::AudioConfiguration;
use std::ffi::OsString;

pub const HELP: &str = "oscairn-engine --socket /private/directory/control.sock [--plugins DIR] --audio null
  [--audio-inputs none|0,1,...] [--audio-outputs 0,1,...]
  [--device-channels N] [--sample-rate HZ] [--buffer-frames N]
  [--startup-performance] (the startup Performance, not the one last open)
  [--play] (the startup Performance, its sequencer playing)
  [--managed] (one engine per socket, stopped when its UIs have quit)
Channel indices are zero-based; list order defines logical graph channels.
This is the Rust shell (RFC 0049): it plays the null device only, a device that writes nowhere at real-time pace.";

#[derive(Debug, Default)]
pub struct Options {
    pub socket: String,
    pub plugins: String,
    pub managed: bool,
    pub startup: bool,
    pub play: bool,
    pub audio: AudioConfiguration,
}

impl Options {
    /// None: help was asked for.
    pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Option<Options>, String> {
        let mut o = Options::default();
        let mut args = args.map(|a| a.into_string().map_err(|a| format!("Unknown or incomplete argument: {}", a.to_string_lossy())));
        while let Some(arg) = args.next().transpose()? {
            let mut value = || args.next().unwrap_or_else(|| Err(format!("Unknown or incomplete argument: {arg}")));
            match arg.as_str() {
                "--managed" => o.managed = true,
                "--startup-performance" => o.startup = true,
                "--play" => o.play = true,
                "--help" => return Ok(None),
                "--socket" => o.socket = value()?,
                "--plugins" => o.plugins = value()?,
                name if AudioConfiguration::is_option(name) => o.audio.set_option(name, &value()?).map_err(|e| e.message().to_owned())?,
                _ => return Err(format!("Unknown or incomplete argument: {arg}")),
            }
        }
        if o.socket.is_empty() {
            return Err("--socket is required; its parent must be a private directory owned by this user".into());
        }
        o.audio.validate().map_err(|e| e.message().to_owned())?;
        let a = &o.audio;
        // shortcut: null device only; AudioEngine's devices, MIDI, panel, keyboard and profiles come with hosts/audio's port (#23).
        if !a.null_device {
            return Err("the Rust engine shell plays --audio null only".into());
        }
        if !(a.panel_device.is_empty() && a.keyboard_device.is_empty() && a.input_keys.is_empty() && a.profile.is_empty() && a.controllers.is_empty()) {
            return Err("the Rust engine shell takes no panel, keyboard, input keys, device profile or controller yet".into());
        }
        Ok(Some(o))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Option<Options>, String> {
        Options::parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn reads_the_options() {
        let o = parse("--socket /run/e.sock --plugins /p --audio null --buffer-frames 64 --audio-outputs 2,3 --managed --play").unwrap().unwrap();
        assert_eq!((o.socket.as_str(), o.plugins.as_str(), o.managed, o.startup, o.play), ("/run/e.sock", "/p", true, false, true));
        assert_eq!((o.audio.buffer_frames, o.audio.outputs), (64, vec![2, 3]));
        assert!(parse("--help").unwrap().is_none());
    }

    #[test]
    fn refuses_what_it_does_not_know_or_do() {
        for (line, why) in [
            ("--socket", "Unknown or incomplete argument: --socket"),
            ("--loud", "Unknown or incomplete argument: --loud"),
            ("--audio null", "--socket is required"),
            ("--socket s --audio null --buffer-frames 0", "--buffer-frames is 16 to 8192"),
            ("--socket s --audio null --audio-outputs 3 --device-channels 2", "A mapped channel is beyond --device-channels"),
            ("--socket s", "the Rust engine shell plays --audio null only"),
            ("--socket s --audio null --device-profile desktop", "the Rust engine shell takes no panel"),
        ] {
            let e = parse(line).err().unwrap_or_default();
            assert!(e.starts_with(why), "{line}: {e}");
        }
    }
}
