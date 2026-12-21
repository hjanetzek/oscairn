// SPDX-License-Identifier: AGPL-3.0-or-later
//! Rust replacement for `tools/midi-monitor/midi_monitor.cpp` (#23 stage 11).

mod cli;
mod monitor;
mod signal;

use cli::Mode;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort};
use monitor::{Monitor, MonitorStream};
use oscairn_audio_host::midi_monitor::self_test;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn collect_ports<P, E, F>(ports: Vec<P>, mut name: F) -> Result<Vec<(P, String)>, E>
where
    F: FnMut(&P) -> Result<String, E>,
{
    ports
        .into_iter()
        .map(|port| {
            let name = name(&port)?;
            Ok((port, name))
        })
        .collect()
}

fn input_ports(midi: &MidiInput) -> Result<Vec<(MidiInputPort, String)>, midir::PortInfoError> {
    collect_ports(midi.ports(), |port| midi.port_name(port))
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
    let mut pollfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        if signal::stopped() {
            return;
        }
        // SAFETY: `pollfd` points to one initialized pollfd for 20 milliseconds.
        let ready = unsafe { libc::poll(&mut pollfd, 1, 20) };
        if ready < 0 {
            if io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return;
        }
        if ready == 0 {
            continue;
        }
        // SAFETY: `byte` is a valid writable buffer of `byte.len()` bytes.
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
    let ports = input_ports(&midi).map_err(|error| error.to_string())?;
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
        let mut stream = MonitorStream::new();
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
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let program = args
        .first()
        .map(|arg| arg.to_string_lossy().into_owned())
        .unwrap_or_else(|| "oscairn-midi-monitor".to_string());
    let options = args.get(1..).unwrap_or(&[]);
    let mode = match cli::parse(options) {
        Ok(mode) => mode,
        Err(()) => {
            eprintln!("{}", cli::usage(&program));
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

#[cfg(test)]
mod port_tests {
    use super::collect_ports;

    #[test]
    fn naming_errors_are_returned() {
        let result = collect_ports(vec![1, 2], |port| {
            if *port == 2 {
                Err("name failed")
            } else {
                Ok(format!("port {port}"))
            }
        });
        assert_eq!(result, Err("name failed"));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::wait_for_enter_fd;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    struct RestoreHandler(libc::sigaction);

    impl Drop for RestoreHandler {
        fn drop(&mut self) {
            // SAFETY: `previous` is the action returned by sigaction above.
            unsafe {
                libc::sigaction(libc::SIGINT, &self.0, std::ptr::null_mut());
            }
        }
    }

    #[test]
    fn process_sigint_interrupts_the_enter_wait() {
        // SAFETY: zero is a valid initial sigaction value for the output parameter.
        let mut previous: libc::sigaction = unsafe { std::mem::zeroed() };
        // SAFETY: a null action queries the current handler into `previous`.
        let action_result =
            unsafe { libc::sigaction(libc::SIGINT, std::ptr::null(), &mut previous) };
        assert_eq!(action_result, 0);
        let _restore = RestoreHandler(previous);
        let mut fds = [0; 2];
        // SAFETY: `fds` points to two writable file descriptors.
        let pipe_result = unsafe { libc::pipe(fds.as_mut_ptr()) };
        assert_eq!(pipe_result, 0);
        let (read_fd, write_fd) = (fds[0], fds[1]);
        super::signal::install();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let reader = thread::spawn(move || {
            // SAFETY: zero is a valid initial sigset_t value.
            let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
            // SAFETY: `set` is initialized and the mask is valid for this thread.
            unsafe {
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, libc::SIGINT);
                assert_eq!(
                    libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()),
                    0
                );
            }
            ready_tx.send(()).unwrap();
            wait_for_enter_fd(read_fd);
            done_tx.send(()).unwrap();
        });
        ready_rx.recv().unwrap();
        let (active_stop_tx, active_stop_rx) = mpsc::channel();
        let active = thread::spawn(move || {
            while active_stop_rx.try_recv().is_err() {
                thread::sleep(Duration::from_millis(10));
            }
        });
        let mut interrupted = false;
        for _ in 0..5 {
            thread::sleep(Duration::from_millis(20));
            // SAFETY: this process has the installed SIGINT handler; another thread is active.
            assert_eq!(unsafe { libc::kill(libc::getpid(), libc::SIGINT) }, 0);
            if done_rx.recv_timeout(Duration::from_millis(20)).is_ok() {
                interrupted = true;
                break;
            }
        }
        if !interrupted {
            // Release a broken wait so the test can join instead of hanging.
            let byte = [b'\n'];
            // SAFETY: `byte` is a valid one-byte buffer and write_fd is open.
            let write_result = unsafe { libc::write(write_fd, byte.as_ptr().cast(), 1) };
            assert_eq!(write_result, 1);
            let _ = done_rx.recv_timeout(Duration::from_secs(1));
        }
        active_stop_tx.send(()).unwrap();
        active.join().unwrap();
        reader.join().unwrap();
        // SAFETY: both descriptors were created above and are closed once.
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        assert!(
            interrupted,
            "process-directed SIGINT did not wake the Enter wait"
        );
        assert!(
            super::signal::stopped(),
            "SIGINT did not set the shared stop flag"
        );
    }
}
