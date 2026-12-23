// SPDX-License-Identifier: AGPL-3.0-or-later
//! `AudioEngine.{h,cpp}` on the Rust Session (RFC 0049): the audio device, its callback, the MIDI ports and the external
//! controllers, Rust calling Rust. The C++ engine ships until this one does all it does.
//!
//! The threads: the control thread owns the `AudioEngine` and the Session; the device's callback (`callback`) the Session's
//! audio half; the system's MIDI threads hand messages to both; one thread sends MIDI out.
//!
//! shortcut: no panel, keyboard or input-key readers (devices/roland-fantom0's), preinstalled packages, web repositories or plugin
//! sound assets, no Mackie surfaces (hosts/engine/rust's `surfaces` has them on the Session), and of a device's profile only
//! its control groups; port each before this engine replaces the C++ one.

mod callback;
mod devices;
mod midi;

pub use devices::Backend;

use crate::channel_map::{AudioConfiguration, AudioLayout, ChannelMap, ChannelMapError};
use crate::control_loop::ControlLoop;
use crate::controller_ports::{self as ports, ControllerPorts};
use crate::{device_selection as selection, profile};
use callback::Player;
use devices::Devices;
use midi::Midi;
use oscairn_control::session as control;
use oscairn_control::Session;
use oscairn_engine_core::device_thread::set_worker_service_interval;
use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// `AudioEngine::maxFrames`: a longer callback is played in blocks of this.
pub const MAX_FRAMES: u32 = 512;

type Shared<T> = Arc<Mutex<T>>;
fn lock<T>(shared: &Shared<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct AudioEngine {
    session: Session,
    player: Arc<Player>,
    /// The control thread's, shared with the Session's `AudioHost`, which that thread calls too: never held over a Session call.
    devices: Shared<Devices>,
    controllers: Arc<ControllerPorts>,
    midi: Midi,
    midi_ports: bool, // none with --audio null, so a test neither hears nor plays a real port
    midi_generation: u64,
    controller_changes: Option<u64>, // those the Session has
    control_loop: Arc<ControlLoop>,
    failure: String, // the last one said
}

impl AudioEngine {
    /// The device `config` asks for opened (from `backend`; none: the system's, or `--audio null`'s), and the Session `make`
    /// gives for its rate, the longest block and the channel layout, playing on it.
    pub fn new(config: AudioConfiguration, backend: Option<Backend>, make: impl FnOnce(f64, u32, &AudioLayout) -> Result<Session, String>) -> Result<Self, String> {
        // Before a device opens: a bad profile file, and what this build does not read.
        let files: Vec<String> = config.controllers.iter().map(|file| file.to_string_lossy().into_owned()).collect();
        let controllers = Arc::new(ControllerPorts::new(&files).map_err(|e| e.0)?);
        let profile = if config.profile.is_empty() { None } else { Some(profile::read_profile(&config.profile)?) };
        for (asked, what) in [(&config.panel_device, "panel"), (&config.input_keys, "input keys"), (&config.keyboard_device, "keyboard")] {
            if !asked.is_empty() {
                return Err(format!("this build reads no {what}"));
            }
        }
        let map = ChannelMap::new(config.clone(), MAX_FRAMES).map_err(|e| match e {
            ChannelMapError::Configuration(e) => e.message(),
            ChannelMapError::ZeroMaxFrames | ChannelMapError::TooLarge => "Invalid audio channel map",
        })?;
        let layout = map.layout();
        let player = Arc::new(Player::new(map));
        let midi_ports = !config.null_device;
        let mut devices = Devices::open(config, backend, player.clone())?;

        let mut session = make(devices.rate(), MAX_FRAMES, &layout)?;
        let audio = session.take_audio().ok_or("the Session has no audio half")?;
        if !player.set_session(Some(audio)) {
            return Err("the audio device plays before it was started".into());
        }
        if let Some(profile) = &profile {
            session.set_controllers(profile::control_groups(profile).into_iter().map(group).collect(), Vec::new())?;
            eprintln!("oscairn: control groups from the profile {}, until an app sends its own; its budget, capture and compute settings are not applied", profile.id);
        }
        let midi = Midi::new(player.shared.clone(), session.controller_midi_input())?;
        devices.start().map_err(|e| format!("the audio device did not start: {e}"))?;
        devices.settle(&mut session);
        let midi_generation = if midi_ports { devices.backend.midi_generation() } else { 0 };
        let devices = Arc::new(Mutex::new(devices));

        let control_loop = Arc::new(ControlLoop::new());
        let waker = control_loop.clone();
        session.set_controller_wake(move || waker.wake()); // RFC 0011's instant controls
        session.set_audio_host(Some(Box::new(DeviceHost(devices.clone()))));
        session.set_controller_host(Some(Box::new(PortHost(controllers.clone()))));
        // RFC 0045: on an instrument each worker is serviced at most every 20 ms of the 5 ms ticks.
        if std::env::var_os("OSCAIRN_RELIABILITY").is_some_and(|level| level == "instrument" || level == "pass-through") {
            set_worker_service_interval(20);
        }
        let failure = String::new();
        let mut engine = AudioEngine { session, player, devices, controllers, midi, midi_ports, midi_generation, controller_changes: None, control_loop, failure };
        engine.open_midi();
        engine.service();
        Ok(engine)
    }

    /// Wakes `run`, from any thread but the callback.
    pub fn control_loop(&self) -> Arc<ControlLoop> {
        self.control_loop.clone()
    }

    /// Something done with the Session, as a client's requests; what it asked of the audio device takes effect after it.
    pub fn with_session<T>(&mut self, work: impl FnOnce(&mut Session) -> T) -> T {
        let done = work(&mut self.session);
        lock(&self.devices).settle(&mut self.session);
        done
    }

    /// The control thread's loop until `done`: the controls played as soon as they move, `service` every 5 ms, and `each`
    /// after either (the control socket's requests).
    pub fn run(&mut self, done: impl FnMut() -> bool, each: impl FnMut(&mut Self)) {
        let control_loop = self.control_loop.clone();
        let state = RefCell::new((self, each));
        let turn = |work: fn(&mut Self)| {
            let (engine, each) = &mut *state.borrow_mut();
            work(engine);
            each(engine);
        };
        control_loop.run(done, Duration::from_millis(5), || turn(|engine| engine.session.take_controller_midi()), || turn(Self::service));
    }

    /// `AudioEngine::service`, each tick: the device, the Session's own work, the MIDI ports, the status and the controllers.
    pub fn service(&mut self) {
        {
            let mut devices = lock(&self.devices);
            devices.service();
            devices.settle(&mut self.session);
        }
        let worked = self.session.service();
        self.contained(worked);
        if self.midi_ports {
            let generation = lock(&self.devices).backend.midi_generation();
            if generation != self.midi_generation {
                self.midi_generation = generation;
                self.open_midi();
            }
        }
        let changes = self.controllers.changes();
        let mut status = lock(&self.devices).status();
        status.port_list = changes;
        self.session.set_host_audio(status);
        // The inputs or a choice changed: the controllers they make are played.
        if self.controller_changes != Some(changes) {
            self.controller_changes = Some(changes);
            let applied = self.controllers.applied();
            self.session.set_host_ignored(applied.ignored);
            let port = |p: ports::ControllerPort| control::ControllerPort { input: p.input, device: p.device, port: p.port };
            let set = self.session.set_host_controllers(applied.groups.into_iter().map(group).collect(), applied.ports.into_iter().map(port).collect());
            self.contained(set);
        }
    }

    /// A tick's work that failed is said, once while it goes on failing alike; the next tick starts again.
    fn contained(&mut self, done: Result<(), String>) {
        if let Err(e) = done {
            if e != self.failure {
                eprintln!("oscairn: the engine's main-thread work failed, and goes on: {e}");
                self.failure = e;
            }
        }
    }

    fn open_midi(&mut self) {
        let (inputs, outputs) = if self.midi_ports {
            let devices = lock(&self.devices);
            (self.midi.open_inputs(&devices.backend), self.midi.open_outputs(&devices.backend))
        } else {
            Default::default()
        };
        self.controllers.set_inputs(inputs.iter().map(|input| input.name.clone()).collect());
        self.session.set_midi_inputs(inputs);
        self.session.set_midi_outputs(outputs);
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.session.clear_controller_wake();
        self.session.set_audio_host(None);
        self.session.set_controller_host(None);
        lock(&self.devices).close(); // the last callback has ended
        self.player.set_session(None); // the audio half goes before the Session
    }
}

/// `audio.devices` and `audio.set`.
struct DeviceHost(Shared<Devices>);

fn listed(d: selection::AudioDevices) -> control::AudioDevices {
    let devices = |list: Vec<selection::AudioDevice>| {
        list.into_iter().map(|d| control::AudioDevice { name: d.name, sample_rates: d.sample_rates, buffer_sizes: d.buffer_sizes }).collect()
    };
    control::AudioDevices {
        outputs: devices(d.outputs),
        inputs: devices(d.inputs),
        output: d.output,
        input: d.input,
        sample_rate: d.sample_rate,
        buffer_size: d.buffer_size,
        source: d.source,
        notice: d.notice,
        fixed: d.fixed,
    }
}

impl control::AudioHost for DeviceHost {
    fn devices(&mut self) -> Result<control::AudioDevices, String> {
        Ok(listed(lock(&self.0).list()))
    }
    fn set(&mut self, s: &control::AudioSetting) -> Result<control::AudioDevices, String> {
        let asked = selection::AudioSetting { output: s.output.clone(), input: s.input.clone(), sample_rate: s.sample_rate, buffer_size: s.buffer_size };
        lock(&self.0).set(&asked).map(listed)
    }
}

/// `controllers.inputs`, `controllers.choose` and `controllers.ignore` (RFC 0024).
struct PortHost(Arc<ControllerPorts>);

fn midi_ports(ports: Vec<ports::MidiPort>) -> Vec<control::MidiPort> {
    let port = |p: ports::MidiPort| control::MidiPort {
        name: p.name,
        profiles: p.profiles.into_iter().map(|p| control::ControllerProfile { id: p.id, name: p.name }).collect(),
        automatic: p.automatic,
        chosen: p.chosen,
        playing: p.playing,
        use_kind: p.use_,
        ignored: p.ignored,
    };
    ports.into_iter().map(port).collect()
}

impl control::ControllerHost for PortHost {
    fn list(&mut self) -> Result<Vec<control::MidiPort>, String> {
        Ok(midi_ports(self.0.list()))
    }
    fn choose(&mut self, input: &str, profiles: Option<&[String]>) -> Result<Vec<control::MidiPort>, String> {
        self.0.choose(input, profiles.map(<[String]>::to_vec)).map(midi_ports).map_err(|e| e.0)
    }
    fn ignore(&mut self, input: &str, ignored: bool) -> Result<Vec<control::MidiPort>, String> {
        self.0.ignore(input, ignored).map(midi_ports).map_err(|e| e.0)
    }
}

/// The Session's value of the name a profile uses for it.
fn named<T: Copy + Default>(table: &[(&str, T)], name: &str) -> T {
    table.iter().find(|(n, _)| *n == name).map(|(_, value)| *value).unwrap_or_default()
}

/// A profile's control group as the Session has it.
fn group(g: profile::ControlGroup) -> control::ControlGroup {
    use profile::{BankKind, Encoding, MidiMessage, Role};
    let role = match g.role {
        Role::Notes => "notes",
        Role::Screen => "screen",
        Role::Assign => "assign",
        Role::Fixed => "fixed",
    };
    let bank = |bank| {
        let name = match bank {
            BankKind::Assign => "assign",
            BankKind::Filter => "filter",
            BankKind::AmpEG => "ampEG",
            BankKind::EQ => "eq",
            BankKind::Levels => "levels",
            BankKind::Effects => "effects",
        };
        control::bank_kind(name).unwrap_or_default()
    };
    let message = match g.midi.message {
        MidiMessage::CC => "cc",
        MidiMessage::Note => "note",
        MidiMessage::PitchBend => "pitchBend",
        MidiMessage::Pressure => "pressure",
    };
    let encoding = |encoding| {
        let name = match encoding {
            Encoding::Absolute => "absolute",
            Encoding::TwosComplement => "twosComplement",
            Encoding::BinaryOffset => "binaryOffset",
            Encoding::SignMagnitude => "signMagnitude",
            Encoding::Steps => "steps",
        };
        named(&control::ENCODINGS, name)
    };
    control::ControlGroup {
        role: named(&control::GROUP_ROLES, role),
        jump: g.jump,
        kind: g.kind,
        count: g.count,
        rows: g.rows.into_iter().map(|row| control::GroupRow { name: row.name, bank: bank(row.bank) }).collect(),
        modes: g.modes,
        scenes: g.scenes,
        paged: g.paged,
        switches: g.switches,
        panic: g.panic,
        functions: g.functions,
        follows: g.follows,
        rest: g.rest,
        midi: control::GroupMidi {
            device: g.midi.device,
            port: g.midi.port,
            channel: g.midi.channel,
            channels: g.midi.channels,
            message: named(&control::MIDI_MESSAGES, message),
            numbers: g.midi.numbers,
            encodings: g.midi.encodings.into_iter().map(encoding).collect(),
            steps: g.midi.steps,
            latch: g.midi.latch,
            feedback: g.midi.feedback,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every built-in profile's groups reach the Session's types by names it has: `named` would hide one it lacks.
    #[test]
    fn a_profiles_groups_convert_whole() {
        let mut groups = 0;
        for id in ["fantom-07", "modx-m", "modx-m-usb", "smk37-elite", "ignite"] {
            let read = profile::control_groups(&profile::read_profile(id).expect(id));
            // And with every flag the other way, as some no built-in profile sets.
            let other = read.iter().cloned().map(|mut g| {
                for flag in [&mut g.jump, &mut g.scenes, &mut g.paged, &mut g.switches, &mut g.panic, &mut g.midi.latch, &mut g.midi.feedback] {
                    *flag = !*flag;
                }
                g
            });
            for g in read.iter().cloned().chain(other) {
                let c = group(g.clone());
                assert_eq!(format!("{:?}", c.role), format!("{:?}", g.role), "{id}");
                assert_eq!(format!("{:?}", c.rows), format!("{:?}", g.rows), "{id}");
                assert_eq!(format!("{:?}", c.midi), format!("{:?}", g.midi), "{id}");
                let rest = |jump: bool, kind: &str, count: u32, scenes: bool, paged: bool, switches: bool, panic: bool| format!("{jump} {kind} {count} {scenes} {paged} {switches} {panic}");
                assert_eq!(rest(c.jump, &c.kind, c.count, c.scenes, c.paged, c.switches, c.panic), rest(g.jump, &g.kind, g.count, g.scenes, g.paged, g.switches, g.panic));
                assert_eq!((c.modes, c.functions, c.follows, format!("{:?}", c.rest)), (g.modes, g.functions, g.follows, format!("{:?}", g.rest)));
                groups += 1;
            }
        }
        assert!(groups > 10, "{groups}");
        for (name, value) in control::ENCODINGS {
            assert_eq!(format!("{value:?}").to_lowercase(), name.to_lowercase());
        }
    }
}
