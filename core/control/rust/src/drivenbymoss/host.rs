// SPDX-License-Identifier: AGPL-3.0-or-later
//! The DrivenByMoss host in the Session (RFC drivenbymoss (draft), "Where it runs"): a controller
//! instance for each MIDI input whose name is a one-port controller's in the library's catalog,
//! ticked every [`TICK_MS`] on the control thread as the Bitwig host ticks its extension:
//! its MIDI in, the model reported, `tick`, then what it asked for carried out on the Session.
//!
//! The library runs on a thread of its own: its objects are not `Send` and it keeps some state per
//! thread, while the Session moves between threads. The control thread hands it the controllers'
//! MIDI and a snapshot of the model each tick, and carries out what comes back at its next service
//! (5 ms). The note input is the control thread's: a pad plays without waiting for the library.
//!
//! Shortcuts until the RFC's later steps:
//! - The note input plays on the control thread, not the MIDI thread, into the parts that take
//!   the controller's input, not only the selected part (step 3, notes into one part).
//! - Of the library's commands the host carries out the transport, the tempo, undo, the track bank
//!   and the tracks' selection, level and mute; the device, clip and launcher come with steps 4
//!   and 5. The others are logged once each.
//! - It is switched on by `OSCAIRN_DRIVENBYMOSS=1` in the engine's environment (step 6: settings).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use drivenbymoss::backend::BackendCall;
use drivenbymoss::protocol::{Arg, Cmd};

use super::report::{self, View};
use super::{controller_for_input, Instance, TICK_MS};
use crate::session::{MidiEndpoint, Session};

/// The bytes of sysex sent each service (5 ms): about 200 KB/s, so a display's update cannot hold
/// up the control thread.
pub const SYSEX_BYTES_PER_SERVICE: usize = 1024;

/// Where the host sends a controller's MIDI: the output's name and the message.
pub type MidiOut = Box<dyn FnMut(&str, &[u8]) + Send>;

/// The note input the library set up (`set_note_input_*`): the hex prefixes of the messages it
/// takes, and the key and velocity each plays (a key below 0 plays nothing).
#[derive(Debug, Clone)]
struct NoteInput {
    filters: Vec<(u32, u32)>, // nibbles, value
    keys: [i16; 128],
    velocities: [i16; 128],
}

impl Default for NoteInput {
    fn default() -> Self {
        let identity: [i16; 128] = std::array::from_fn(|i| i as i16);
        NoteInput { filters: Vec::new(), keys: identity, velocities: identity }
    }
}

impl NoteInput {
    fn set_filters(&mut self, prefixes: &[String]) {
        self.filters = prefixes
            .iter()
            .filter(|p| !p.is_empty() && p.len() <= 6)
            .filter_map(|p| u32::from_str_radix(p, 16).ok().map(|v| (p.len() as u32, v)))
            .take(32)
            .collect();
    }
    fn set_table(table: &mut [i16; 128], values: &[i32]) {
        if values.len() == 128 {
            for (to, v) in table.iter_mut().zip(values) {
                *to = (*v).clamp(-1, 127) as i16;
            }
        }
    }
    fn matches(&self, m: [u8; 3]) -> bool {
        let message = u32::from(m[0]) << 16 | u32::from(m[1]) << 8 | u32::from(m[2]);
        self.filters.iter().any(|&(nibbles, value)| (1..=6).contains(&nibbles) && message >> (4 * (6 - nibbles)) == value)
    }
}

/// One controller on one input.
struct Bound {
    id: u32,
    input: String,
    output: String,
    /// Why the library stopped this controller, once it did.
    failed: Option<String>,
    created: Instant,
    next: Duration,
    note: NoteInput,
    /// By channel and key as pressed: the key each press played (+1; 0 none), so the release goes
    /// to it after the tables changed. `raw`: those the library played (`process_midi_arg`).
    held: Vec<u8>,
    raw: Vec<u8>,
    /// The velocity each played key sounds with, for the pads' lighting.
    velocity: [u8; 128],
    sysex: VecDeque<Vec<u8>>,
    track_offset: u32,
    unhandled: BTreeSet<String>,
}

/// What the control thread asks of the library's thread.
enum ToLibrary {
    Start { id: u32, uuid: String, dir: PathBuf },
    Stop(u32),
    Midi(u32, Vec<u8>),
    Tick { id: u32, elapsed: Duration, model: Box<report::Model> },
    ReportAgain(u32, String),
    Sync(u64),
}

/// What comes back: what a controller asked for, in order.
enum FromLibrary {
    Calls { id: u32, calls: Vec<BackendCall>, notices: Vec<String>, log: Vec<String>, failed: Option<String> },
    Synced(u64),
}

/// The library's thread, ended and joined when dropped.
struct Library {
    to: Option<Sender<ToLibrary>>,
    from: Receiver<FromLibrary>,
    thread: Option<JoinHandle<()>>,
}

impl Library {
    fn new() -> Option<Library> {
        let (to, inbox) = channel();
        let (outbox, from) = channel();
        let thread = std::thread::Builder::new().name("oscairn-dbm".into()).spawn(move || run_library(&inbox, &outbox));
        match thread {
            Ok(thread) => Some(Library { to: Some(to), from, thread: Some(thread) }),
            Err(e) => {
                eprintln!("oscairn: DrivenByMoss: no thread: {e}");
                None
            }
        }
    }
    fn send(&self, message: ToLibrary) {
        if let Some(to) = &self.to {
            let _ = to.send(message);
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.to = None; // its loop ends
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The library's thread: the instances, each call answered with what the controller asked.
fn run_library(inbox: &Receiver<ToLibrary>, outbox: &Sender<FromLibrary>) {
    let mut instances: BTreeMap<u32, Instance> = BTreeMap::new();
    let version = concat!("Oscairn ", env!("CARGO_PKG_VERSION"));
    while let Ok(message) = inbox.recv() {
        let (id, notify) = match message {
            ToLibrary::Start { id, uuid, dir } => {
                match Instance::new(&uuid, &dir, version) {
                    Ok(mut instance) => {
                        instance.set_time(Duration::ZERO);
                        instance.start();
                        instances.insert(id, instance);
                    }
                    Err(e) => {
                        let _ = outbox.send(FromLibrary::Calls { id, calls: Vec::new(), notices: Vec::new(), log: Vec::new(), failed: Some(e) });
                        continue;
                    }
                }
                (id, false)
            }
            ToLibrary::Stop(id) => {
                instances.remove(&id); // its last MIDI is not sent: the port goes with it
                continue;
            }
            ToLibrary::Midi(id, bytes) => {
                if let Some(i) = instances.get_mut(&id) {
                    i.midi_in(&bytes);
                }
                (id, false)
            }
            ToLibrary::Tick { id, elapsed, model } => {
                if let Some(i) = instances.get_mut(&id) {
                    i.set_time(elapsed);
                    i.report(&model);
                    i.tick();
                }
                (id, true)
            }
            ToLibrary::ReportAgain(id, prefix) => {
                if let Some(i) = instances.get_mut(&id) {
                    i.report_again(&prefix);
                }
                continue;
            }
            ToLibrary::Sync(n) => {
                let _ = outbox.send(FromLibrary::Synced(n));
                continue;
            }
        };
        let Some(i) = instances.get_mut(&id) else { continue };
        let calls = i.take_calls();
        let notices = if notify { i.take_notifications() } else { Vec::new() };
        let log = i.take_log();
        let failed = i.failed().map(str::to_owned);
        if !calls.is_empty() || !notices.is_empty() || !log.is_empty() || failed.is_some() {
            let _ = outbox.send(FromLibrary::Calls { id, calls, notices, log, failed });
        }
    }
}

/// The controllers the Session runs.
pub struct Host {
    enabled: bool,
    controllers: Vec<Bound>,
    output: Option<MidiOut>,
    config_dir: Option<PathBuf>,
    library: Option<Library>,
    next_id: u32,
    synced: u64,
    /// Counts the Performances loaded, as far as the host sees them.
    pub performances: u64,
}

impl Default for Host {
    fn default() -> Self {
        let enabled = std::env::var("OSCAIRN_DRIVENBYMOSS").is_ok_and(|v| !v.is_empty() && v != "0");
        Host { enabled, controllers: Vec::new(), output: None, config_dir: None, library: None, next_id: 0, synced: 0, performances: 0 }
    }
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").field("enabled", &self.enabled).field("inputs", &self.inputs()).finish()
    }
}

impl Host {
    /// Switched on or off (`OSCAIRN_DRIVENBYMOSS`), with the folder of the controllers'
    /// configuration files (default: `drivenbymoss` in the data home). Takes effect at the next
    /// [`Host::bind`].
    pub fn configure(&mut self, enabled: bool, config_dir: Option<PathBuf>) {
        self.enabled = enabled;
        self.config_dir = config_dir;
    }

    /// Where the controllers' MIDI goes; none: nowhere.
    pub fn set_output(&mut self, output: Option<MidiOut>) {
        self.output = output;
    }

    /// The inputs bound to a controller: the parts do not play their messages.
    pub fn inputs(&self) -> Vec<String> {
        self.controllers.iter().map(|c| c.input.clone()).collect()
    }

    /// Binds a controller to each input the catalog names, and lets go of those whose input went.
    pub fn bind(&mut self, inputs: &[MidiEndpoint]) {
        let wanted: Vec<(String, super::Controller, String)> = if self.enabled {
            inputs.iter().filter_map(|i| controller_for_input(&i.name).map(|(c, out)| (i.name.clone(), c, out))).collect()
        } else {
            Vec::new()
        };
        let library = &self.library;
        self.controllers.retain(|c| {
            let keep = wanted.iter().any(|(input, ..)| *input == c.input);
            if !keep {
                if let Some(l) = library {
                    l.send(ToLibrary::Stop(c.id));
                }
            }
            keep
        });
        for (input, controller, output) in wanted {
            if self.controllers.iter().any(|c| c.input == input) {
                continue;
            }
            let dir = self.config_dir.clone().or_else(|| crate::files::data_home().ok().map(|d| d.join("drivenbymoss")));
            let Some(dir) = dir else { continue };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                eprintln!("oscairn: DrivenByMoss: no folder {}: {e}", dir.display());
                continue;
            }
            if self.library.is_none() {
                self.library = Library::new();
            }
            let Some(library) = &self.library else { continue };
            self.next_id += 1;
            let id = self.next_id;
            library.send(ToLibrary::Start { id, uuid: controller.uuid.clone(), dir });
            eprintln!("oscairn: DrivenByMoss {} {} on {input} (out: {output})", controller.vendor, controller.model);
            self.controllers.push(Bound {
                id,
                input,
                output,
                failed: None,
                created: Instant::now(),
                next: Duration::ZERO,
                note: NoteInput::default(),
                held: vec![0; 16 * 128],
                raw: vec![0; 16 * 128],
                velocity: [0; 128],
                sysex: VecDeque::new(),
                track_offset: 0,
                unhandled: BTreeSet::new(),
            });
        }
        if self.controllers.is_empty() {
            self.library = None;
        }
    }

    /// A message from an input; false when no controller is bound to it. Control thread.
    pub fn midi(&mut self, session: &mut Session, input: &str, bytes: &[u8]) -> bool {
        let Some(c) = self.controllers.iter_mut().find(|c| c.input == input) else { return false };
        if bytes.is_empty() {
            return true;
        }
        if let Some(l) = &self.library {
            l.send(ToLibrary::Midi(c.id, bytes.to_vec()));
        }
        let status = bytes.first().copied().unwrap_or(0);
        if (0x80..0xF0).contains(&status) {
            let m = [status, bytes.get(1).copied().unwrap_or(0) & 127, bytes.get(2).copied().unwrap_or(0) & 127];
            if c.note.matches(m) {
                play_input(c, session, m);
            }
        }
        true
    }

    /// What the controllers asked since the last service carried out, then their tick, each every
    /// [`TICK_MS`], and their paced sysex. `now` is the control thread's clock.
    pub fn service(&mut self, session: &mut Session, now: Instant) {
        let Host { controllers, output, performances, library, .. } = self;
        let Some(library) = library else { return };
        while let Ok(reply) = library.from.try_recv() {
            answer(controllers, library, session, output, reply);
        }
        for c in controllers.iter_mut().filter(|c| c.failed.is_none()) {
            let elapsed = now.saturating_duration_since(c.created);
            if elapsed >= c.next {
                tick(c, library, session, *performances, elapsed);
                c.next = (c.next + Duration::from_millis(TICK_MS)).max(elapsed + Duration::from_millis(1));
            }
        }
        for c in controllers.iter_mut() {
            pace(c, output);
        }
    }

    /// Waits until the library's thread has answered everything asked so far, and carries the
    /// answers out (tests; at most `timeout`). False: it did not answer in time.
    pub fn sync(&mut self, session: &mut Session, timeout: Duration) -> bool {
        let Host { controllers, output, library, synced, .. } = self;
        let Some(library) = library else { return true };
        *synced += 1;
        library.send(ToLibrary::Sync(*synced));
        let until = Instant::now() + timeout;
        loop {
            match library.from.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(FromLibrary::Synced(n)) if n == *synced => return true,
                Ok(reply) => answer(controllers, library, session, output, reply),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// The keys a controller's note input plays now, with their velocities.
    pub fn playing_notes(&self, input: &str) -> Vec<(u8, u8)> {
        self.controllers
            .iter()
            .filter(|c| c.input == input)
            .flat_map(|c| c.velocity.iter().enumerate().filter(|(_, v)| **v > 0).map(|(k, v)| (k as u8, *v)))
            .collect()
    }

    /// Why a controller stopped, by its input, for those that failed.
    pub fn failures(&self) -> Vec<(String, String)> {
        self.controllers.iter().filter_map(|c| c.failed.clone().map(|f| (c.input.clone(), f))).collect()
    }
}

/// What a controller asked for, carried out.
fn answer(controllers: &mut [Bound], library: &Library, session: &mut Session, output: &mut Option<MidiOut>, reply: FromLibrary) {
    let FromLibrary::Calls { id, calls, notices, log, failed } = reply else { return };
    let Some(c) = controllers.iter_mut().find(|c| c.id == id) else { return };
    for call in calls {
        carry(c, library, session, output, call);
    }
    for notice in notices {
        eprintln!("oscairn: DrivenByMoss {}: {notice}", c.input);
    }
    for line in log {
        eprintln!("oscairn: DrivenByMoss {}: {line}", c.input);
    }
    if let (Some(why), None) = (failed, &c.failed) {
        eprintln!("oscairn: DrivenByMoss {}: {why}", c.input);
        c.failed = Some(why);
    }
}

/// A press or release of the note input: translated by the tables, played into the parts that
/// take the controller's input; a release goes where its press went.
fn play_input(c: &mut Bound, session: &mut Session, m: [u8; 3]) {
    let (kind, channel, key, value) = (m[0] & 0xF0, m[0] & 15, m[1], m[2]);
    let at = usize::from(channel) * 128 + usize::from(key);
    let Some(&held) = c.held.get(at) else { return };
    if held != 0 {
        if let Some(h) = c.held.get_mut(at) {
            *h = 0;
        }
        release(c, session, held - 1, channel);
    }
    if kind != 0x90 || value == 0 {
        return;
    }
    let (Some(&to), Some(&velocity)) = (c.note.keys.get(usize::from(key)), c.note.velocities.get(usize::from(value))) else { return };
    if to < 0 || velocity <= 0 {
        return; // blocked: plays nothing
    }
    let (to, velocity) = (to as u8, velocity as u8);
    if session.note_from(true, i32::from(to), f64::from(velocity) / 127.0, i32::from(channel), &c.input).unwrap_or(false) {
        if let Some(h) = c.held.get_mut(at) {
            *h = to + 1;
        }
        if let Some(v) = c.velocity.get_mut(usize::from(to)) {
            *v = velocity;
        }
    }
}

fn release(c: &mut Bound, session: &mut Session, key: u8, channel: u8) {
    let _ = session.note_from(false, i32::from(key), 0.0, i32::from(channel), &c.input);
    let still = c.held.iter().chain(&c.raw).any(|&h| h == key + 1);
    if !still {
        if let Some(v) = c.velocity.get_mut(usize::from(key)) {
            *v = 0;
        }
    }
}

fn tick(c: &mut Bound, library: &Library, session: &Session, performances: u64, elapsed: Duration) {
    let view = View {
        selected_part: session.control_part(),
        track_offset: c.track_offset,
        playing_notes: c.velocity.iter().enumerate().filter(|(_, v)| **v > 0).map(|(k, v)| (k as u8, *v)).collect(),
        no_drum: false,
        performances,
    };
    library.send(ToLibrary::Tick { id: c.id, elapsed, model: Box::new(report::model(session, &view)) });
}

fn carry(c: &mut Bound, library: &Library, session: &mut Session, output: &mut Option<MidiOut>, call: BackendCall) {
    match call {
        BackendCall::Command(cmd) => command(c, library, session, &cmd.cmd()),
        BackendCall::SendMidi(0, bytes) if !bytes.is_empty() => {
            if bytes.first() == Some(&0xF0) {
                c.sysex.push_back(bytes);
            } else if let Some(out) = output.as_mut() {
                out(&c.output, &bytes);
            }
        }
        // A note as if played on the controller (a chord's other notes), untranslated.
        BackendCall::Midi(0, status, data1, data2) => {
            let (kind, channel, key, value) = ((status & 0xF0) as u8, (status & 15) as u8, (data1 & 127) as u8, (data2 & 127) as u8);
            if kind != 0x80 && kind != 0x90 {
                return;
            }
            let at = usize::from(channel) * 128 + usize::from(key);
            if let Some(&held) = c.raw.get(at) {
                if held != 0 {
                    if let Some(h) = c.raw.get_mut(at) {
                        *h = 0;
                    }
                    release(c, session, held - 1, channel);
                }
            }
            if kind == 0x90 && value > 0 && session.note_from(true, i32::from(key), f64::from(value) / 127.0, i32::from(channel), &c.input).unwrap_or(false) {
                if let Some(h) = c.raw.get_mut(at) {
                    *h = key + 1;
                }
                if let Some(v) = c.velocity.get_mut(usize::from(key)) {
                    *v = value;
                }
            }
        }
        BackendCall::NoteInputFilters(0, 0, filters) => c.note.set_filters(&filters),
        BackendCall::KeyTranslation(0, 0, table) => NoteInput::set_table(&mut c.note.keys, &table),
        BackendCall::VelocityTranslation(0, 0, table) => NoteInput::set_table(&mut c.note.velocities, &table),
        _ => {}
    }
}

/// A command of the library, in its legacy form (processor, command, argument), as the Bitwig
/// host's `CommandHandler` takes it.
fn command(c: &mut Bound, library: &Library, session: &mut Session, cmd: &Cmd<'_>) {
    if matches!(cmd, Cmd::Refresh {}) {
        return; // the instance reports everything again
    }
    let legacy = cmd.legacy();
    let (processor, what) = (legacy.processor.id(), legacy.command.as_str());
    let number = match &legacy.arg {
        Arg::Int(v) => Some(f64::from(*v)),
        Arg::Double(v) => Some(*v),
        _ => None,
    };
    if carried(c, library, session, processor, what, number) {
        return;
    }
    // Logged once per kind, the numbers in it as #.
    let mut key = format!("{processor} {what}");
    key = key.chars().map(|ch| if ch.is_ascii_digit() { '#' } else { ch }).collect();
    while key.contains("##") {
        key = key.replace("##", "#");
    }
    if c.unhandled.insert(key.clone()) {
        eprintln!("oscairn: DrivenByMoss {}: not handled: {key}", c.input);
    }
}

fn carried(c: &mut Bound, library: &Library, session: &mut Session, processor: &str, what: &str, number: Option<f64>) -> bool {
    let again = |prefix: &str| library.send(ToLibrary::ReportAgain(c.id, prefix.to_owned()));
    match (processor, what) {
        ("play", "") => {
            let playing = session.transport_state().playing;
            session.set_playing(!playing);
            true
        }
        ("stop", "") => {
            session.set_playing(false);
            true
        }
        ("tempo", _) => {
            let tempo = session.transport_state().tempo;
            let to = match (what, number) {
                ("", Some(v)) => v,
                ("+", _) => tempo + 0.01,
                ("-", _) => tempo - 0.01,
                ("++", _) => tempo + 1.0,
                ("--", _) => tempo - 1.0,
                _ => return false,
            };
            let _ = session.set_tempo(to.clamp(20.0, 999.0));
            again("/tempo");
            true
        }
        ("undo", "") => session.undo().is_ok(),
        ("redo", "") => session.redo().is_ok(),
        ("bank", "track") => {
            if let Some(v) = number {
                c.track_offset = v.max(0.0) as u32;
            }
            true
        }
        ("bank", _) => true, // scenes and effect tracks: none reported
        ("track", _) => {
            let Some((position, rest)) = what.split_once('/') else { return false };
            let Ok(position) = position.parse::<usize>() else { return false };
            let Some(part) = session.parts().get(position).map(|p| (p.id, p.level, p.mute)) else { return false };
            let (id, level, mute) = part;
            let prefix = format!("/track/{position}/");
            match (rest, number) {
                ("select", _) => session.set_control_view(crate::session::ControlView { part: Some(id), ..Default::default() }).is_ok(),
                ("volume", Some(v)) => {
                    let ok = session.set_part_level(id, v.clamp(0.0, 1.0), mute).is_ok();
                    again(&prefix);
                    ok
                }
                ("mute", Some(v)) => {
                    let ok = session.set_part_level(id, level, v >= 0.5).is_ok();
                    again(&prefix);
                    ok
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// Sends the queued sysex, at most [`SYSEX_BYTES_PER_SERVICE`] a service (always one message).
fn pace(c: &mut Bound, output: &mut Option<MidiOut>) {
    let mut sent = 0;
    while let Some(next) = c.sysex.front() {
        if sent > 0 && sent + next.len() > SYSEX_BYTES_PER_SERVICE {
            break;
        }
        sent += next.len();
        if let (Some(message), Some(out)) = (c.sysex.pop_front(), output.as_mut()) {
            out(&c.output, &message);
        }
    }
}
