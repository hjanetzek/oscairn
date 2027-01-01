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
//!
//! A controller the library drives itself over USB (the Maschine Mk2 and JAM, [`usb_controllers`])
//! is bound when its device is connected, checked once a second, unless a MIDI port already binds
//! it. It has no MIDI port: the library reads the device on its thread, polled every
//! [`USB_POLL`], applies the note input itself and hands back the notes to play, which play as
//! the built-in keys' notes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use drivenbymoss::backend::{BackendCall, Processor};
use drivenbymoss::protocol::{Arg, Cmd, Dir, GridId};

use super::report::{self, View};
use super::{controller_for_input, usb_controllers, usb_devices, Instance, UsbController, TICK_MS};
use super::{device, sequencer};
use crate::session::{MidiEndpoint, Session};

/// The bytes of sysex sent each service (5 ms): about 200 KB/s, so a display's update cannot hold
/// up the control thread.
pub const SYSEX_BYTES_PER_SERVICE: usize = 1024;

/// How often the library's thread reads a USB controller's device between messages.
pub const USB_POLL: Duration = Duration::from_millis(2);

/// How often the host looks for USB controllers being connected or gone.
pub const USB_SCAN: Duration = Duration::from_secs(1);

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
    /// The MIDI input it is bound to, or `usb:<vendor>:<product>` for a USB controller.
    input: String,
    output: String,
    /// The MIDI input its notes play as: its own, none (the built-in keys) for a USB controller.
    notes_from: String,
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
    /// The part each played key's note on went to (0: every part taking the input), so its release does too after the
    /// selection moved.
    parts: [u32; 128],
    sysex: VecDeque<Vec<u8>>,
    track_offset: u32,
    unhandled: BTreeSet<String>,
    /// Step 4: the pattern the cursor clip shows, as the controller chose it (a launch or select); None: the playing one.
    pattern: Option<u32>,
    /// The step grids the controller's views asked for (its model setup's note clips), and no drum device wanted.
    grids: Vec<(u16, u16)>,
    no_drum: bool,
    /// Each grid's first step shown (the page the controller scrolled to), by its steps and rows.
    offsets: BTreeMap<(u16, u16), u32>,
    /// The cursor device's page shown, and the part it was chosen for (another part shows its first page).
    page: usize,
    page_part: u32,
}

impl Bound {
    fn new(id: u32, input: String, output: String, notes_from: String) -> Bound {
        Bound {
            id,
            input,
            output,
            notes_from,
            failed: None,
            created: Instant::now(),
            next: Duration::ZERO,
            note: NoteInput::default(),
            held: vec![0; 16 * 128],
            raw: vec![0; 16 * 128],
            velocity: [0; 128],
            parts: [0; 128],
            sysex: VecDeque::new(),
            track_offset: 0,
            unhandled: BTreeSet::new(),
            pattern: None,
            grids: Vec::new(),
            no_drum: false,
            offsets: BTreeMap::new(),
            page: 0,
            page_part: 0,
        }
    }
}

/// What the control thread asks of the library's thread.
enum ToLibrary {
    Start { id: u32, uuid: String, dir: PathBuf, usb: bool },
    Stop(u32),
    Midi(u32, Vec<u8>),
    Tick { id: u32, elapsed: Duration, model: Box<report::Model> },
    ReportAgain(u32, String),
    Sync(u64),
}

/// What comes back: what a controller asked for, in order.
enum FromLibrary {
    Calls {
        id: u32,
        calls: Vec<BackendCall>,
        notices: Vec<String>,
        log: Vec<String>,
        failed: Option<String>,
    },
    Synced(u64),
    /// The controller's model setup (its JSON), once it runs: the note clips its views asked for, the drum device.
    Setup {
        id: u32,
        json: String,
    },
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
    let mut usb: BTreeSet<u32> = BTreeSet::new();
    let version = concat!("Oscairn ", env!("CARGO_PKG_VERSION"));
    loop {
        // With a USB controller, its device is read between messages: a pad plays at once.
        let message = if usb.is_empty() {
            match inbox.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        } else {
            match inbox.recv_timeout(USB_POLL) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        for &id in &usb {
            if let Some(i) = instances.get_mut(&id) {
                if i.poll_devices() > 0 {
                    flush(outbox, id, i, false);
                }
            }
        }
        let Some(message) = message else { continue };
        let (id, notify) = match message {
            ToLibrary::Start { id, uuid, dir, usb: over_usb } => {
                match Instance::new(&uuid, &dir, version) {
                    Ok(mut instance) => {
                        if over_usb {
                            instance.enable_device_transport();
                            usb.insert(id);
                        }
                        instance.set_time(Duration::ZERO);
                        instance.start();
                        let _ = outbox.send(FromLibrary::Setup { id, json: instance.model_setup() });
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
                usb.remove(&id);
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
        if let Some(i) = instances.get_mut(&id) {
            flush(outbox, id, i, notify);
        }
    }
}

/// What an instance asked for since the last time, to the control thread.
fn flush(outbox: &Sender<FromLibrary>, id: u32, i: &mut Instance, notify: bool) {
    let calls = i.take_calls();
    let notices = if notify { i.take_notifications() } else { Vec::new() };
    let log = i.take_log();
    let failed = i.failed().map(str::to_owned);
    if !calls.is_empty() || !notices.is_empty() || !log.is_empty() || failed.is_some() {
        let _ = outbox.send(FromLibrary::Calls { id, calls, notices, log, failed });
    }
}

/// The controllers the Session runs.
pub struct Host {
    enabled: bool,
    /// Whether it looks for USB controllers (off in tests: the machine's own devices).
    usb_scan: bool,
    /// Whether a USB controller's instance drives its device (off in tests).
    device_transport: bool,
    controllers: Vec<Bound>,
    output: Option<MidiOut>,
    config_dir: Option<PathBuf>,
    library: Option<Library>,
    next_id: u32,
    synced: u64,
    /// The MIDI inputs as last bound, and the USB controllers connected as last scanned.
    midi_inputs: Vec<MidiEndpoint>,
    usb: Vec<UsbController>,
    scanned: Option<Instant>,
    scans: u64,
    /// Counts the Performances loaded, as far as the host sees them.
    pub performances: u64,
}

/// Switched off, with nothing scanned: cheap, as the Session swaps a default in while it lends its host out on every
/// service tick (`std::mem::take`). The Session's own host is [`Host::from_env`].
impl Default for Host {
    fn default() -> Self {
        Host {
            enabled: false,
            usb_scan: true,
            device_transport: true,
            controllers: Vec::new(),
            output: None,
            config_dir: None,
            library: None,
            next_id: 0,
            synced: 0,
            midi_inputs: Vec::new(),
            usb: Vec::new(),
            scanned: None,
            performances: 0,
            scans: 0,
        }
    }
}

impl Host {
    /// The Session's host: switched on by `OSCAIRN_DRIVENBYMOSS`, the USB controllers looked for at once, so they are
    /// known before the engine opens its MIDI ports (claimed_ports).
    pub fn from_env() -> Host {
        let mut host = Host { enabled: std::env::var("OSCAIRN_DRIVENBYMOSS").is_ok_and(|v| !v.is_empty() && v != "0"), ..Host::default() };
        if host.enabled {
            host.scan_usb(Instant::now());
        }
        host
    }

    /// How often the USB controllers were looked for (once a second at most while running).
    pub fn usb_scans(&self) -> u64 {
        self.scans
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
    pub fn configure(&mut self, enabled: bool, usb: bool, config_dir: Option<PathBuf>) {
        self.enabled = enabled;
        self.usb_scan = usb;
        self.config_dir = config_dir;
        if !usb {
            self.usb.clear();
        }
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
        self.midi_inputs = inputs.to_vec();
        if self.enabled && self.usb_scan && self.scanned.is_none() {
            self.scan_usb(Instant::now());
        }
        // (the key it is bound by, the controller, its output, over USB)
        let mut wanted: Vec<(String, super::Controller, String, bool)> = Vec::new();
        if self.enabled {
            for i in inputs {
                if let Some((c, out)) = controller_for_input(&i.name) {
                    wanted.push((i.name.clone(), c, out, false));
                }
            }
            for u in &self.usb {
                if wanted.iter().any(|(_, c, ..)| c.uuid == u.uuid) {
                    continue; // its MIDI port binds it (dbm-nihost's ports)
                }
                let c = super::Controller {
                    uuid: u.uuid.clone(),
                    vendor: u.vendor.clone(),
                    model: u.model.clone(),
                    midi_inputs: 0,
                    midi_outputs: 0,
                    linux_ports: Vec::new(),
                };
                wanted.push((format!("usb:{:04x}:{:04x}", u.vendor_id, u.product_id), c, String::new(), true));
            }
        }
        let library = &self.library;
        self.controllers.retain(|c| {
            let keep = wanted.iter().any(|(input, ..)| *input == c.input);
            if !keep {
                eprintln!("oscairn: DrivenByMoss: {} gone", c.input);
                if let Some(l) = library {
                    l.send(ToLibrary::Stop(c.id));
                }
            }
            keep
        });
        for (input, controller, output, usb) in wanted {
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
            library.send(ToLibrary::Start { id, uuid: controller.uuid.clone(), dir, usb: usb && self.device_transport });
            eprintln!("oscairn: DrivenByMoss {} {} on {input} (out: {output})", controller.vendor, controller.model);
            let notes_from = if usb { String::new() } else { input.clone() };
            self.controllers.push(Bound::new(id, input, output, notes_from));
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
        if self.enabled && self.usb_scan && self.scanned.is_none_or(|at| now.saturating_duration_since(at) >= USB_SCAN) && self.scan_usb(now) {
            let inputs = std::mem::take(&mut self.midi_inputs);
            self.bind(&inputs);
        }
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

    /// The MIDI ports the host must not open (by the start of their names): those of the devices
    /// the library drives over USB.
    pub fn claimed_ports(&self) -> Vec<String> {
        if !self.enabled {
            return Vec::new();
        }
        self.usb.iter().filter_map(|u| u.midi_port.map(str::to_owned)).collect()
    }

    /// Looks for the USB controllers connected; true when that changed.
    fn scan_usb(&mut self, now: Instant) -> bool {
        self.scanned = Some(now);
        self.scans += 1;
        let devices = usb_devices();
        let connected: Vec<UsbController> = usb_controllers().into_iter().filter(|u| devices.contains(&(u.vendor_id, u.product_id))).collect();
        let changed = connected != self.usb;
        self.usb = connected;
        changed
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
    let (id, calls, notices, log, failed) = match reply {
        FromLibrary::Calls { id, calls, notices, log, failed } => (id, calls, notices, log, failed),
        FromLibrary::Setup { id, json } => {
            if let Some(c) = controllers.iter_mut().find(|c| c.id == id) {
                (c.grids, c.no_drum) = setup(&json);
            }
            return;
        }
        FromLibrary::Synced(_) => return,
    };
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
    if note_on(c, session, to, velocity, channel) {
        if let Some(h) = c.held.get_mut(at) {
            *h = to + 1;
        }
        if let Some(v) = c.velocity.get_mut(usize::from(to)) {
            *v = velocity;
        }
    }
}

/// A controller's note on, as Bitwig plays a controller's notes on the selected track: to the selected part (the
/// cursor device's, `selected_part`), where it takes notes from the input; else to every part that does. Whether it played.
fn note_on(c: &mut Bound, session: &mut Session, key: u8, velocity: u8, channel: u8) -> bool {
    let (k, v, ch, part) = (i32::from(key), f64::from(velocity) / 127.0, i32::from(channel), selected_part(session));
    let (played, to) = match session.note_to_part(true, k, v, ch, &c.notes_from, part) {
        Ok(played) if part != 0 => (played, part),
        _ => (session.note_from(true, k, v, ch, &c.notes_from).unwrap_or(false), 0),
    };
    if played {
        if let Some(p) = c.parts.get_mut(usize::from(key)) {
            *p = to;
        }
    }
    played
}

fn release(c: &mut Bound, session: &mut Session, key: u8, channel: u8) {
    let part = c.parts.get(usize::from(key)).copied().unwrap_or(0);
    // To the part its note on went to; one gone meanwhile (removed, or no longer taking notes): to every part.
    if part == 0 || session.note_to_part(false, i32::from(key), 0.0, i32::from(channel), &c.notes_from, part).is_err() {
        let _ = session.note_from(false, i32::from(key), 0.0, i32::from(channel), &c.notes_from);
    }
    let still = c.held.iter().chain(&c.raw).any(|&h| h == key + 1);
    if !still {
        if let Some(v) = c.velocity.get_mut(usize::from(key)) {
            *v = 0;
        }
        if let Some(p) = c.parts.get_mut(usize::from(key)) {
            *p = 0;
        }
    }
}

/// The note clips (steps by rows) a model setup's JSON asks for, and whether it wants no drum device.
fn setup(json: &str) -> (Vec<(u16, u16)>, bool) {
    use crate::json::Value;
    let Some(doc) = crate::json::parse(json.as_bytes()) else { return (Vec::new(), false) };
    let number = |v: &Value| match v {
        Value::Number(n) => n.parse::<u16>().ok(),
        _ => None,
    };
    let grids = match doc.member("noteClips") {
        Some(Value::Array(clips)) => clips
            .iter()
            .filter_map(|c| match c {
                Value::Array(pair) => Some((number(pair.first()?)?, number(pair.get(1)?)?)),
                _ => None,
            })
            .filter(|(steps, rows)| *steps > 0 && *rows > 0)
            .collect(),
        _ => Vec::new(),
    };
    (grids, matches!(doc.member("wantsDrumDevice"), Some(Value::Bool(false))))
}

fn tick(c: &mut Bound, library: &Library, session: &Session, performances: u64, elapsed: Duration) {
    let part = selected_part(session);
    if part != c.page_part {
        (c.page, c.page_part) = (0, part);
    }
    let view = View {
        page: c.page,
        selected_part: session.control_part(),
        track_offset: c.track_offset,
        playing_notes: c.velocity.iter().enumerate().filter(|(_, v)| **v > 0).map(|(k, v)| (k as u8, *v)).collect(),
        no_drum: c.no_drum,
        performances,
        pattern: c.pattern,
        grids: c.grids.iter().map(|&(steps, rows)| (steps, rows, c.offsets.get(&(steps, rows)).copied().unwrap_or(0))).collect(),
    };
    library.send(ToLibrary::Tick { id: c.id, elapsed, model: Box::new(report::model(session, &view)) });
}

/// `OSCAIRN_DBM_TRACE=1`: the notes and commands the library hands the host, to stderr (the engine's log), for finding
/// out on the hardware what arrives.
fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("OSCAIRN_DBM_TRACE").is_ok_and(|v| !v.is_empty() && v != "0"))
}

fn carry(c: &mut Bound, library: &Library, session: &mut Session, output: &mut Option<MidiOut>, call: BackendCall) {
    if trace() && !matches!(call, BackendCall::SendMidi(..)) {
        eprintln!("oscairn: DBM trace {}: {call:?}", c.input);
    }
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
            if kind == 0x90 && value > 0 && note_on(c, session, key, value, channel) {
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
    if device_command(c, library, session, cmd) || sequencer_command(c, session, cmd) {
        return;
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
            let Some(part) = session.parts().get(position).map(|p| (p.id, p.level, p.mute, p.pan)) else { return false };
            let (id, level, mute, pan) = part;
            let prefix = format!("/track/{position}/");
            let Some((rest, number)) = absolute(rest, number, level, pan) else { return false };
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
                ("pan", Some(v)) => {
                    let ok = session.set_part_pan(id, pan_from(v.clamp(0.0, 1.0))).is_ok();
                    again(&prefix);
                    ok
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// A track's value command as an absolute value: valueInc (report.rs's features) sends an encoder's turn as
/// `<value>/inc <change>`, taken from the value as reported (level 0 to 1, pan -1 to 1); None: a relative form not taken.
fn absolute(rest: &str, number: Option<f64>, level: f64, pan: f64) -> Option<(&str, Option<f64>)> {
    match rest.strip_suffix("/inc") {
        Some("volume") => Some(("volume", number.map(|d| level + d))),
        Some("pan") => Some(("pan", number.map(|d| (pan.clamp(-1.0, 1.0) + 1.0) / 2.0 + d))),
        Some(_) => None,
        None => Some((rest, number)),
    }
}

/// A pan as the library sets it (0 left, 0.5 center, 1 right; the reporter's `/track/<p>/pan`) as a part's (-1 to 1).
fn pan_from(value: f64) -> f64 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// The part the controls follow, else the first: the one reported as the selected track; 0 without parts.
fn selected_part(session: &Session) -> u32 {
    let id = session.control_part();
    let parts = session.parts();
    parts.iter().find(|p| id != 0 && p.id == id).or(parts.first()).map_or(0, |p| p.id)
}

/// Step 4: the cursor device's knobs and pages, on the selected part's banks; false: not a device command.
fn device_command(c: &mut Bound, library: &Library, session: &mut Session, cmd: &Cmd<'_>) -> bool {
    let part = selected_part(session);
    match cmd {
        Cmd::ParamValue { dev: Processor::Device, param, op } => {
            if part == 0 || device::param_command(session, part, *param, op).is_none() {
                return false;
            }
            library.send(ToLibrary::ReportAgain(c.id, format!("/device/param/{param}/")));
            true
        }
        Cmd::DeviceParameterPage { dev: Processor::Device, page } => {
            let count = device::page_count(session, part);
            if count > 0 {
                c.page = usize::try_from(*page).unwrap_or(0).min(count - 1);
            }
            true
        }
        // One device, the part's Sound: no other to step to, nothing to select.
        Cmd::ParamTouch { dev: Processor::Device, .. }
        | Cmd::ParamIndicate { dev: Processor::Device, .. }
        | Cmd::DeviceStep { .. }
        | Cmd::DevicePageStep { .. }
        | Cmd::DeviceSelected { dev: Processor::Device, .. } => true,
        _ => false,
    }
}

/// Step 4: a grid edit on the selected part's sequencer track's shown pattern, or a launcher slot's command; false:
/// neither, or one the sequencer cannot take.
fn sequencer_command(c: &mut Bound, session: &mut Session, cmd: &Cmd<'_>) -> bool {
    let selected = {
        let parts = session.parts();
        let id = session.control_part();
        parts.iter().position(|p| id != 0 && p.id == id).or(if parts.is_empty() { None } else { Some(0) })
    };
    if let Cmd::SlotAction { track, slot, action } = cmd {
        let Some(position) = usize::try_from(*track).ok() else { return false };
        let Some(t) = sequencer::track_of(session, position) else { return false };
        return match sequencer::slot_command(session, t, *slot, *action) {
            Some(shown) => {
                if selected == Some(position) && shown.is_some() {
                    c.pattern = shown;
                }
                true
            }
            None => false,
        };
    }
    // Paging and scrolling the grid: the window it shows moves, as Bitwig's scrolls its note grid (the library keeps its
    // page itself and can always go on; steps past the sequencer's are shown empty and refused).
    match cmd {
        Cmd::GridPage { grid, dir } => {
            let offset = c.offsets.entry((grid.steps, grid.rows)).or_insert(0);
            *offset = match dir {
                Dir::Next => offset.saturating_add(u32::from(grid.steps)),
                Dir::Prev => offset.saturating_sub(u32::from(grid.steps)),
            };
            return true;
        }
        Cmd::GridScroll { grid, step } => {
            c.offsets.insert((grid.steps, grid.rows), u32::try_from(*step).unwrap_or(0));
            return true;
        }
        _ => {}
    }
    let Some(t) = selected.and_then(|i| sequencer::track_of(session, i)) else { return false };
    if sequencer::length_command(session, t, c.pattern, cmd).is_some() {
        return true;
    }
    let offset = grid_of(cmd).map_or(0, |g| c.offsets.get(&(g.steps, g.rows)).copied().unwrap_or(0));
    sequencer::grid_command(session, t, c.pattern, offset, cmd).is_some()
}

/// The grid a grid command is for.
fn grid_of(cmd: &Cmd<'_>) -> Option<GridId> {
    Some(match cmd {
        Cmd::GridStepToggle { grid, .. }
        | Cmd::GridStepSet { grid, .. }
        | Cmd::GridStepSetFrom { grid, .. }
        | Cmd::GridStepUpdate { grid, .. }
        | Cmd::GridStepClear { grid, .. }
        | Cmd::GridStepMoveY { grid, .. }
        | Cmd::GridStepAttribute { grid, .. }
        | Cmd::GridClearAll { grid }
        | Cmd::GridClearRow { grid, .. }
        | Cmd::GridClearColumn { grid, .. }
        | Cmd::GridStepSize { grid, .. }
        | Cmd::GridScroll { grid, .. }
        | Cmd::GridPage { grid, .. } => *grid,
        _ => return None,
    })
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

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::session::EndpointKind;

    fn usb(product_id: u16) -> UsbController {
        usb_controllers().into_iter().find(|u| u.product_id == product_id).unwrap_or_else(|| panic!("{product_id:04x}"))
    }

    /// A host with these USB controllers connected, none of them driving a device.
    fn host(connected: Vec<UsbController>, dir: &std::path::Path) -> Host {
        let mut host = Host::default();
        host.configure(true, false, Some(dir.to_path_buf()));
        host.device_transport = false;
        host.usb = connected;
        host
    }

    #[test]
    fn an_encoders_turn_on_a_tracks_volume_or_pan_is_taken_from_its_value() {
        use drivenbymoss::protocol::{Chan, ValueOp};
        let ch = Chan::Track { bank: Processor::Track, p: 0 };
        let legacy = |cmd: Cmd<'_>| {
            let l = cmd.legacy();
            let number = if let Arg::Double(v) = l.arg { Some(v) } else { None };
            (l.command.as_str().split_once('/').map(|(_, rest)| rest.to_owned()).unwrap_or_default(), number)
        };
        let (rest, d) = legacy(Cmd::ChannelVolume { ch, op: ValueOp::Inc(0.125) });
        assert_eq!(absolute(&rest, d, 0.5, 0.0), Some(("volume", Some(0.625))), "{rest}");
        let (rest, d) = legacy(Cmd::ChannelPan { ch, op: ValueOp::Inc(-0.25) });
        assert_eq!(absolute(&rest, d, 1.0, 1.0), Some(("pan", Some(0.75))), "right, a quarter back: {rest}");
        let (rest, v) = legacy(Cmd::ChannelVolume { ch, op: ValueOp::Set(0.3) });
        assert_eq!(absolute(&rest, v, 0.5, 0.0), Some(("volume", Some(0.3))), "absolute as it was: {rest}");
    }

    #[test]
    fn a_controllers_notes_play_the_selected_part_and_their_release_follows_them() {
        use crate::session::{ControlView, InputKind, PartInput};
        let Some(path) = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()) else { return };
        let mut session = Session::new(48000.0, 256).expect("session");
        let synth_part = |session: &mut Session, name: &str| {
            let node = session.add(name, &path, "").expect("the synth");
            let part = session.add_part(name, PartInput::default(), None).expect("part");
            session.insert_into_part(part, 0, node, Default::default()).expect("in the part");
            part
        };
        let (a, b) = (synth_part(&mut session, "A"), synth_part(&mut session, "B"));
        let bus = session.add_part("Bus", PartInput { kind: InputKind::Bus, ..PartInput::default() }, None).expect("bus");
        session.commit().expect("commit");
        let select = |session: &mut Session, part: u32| session.set_control_view(ControlView { part: Some(part), ..Default::default() }).expect("selected");
        let mut c = Bound::new(1, "usb:17cc:1500".into(), String::new(), String::new()); // as the built-in keys
        select(&mut session, b);
        assert!(note_on(&mut c, &mut session, 60, 100, 0), "played");
        assert_eq!(c.parts[60], b, "to the selected part alone");
        select(&mut session, a);
        release(&mut c, &mut session, 60, 0);
        assert_eq!((c.parts[60], c.velocity[60]), (0, 0), "released where it went, though A is selected now");
        assert!(note_on(&mut c, &mut session, 62, 100, 0));
        assert_eq!(c.parts[62], a, "the selection moved: A");
        release(&mut c, &mut session, 62, 0);
        select(&mut session, bus);
        assert!(note_on(&mut c, &mut session, 64, 100, 0));
        assert_eq!(c.parts[64], 0, "a bus takes no notes: every part taking the input plays it");
        release(&mut c, &mut session, 64, 0);
    }

    #[test]
    fn a_pan_the_library_sets_is_the_parts_and_reported_back_as_it_was() {
        assert_eq!((pan_from(0.0), pan_from(0.5), pan_from(1.0), pan_from(f64::NAN)), (-1.0, 0.0, 1.0, 0.0));
        for v in [0.0, 0.25, 0.5, 0.9, 1.0] {
            let reported = (pan_from(v).clamp(-1.0, 1.0) + 1.0) / 2.0; // report.rs's /track/<p>/pan
            assert!((reported - v).abs() < 1e-12, "{v} comes back as {reported}");
        }
    }

    #[test]
    fn the_maschine_mk2_and_jam_are_usb_controllers() {
        let ids: Vec<(u16, u16)> = usb_controllers().iter().map(|u| (u.vendor_id, u.product_id)).collect();
        assert!(ids.contains(&(0x17CC, 0x1140)), "the Mk2: {ids:?}");
        assert!(ids.contains(&(0x17CC, 0x1500)), "the JAM: {ids:?}");
    }

    #[test]
    fn a_connected_usb_controller_is_bound_without_a_midi_port_and_plays_as_the_built_in_keys() {
        let dir = std::env::temp_dir().join(format!("oscairn-dbm-usb-{}", std::process::id()));
        let mut host = host(vec![usb(0x1500)], &dir);
        host.bind(&[]);
        assert_eq!(host.inputs(), vec!["usb:17cc:1500".to_owned()]);
        assert_eq!(host.controllers[0].notes_from, "", "no MIDI input: the built-in keys' notes");
        host.usb.clear();
        host.bind(&[]);
        assert!(host.inputs().is_empty(), "unplugged: let go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mk2_driven_over_usb_claims_its_own_midi_port_and_the_jam_none() {
        let dir = std::env::temp_dir().join(format!("oscairn-dbm-claimed-{}", std::process::id()));
        let mut host = host(vec![usb(0x1140), usb(0x1500)], &dir);
        assert_eq!(host.claimed_ports(), vec!["Maschine Controller MK2".to_owned()]);
        host.configure(false, false, Some(dir.clone()));
        assert!(host.claimed_ports().is_empty(), "switched off: the engine opens every port");
    }

    #[test]
    fn a_controller_its_midi_port_binds_is_not_bound_over_usb_too() {
        let dir = std::env::temp_dir().join(format!("oscairn-dbm-usb-midi-{}", std::process::id()));
        let mut host = host(vec![usb(0x1140)], &dir);
        host.bind(&[MidiEndpoint { kind: EndpointKind::Usb, source: 3, name: "Maschine MK2 In ".into(), port: 0 }]);
        assert_eq!(host.inputs(), vec!["Maschine MK2 In ".to_owned()]);
        assert_eq!(host.controllers[0].notes_from, "Maschine MK2 In ");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
