// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-engine's shell in Rust (hosts/engine/main.cpp and its Pump.h, RFC 0049): the Rust Session on an audio device, its
//! control socket and the main loop, Rust calling Rust. Built and tested beside the C++ shell, which ships until
//! AudioEngine's devices, MIDI, panel and profiles are Rust too (options.rs refuses what needs them).
// shortcut: no plugin sound assets (core/plugin-host/src/assets.cpp's store), web repositories, preinstalled packages or
// audio.set; port each with the C++ it stands in for, before this shell replaces the C++ one.

mod audio;
mod lease;
mod options;

use audio::Output;
use lease::EngineLease;
use options::{Options, HELP};
use oscairn_audio_host::control_loop::ControlLoop;
use oscairn_control::local_transport::{socket_pair, UnixStream};
use oscairn_control::{LocalServer, Session};
use oscairn_engine_core::{placement_policy, process, set_placement_policy};
use oscairn_hosts_common::executable::executable_file;
use std::cell::RefCell;
use std::io::Write;
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

static STOPPING: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    process::ignore_tick_signal();
    let options = match Options::parse(std::env::args_os().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            let _ = writeln!(std::io::stdout(), "{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    stop_on_signals();
    process::disable_transparent_huge_pages("oscairn-engine"); // the workers it starts inherit it
    // RFC 0035: on the audio cores before any thread or worker starts, so all of them are there.
    let missed = process::apply_cpu_policy();
    if !missed.is_empty() {
        eprintln!("oscairn-engine: {missed}");
    }
    // RFC 0025: at instrument and above, locked and last in the out-of-memory order (not -1000: it may be the leak).
    let missed = process::apply_memory_policy(-999);
    if !missed.is_empty() {
        eprintln!("oscairn-engine: {missed}");
    }
    place_plugins();
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("oscairn-engine: {e}");
            ExitCode::FAILURE
        }
    }
}

fn stop_on_signals() {
    extern "C" fn stop(_: libc::c_int) {
        STOPPING.store(true, SeqCst);
    }
    let handler = stop as extern "C" fn(libc::c_int);
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: a handler that only stores an atomic.
        unsafe { libc::signal(signal, handler as libc::sighandler_t) };
    }
}

/// A file beside this program, else where it was built.
fn helper(name: &str, built: Option<&str>) -> Option<PathBuf> {
    let beside = executable_file().with_file_name(name);
    [Some(beside), built.map(PathBuf::from)].into_iter().flatten().find(|p| p.is_file())
}

/// RFC 0010: every plugin in a worker process. OSCAIRN_PLUGIN_WORKER overrides the one found; set but empty, plugins run in
/// the engine. RFC 0005: a plugin's presets are listed in the scan helper, never on this process's control thread.
fn place_plugins() {
    let mut policy = placement_policy();
    if std::env::var_os("OSCAIRN_PLUGIN_WORKER").is_none() {
        match helper("oscairn-plugin-worker", option_env!("OSCAIRN_PLUGIN_WORKER_PATH")) {
            Some(worker) => policy.worker = worker.to_string_lossy().into_owned(),
            None => eprintln!("oscairn-engine: no plugin worker found; plugins run in the engine"),
        }
    }
    if policy.scan.is_empty() {
        if let Some(scan) = helper("oscairn-plugin-scan", option_env!("OSCAIRN_PLUGIN_SCAN_PATH")) {
            policy.scan = scan.to_string_lossy().into_owned();
        }
    }
    set_placement_policy(policy);
}

/// Where the plugins are: --plugins, else plugins/ beside this program (the macOS app, the build), lib/clap beside its folder
/// (an install), else where it was built.
fn plugin_folder(asked: &str) -> PathBuf {
    if !asked.is_empty() {
        return asked.into();
    }
    let program = executable_file();
    let folder = program.parent().unwrap_or(Path::new(""));
    let installed = folder.parent().unwrap_or(Path::new("")).join("lib/clap");
    [folder.join("plugins"), installed].into_iter().find(|p| p.is_dir()).unwrap_or_else(|| option_env!("OSCAIRN_PLUGIN_DIR").unwrap_or_default().into())
}

/// The control thread's side: the Session and its socket.
struct Shell {
    session: Session,
    server: LocalServer,
    managed: bool,
    failure: String, // the last one said
}

fn run(options: &Options) -> Result<(), String> {
    let socket = Path::new(&options.socket);
    let _lease = options.managed.then(|| EngineLease::new(socket)).transpose()?;
    let (session, output) = Output::open(&options.audio, &plugin_folder(&options.plugins))?;
    let mut shell = Shell { session, server: LocalServer::new(), managed: options.managed, failure: String::new() };
    let mut output = output; // after the session, so that however this ends the callback ends first
    let main_loop = Arc::new(ControlLoop::new());
    let waker = main_loop.clone();
    shell.session.set_controller_wake(move || waker.wake());
    output.start()?;
    shell.server.listen(socket).map_err(|e| e.to_string())?;
    let waker = main_loop.clone();
    shell.server.watch(move || waker.wake()).map_err(|e| format!("the control socket is not watched: {e}"))?;
    let _ = writeln!(std::io::stdout(), "oscairn-engine: listening on {}", options.socket);
    // Open until the end: the server answers on it, though nothing reads the reply (the engine logs why one did not open).
    let _asked = if options.managed || options.startup || options.play { None } else { shell.reopen_last() };
    if options.play {
        shell.session.set_playing(true); // the startup Performance's sequencer, which an open would stop
    }
    let shell = RefCell::new(shell);
    main_loop.run(|| STOPPING.load(SeqCst), Duration::from_millis(5), || shell.borrow_mut().woken(), || shell.borrow_mut().tick(&output));
    shell.borrow_mut().session.clear_controller_wake();
    drop(output); // the callback has ended before the session goes
    Ok(())
}

impl Shell {
    /// The Performance last open, asked for as a client would, so the server answers the others while it loads.
    fn reopen_last(&mut self) -> Option<UnixStream> {
        let ask = |server: &mut LocalServer| -> std::io::Result<Option<UnixStream>> {
            let (theirs, mut ours) = socket_pair()?;
            if !server.adopt(theirs) {
                return Ok(None);
            }
            ours.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"performance.reopen\",\"params\":{}}\n")?;
            ours.shutdown(Shutdown::Write)?; // the server answers, then lets the connection go
            Ok(Some(ours))
        };
        ask(&mut self.server).unwrap_or_else(|e| {
            eprintln!("oscairn-engine: the last Performance is not reopened: {e}");
            None
        })
    }

    /// A control moved or a request came: played and answered at once.
    fn woken(&mut self) {
        self.session.take_controller_midi();
        self.poll();
    }

    /// Every 5 ms: the Session's work, then what changed sent.
    fn tick(&mut self, output: &Output) {
        if let Err(e) = self.session.service() {
            if e != self.failure {
                eprintln!("oscairn: the engine's main-thread work failed, and goes on: {e}");
                self.failure = e;
            }
        }
        self.session.set_host_audio(output.status());
        self.poll();
    }

    fn poll(&mut self) {
        if STOPPING.load(SeqCst) {
            return;
        }
        self.server.poll(&mut self.session, u64::try_from(process::steady_ns()).unwrap_or(0));
        // A managed engine stops when its UIs have quit normally (crashes leave it running), checked after this poll's
        // requests, so a window just opening keeps it.
        if self.managed && self.server.released() {
            STOPPING.store(true, SeqCst);
        }
    }
}
