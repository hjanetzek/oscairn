// SPDX-License-Identifier: AGPL-3.0-or-later
//! Rust replacement for `tools/midi-monitor/midi_monitor.cpp` (#23 stage 11).

mod cli;
mod monitor;
mod signal;

use cli::Mode;
use monitor::Monitor;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort};
use oscairn_audio_host::midi_monitor::self_test;
use oscairn_audio_host::midi_stream::MidiStream;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

fn input_ports(midi: &MidiInput) -> Vec<(MidiInputPort, String)> {
    midi.ports()
        .into_iter()
        .filter_map(|port| {
            let name = midi.port_name(&port).ok()?;
            Some((port, name))
        })
        .collect()
}

fn print_inputs(ports: &[(MidiInputPort, String)]) {
    println!("MIDI inputs:");
    if ports.is_empty() {
        println!("  (none)");
    } else {
        for (_, name) in ports {
            println!("  {name}");
        }
    }
}

fn wait_timed(seconds: u64) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !signal::stopped() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

fn wait_for_enter() {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut ignored = String::new();
        let _ = io::stdin().read_line(&mut ignored);
        let _ = sender.send(());
    });
    while !signal::stopped() {
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn run(mode: Mode) -> Result<(), String> {
    let mut midi = match MidiInput::new("oscairn-midi-monitor") {
        Ok(midi) => midi,
        Err(_) if mode == Mode::List => {
            print_inputs(&[]);
            return Ok(());
        }
        Err(error) => return Err(error.to_string()),
    };
    midi.ignore(Ignore::None);
    let ports = input_ports(&midi);
    print_inputs(&ports);
    if mode == Mode::List {
        return Ok(());
    }
    let Mode::Listen(seconds) = mode else { return Ok(()) };

    let monitor = Arc::new(Monitor::default());
    let mut connections: Vec<MidiInputConnection<()>> = Vec::new();
    for (port, name) in ports {
        let callback_monitor = Arc::clone(&monitor);
        let callback_name = name.clone();
        let mut stream = MidiStream::new();
        let connection = MidiInput::new("oscairn-midi-monitor")
            .map_err(|error| error.to_string())
            .and_then(|mut input| {
                input.ignore(Ignore::None);
                input
                    .connect(
                        &port,
                        "oscairn-midi-monitor",
                        move |_, bytes, _| {
                            stream.feed(bytes, |message| callback_monitor.received(&callback_name, message));
                        },
                        (),
                    )
                    .map_err(|error| error.to_string())
            });
        match connection {
            Ok(connection) => connections.push(connection),
            Err(error) => eprintln!("could not open {name}: {error}"),
        }
    }

    if seconds != 0 {
        println!("\nMove each control, one at a time; the table comes in {seconds} seconds.\n");
    } else {
        println!("\nMove each control, one at a time; press Enter (or Ctrl-C) for the table.\n");
    }
    let _ = io::stdout().flush();
    signal::install();
    if seconds != 0 {
        wait_timed(seconds);
    } else {
        wait_for_enter();
    }
    drop(connections);
    println!("\n{}", monitor.table());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let program = args.first().map(String::as_str).unwrap_or("oscairn-midi-monitor");
    let options = args.get(1..).unwrap_or(&[]);
    let mode = match cli::parse(options) {
        Ok(mode) => mode,
        Err(()) => {
            eprintln!("{}", cli::usage(program));
            return ExitCode::from(2);
        }
    };
    if mode == Mode::SelfTest {
        return match self_test() {
            Ok(()) => {
                println!("ok: the MIDI monitor's lines and table");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("FAIL: {error}");
                ExitCode::from(1)
            }
        };
    }
    match run(mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("oscairn-midi-monitor: {error}");
            ExitCode::from(1)
        }
    }
}
