// SPDX-License-Identifier: AGPL-3.0-or-later
//! Rust replacement for `tools/midi-monitor/midi_monitor.cpp` (#23 stage 11).

mod cli;
mod monitor;
mod signal;

use cli::Mode;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort};
use monitor::Monitor;
use oscairn_audio_host::midi_monitor::self_test;
use oscairn_audio_host::midi_stream::MidiStream;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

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
    thread::sleep(Duration::from_secs(seconds));
}

#[cfg(unix)]
fn wait_for_enter_fd(fd: libc::c_int) {
    let mut byte = [0_u8; 1];
    loop {
        // SAFETY: `byte` is a valid writable buffer of `byte.len()` bytes.
        // A direct read returns EINTR to the SIGINT handler instead of the
        // retrying loop in std's Stdin::read_line (C++ getline returns here).
        let result = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), byte.len()) };
        if result != 1 || byte[0] == b'\n' {
            return;
        }
    }
}

fn wait_for_enter() {
    #[cfg(unix)]
    wait_for_enter_fd(libc::STDIN_FILENO);
    #[cfg(windows)]
    {
        // The stdin reader can remain blocked in ReadConsoleW after Ctrl-C.
        // Wait on its notification with a timeout so the shared stop flag wins.
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut ignored = String::new();
            let _ = io::stdin().read_line(&mut ignored);
            let _ = sender.send(());
        });
        while !signal::stopped() {
            match receiver.recv_timeout(Duration::from_millis(50)) {
                Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn run(mode: Mode) -> Result<(), String> {
    // Initialization failure is a real fault in List mode too: return it so
    // main prints the error on stderr and exits 1 instead of showing (none).
    let mut midi = MidiInput::new("oscairn-midi-monitor").map_err(|error| error.to_string())?;
    midi.ignore(Ignore::None);
    let ports = input_ports(&midi);
    print_inputs(&ports);
    if mode == Mode::List {
        return Ok(());
    }
    let Mode::Listen(seconds) = mode else {
        return Ok(());
    };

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
                            stream.feed(bytes, |message| {
                                callback_monitor.received(&callback_name, message)
                            });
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
    print!("\n{}", monitor.table());
    let _ = io::stdout().flush();
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let program = args
        .first()
        .map(String::as_str)
        .unwrap_or("oscairn-midi-monitor");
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

#[cfg(all(test, unix))]
mod tests {
    use super::wait_for_enter_fd;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn sigint_interrupts_the_enter_wait() {
        let mut fds = [0; 2];
        // SAFETY: `fds` points to two writable file descriptors.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let (read_fd, write_fd) = (fds[0], fds[1]);
        super::signal::install();
        let (id_tx, id_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let reader = thread::spawn(move || {
            // SAFETY: pthread_self returns the calling thread's identifier.
            let id = unsafe { libc::pthread_self() };
            id_tx.send(id).unwrap();
            wait_for_enter_fd(read_fd);
            done_tx.send(()).unwrap();
        });
        let id = id_rx.recv().unwrap();
        let mut interrupted = false;
        for _ in 0..5 {
            thread::sleep(Duration::from_millis(20));
            // SAFETY: `id` is the reader thread; SIGINT has the installed handler.
            assert_eq!(unsafe { libc::pthread_kill(id, libc::SIGINT) }, 0);
            if done_rx.recv_timeout(Duration::from_millis(20)).is_ok() {
                interrupted = true;
                break;
            }
        }
        if !interrupted {
            // Release a broken retrying wait so this test can fail and join.
            let byte = [b'\n'];
            // SAFETY: `byte` is a valid one-byte buffer and write_fd is open.
            assert_eq!(unsafe { libc::write(write_fd, byte.as_ptr().cast(), 1) }, 1);
            let _ = done_rx.recv_timeout(Duration::from_secs(1));
        }
        reader.join().unwrap();
        // SAFETY: both descriptors were created above and are closed once.
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        assert!(interrupted, "SIGINT did not wake the Enter wait");
        assert!(super::signal::stopped(), "SIGINT did not set the shared stop flag");
    }
}
