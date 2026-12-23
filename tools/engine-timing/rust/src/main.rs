// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-engine-timing SOCKET [--seconds N] [--no-reset]: the engine's audio timing over an
//! interval, from its control socket (engine.timing and session.status in the control protocol).
//! Resets the engine's timing window, waits N seconds (10 by default), and prints each measurement's
//! percentiles and its steady histogram, with the deadline misses and underruns over the interval.
//! --no-reset prints the window since the last reset instead, at once unless --seconds is given.

#[cfg(unix)]
mod timing;

#[cfg(unix)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match timing::Options::parse(&args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = timing::run(&options, &mut std::io::stdout().lock()) {
        eprintln!("oscairn-engine-timing: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("oscairn-engine-timing is POSIX only");
    std::process::exit(1);
}
