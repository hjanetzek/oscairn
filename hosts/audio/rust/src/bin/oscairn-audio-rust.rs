// SPDX-License-Identifier: AGPL-3.0-or-later
//! The standalone audio engine in Rust (hosts/engine/main.cpp on AudioEngine, RFC 0049): the startup Performance on an audio
//! device, its MIDI ports, the control socket and the main loop. Built beside the C++ engine, which ships; not installed.
//!
//! shortcut: no --managed (the lease, hosts/process), and on Windows nothing but its end stops it; the Rust engine shell
//! (hosts/engine/rust) has the lease, and takes `AudioEngine` in place of its null device once both are merged.

use oscairn_audio_host::audio_host::AudioEngine;
use oscairn_audio_host::channel_map::{AudioConfiguration, AudioLayout, AudioPort};
use oscairn_control::local_transport::{socket_pair, UnixStream};
use oscairn_control::session::{ChainPlace, InputKind, PartInput};
use oscairn_control::{LocalServer, Session};
use oscairn_engine_core::graph::Port;
use oscairn_engine_core::{placement_policy, process, set_placement_policy};
use std::io::Write;
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

static STOPPING: AtomicBool = AtomicBool::new(false);

const HELP: &str = "oscairn-audio-rust --socket /private/directory/control.sock [--plugins DIR]
  [--input-device NAME] [--output-device NAME]
  [--audio-inputs none|0,1,...] [--audio-outputs 0,1,...]
  [--device-channels N] [--sample-rate HZ] [--buffer-frames N]
  [--device-profile ID|FILE] (the device's control groups, until an app sends its own)
  [--controller FILE]... (a controller's profile, beside the built-in ones)
  [--audio null] (a device that writes nowhere, at real-time pace, and no MIDI device: for tests)
  [--startup-performance] (the startup Performance, not the one last open)
  [--play] (the startup Performance, its sequencer playing)
Channel indices are zero-based; list order defines logical graph channels.";

#[derive(Default)]
struct Options {
    audio: AudioConfiguration,
    socket: PathBuf,
    plugins: PathBuf,
    startup: bool,
    play: bool,
}

/// None: help was asked for.
fn options(arguments: impl Iterator<Item = std::ffi::OsString>) -> Result<Option<Options>, String> {
    let mut o = Options::default();
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        let name = argument.to_string_lossy().into_owned();
        let mut value = || arguments.next().ok_or_else(|| format!("Unknown or incomplete argument: {name}"));
        match name.as_str() {
            "--help" => return Ok(None),
            "--startup-performance" => o.startup = true,
            "--play" => o.play = true,
            "--socket" => o.socket = value()?.into(),
            "--plugins" => o.plugins = value()?.into(),
            "--managed" => return Err("--managed is not supported by this engine yet".into()),
            _ if AudioConfiguration::is_option(&name) => {
                let value = value()?.into_string().map_err(|_| format!("{name} takes UTF-8 text"))?;
                o.audio.set_option(&name, &value).map_err(|e| e.message().to_owned())?;
            }
            _ => return Err(format!("Unknown or incomplete argument: {name}")),
        }
    }
    if o.socket.as_os_str().is_empty() {
        return Err("--socket is required; its parent must be a private directory owned by this user".into());
    }
    Ok(Some(o))
}

fn main() -> ExitCode {
    process::ignore_tick_signal();
    let options = match options(std::env::args_os().skip(1)) {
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
    #[cfg(unix)]
    stop_on_signals();
    process::disable_transparent_huge_pages("oscairn-audio"); // the workers it starts inherit it
    // RFC 0035: on the audio cores before any thread or worker starts, so all of them are there. RFC 0025: at instrument and
    // above, locked and last in the out-of-memory order (not -1000: it may be the leak).
    for missed in [process::apply_cpu_policy(), process::apply_memory_policy(-999)] {
        if !missed.is_empty() {
            eprintln!("oscairn-audio: {missed}");
        }
    }
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("oscairn-audio: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(unix)]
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

/// RFC 0010: every plugin in a worker process, the worker beside this program; OSCAIRN_PLUGIN_WORKER overrides it (empty:
/// plugins run in the engine). RFC 0005: a plugin's presets are listed in the scan helper, never on the control thread.
fn place_plugins(folder: &Path) {
    let helper = |name: &str| Some(folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).filter(|file| file.is_file()).map(|file| file.to_string_lossy().into_owned());
    let mut policy = placement_policy();
    if std::env::var_os("OSCAIRN_PLUGIN_WORKER").is_none() {
        match helper("oscairn-plugin-worker") {
            Some(worker) => policy.worker = worker,
            None => eprintln!("oscairn-audio: no plugin worker found; plugins run in the engine"),
        }
    }
    if policy.scan.is_empty() {
        policy.scan = helper("oscairn-plugin-scan").unwrap_or_default();
    }
    set_placement_policy(policy);
}

/// Where the plugins are: `--plugins`, else plugins/ beside this program, else lib/clap beside its folder (an install).
fn plugin_folder(asked: PathBuf, folder: &Path) -> Result<PathBuf, String> {
    if !asked.as_os_str().is_empty() {
        return Ok(asked);
    }
    let installed = folder.parent().unwrap_or(folder).join("lib/clap");
    [folder.join("plugins"), installed].into_iter().find(|p| p.is_dir()).ok_or_else(|| "no plugins found; name their folder with --plugins".into())
}

/// The startup Performance (`oscairn_session_new`'s): a Synth part, the synth into the delay, and a Sequencer part whose step
/// sequencer plays the synth, with undo starting there.
// shortcut: Session::startup does this once the Rust renderer's and engine shell's branch is merged; use it, and its output names.
fn startup(rate: f64, frames: u32, layout: &AudioLayout, plugins: &Path) -> Result<Session, String> {
    let ports = |ports: &[AudioPort]| ports.iter().map(|p| Port { id: p.id, channels: p.channels }).collect();
    let mut session = Session::with_layout(rate, frames, ports(&layout.inputs), ports(&layout.outputs))?;
    session.set_bundled_plugins(vec![plugins.to_owned()]);
    let file = |name: &str| plugins.join(name).to_string_lossy().into_owned();
    let sequencer = session.add("sequencer", &file("oscairn-step-sequencer.clap"), "")?;
    let synth = session.add("synth", &file("oscairn-basic-synth.clap"), "")?;
    let delay = session.add("delay", &file("oscairn-delay.clap"), "")?;
    let synth_part = session.add_part("Synth", PartInput::default(), None)?;
    session.insert_into_part(synth_part, 0, synth, ChainPlace::default())?;
    session.insert_into_part(synth_part, 1, delay, ChainPlace::default())?;
    let sequencer_part = session.add_part("Sequencer", PartInput { kind: InputKind::None, ..PartInput::default() }, None)?;
    session.insert_into_part(sequencer_part, 0, sequencer, ChainPlace::default())?;
    session.connect_notes(sequencer, synth)?;
    session.commit()?;
    session.clear_history();
    Ok(session)
}

fn run(options: Options) -> Result<(), String> {
    let program = std::env::current_exe().and_then(|file| file.canonicalize()).map_err(|e| format!("this program's own folder is not known: {e}"))?;
    let folder = program.parent().unwrap_or(Path::new("/"));
    place_plugins(folder);
    let plugins = plugin_folder(options.plugins, folder)?;
    let mut engine = AudioEngine::new(options.audio, None, |rate, frames, layout| startup(rate, frames, layout, &plugins))?;

    let mut server = LocalServer::new();
    server.listen(&options.socket).map_err(|e| e.to_string())?;
    let waker = engine.control_loop();
    server.watch(move || waker.wake()).map_err(|e| format!("the control socket is not watched: {e}"))?;
    let _ = writeln!(std::io::stdout(), "oscairn-audio: listening on {}", options.socket.display());
    // Kept until the end: the server answers on it, though nothing reads the reply (the engine logs why one did not open).
    let _asked = if options.startup || options.play { None } else { reopen_last(&mut server) };
    if options.play {
        engine.with_session(|session| session.set_playing(true)); // the startup sequencer, which an open would stop
    }
    let stopping = || STOPPING.load(SeqCst);
    engine.run(stopping, |engine| {
        if !stopping() {
            engine.with_session(|session| server.poll(session, u64::try_from(process::steady_ns()).unwrap_or(0)));
        }
    });
    Ok(())
}

/// The Performance last open, asked for as a client would, so the server answers the others while it loads.
fn reopen_last(server: &mut LocalServer) -> Option<UnixStream> {
    let mut ask = || -> std::io::Result<Option<UnixStream>> {
        let (theirs, mut ours) = socket_pair()?;
        if !server.adopt(theirs) {
            return Ok(None);
        }
        ours.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"performance.reopen\",\"params\":{}}\n")?;
        ours.shutdown(Shutdown::Write)?; // the server answers, then lets the connection go
        Ok(Some(ours))
    };
    ask().unwrap_or_else(|e| {
        eprintln!("oscairn-audio: the last Performance is not reopened: {e}");
        None
    })
}
