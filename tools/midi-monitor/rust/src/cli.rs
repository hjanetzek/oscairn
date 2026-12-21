// SPDX-License-Identifier: AGPL-3.0-or-later

use std::ffi::{OsStr, OsString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    List,
    SelfTest,
    Listen(u64),
}

/// Parses the C++ monitor's command line. Zero is the Enter/Ctrl-C mode;
/// timed mode accepts the source's 1 through 3600 second range.
/// `midi_monitor.cpp:139` rejects nonpositive values and values above 3600.
/// The source returns before validating trailing arguments for `--self-test` and `--list`
/// (`midi_monitor.cpp:135-145`), so those arguments are ignored.
pub fn parse(args: &[OsString]) -> Result<Mode, ()> {
    match args {
        [] => Ok(Mode::Listen(0)),
        [option, ..] if option.as_os_str() == OsStr::new("--self-test") => Ok(Mode::SelfTest),
        [option, ..] if option.as_os_str() == OsStr::new("--list") => Ok(Mode::List),
        [option, value] if option.as_os_str() == OsStr::new("--seconds") => {
            let seconds = value.to_str().ok_or(())?.parse::<u64>().map_err(|_| ())?;
            if (1..=3600).contains(&seconds) {
                Ok(Mode::Listen(seconds))
            } else {
                Err(())
            }
        }
        _ => Err(()),
    }
}

pub fn usage(program: &str) -> String {
    format!("usage: {program} [--list | --seconds N | --self-test]")
}

#[cfg(test)]
mod tests {
    use super::{parse, Mode};
    use std::ffi::OsString;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(|value| OsString::from(*value)).collect()
    }

    #[test]
    fn accepts_the_source_options_and_boundaries() {
        assert_eq!(parse(&args(&[])), Ok(Mode::Listen(0)));
        assert_eq!(parse(&args(&["--list"])), Ok(Mode::List));
        assert_eq!(parse(&args(&["--list", "extra"])), Ok(Mode::List));
        assert_eq!(parse(&args(&["--self-test"])), Ok(Mode::SelfTest));
        assert_eq!(parse(&args(&["--self-test", "extra"])), Ok(Mode::SelfTest));
        assert_eq!(parse(&args(&["--seconds", "1"])), Ok(Mode::Listen(1)));
        assert_eq!(parse(&args(&["--seconds", "3600"])), Ok(Mode::Listen(3600)));
    }

    #[test]
    fn rejects_zero_overflow_missing_and_differently_cased_options() {
        for values in [
            &["--seconds", "0"][..],
            &["--seconds", "3601"][..],
            &["--seconds"][..],
            &["--seconds", "not-a-number"][..],
            &["--LIST"][..],
            &["unknown"][..],
        ] {
            assert_eq!(parse(&args(values)), Err(()), "{values:?}");
        }
    }
}
