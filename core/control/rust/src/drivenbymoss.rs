// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC drivenbymoss (draft), step 2: DrivenByMoss controllers (drivenbymoss-rust, LGPL-3.0-only, the
//! controllers of Jürgen Moßgraber's DrivenByMoss ported to Rust) hosted by the Session.
//!
//! The library is a crate: its `App` runs one controller (`App::new_single`), and the host gives it
//! a `Backend`, which takes what the controller asks: commands, MIDI out, notes to play, the note
//! input's filters and tables. The backend only queues ([`RecordingBackend`]): the library calls it
//! from inside its own calls, where calling the `App` again is not allowed, so the host takes the
//! queue after each call and carries it out then ([`Instance::take_calls`]). The `App` is
//! single-threaded: one control thread owns an instance.
//!
//! A panic in the library is caught at each call, as its C interface catches them: the instance
//! is then stopped and stays stopped ([`Instance::failed`]); the Session goes on.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use drivenbymoss::app::App;
use drivenbymoss::backend::{Backend, BackendCall, RecordingBackend};
use drivenbymoss::protocol::Cmd;

use crate::json::{self, Value};

pub mod device;
pub mod host;
pub mod report;
pub mod sequencer;

/// The commit of drivenbymoss-rust this crate is pinned to (`Cargo.toml`'s `rev`): its recorded
/// sessions are the ones the replay test plays (tests/drivenbymoss_replay.rs).
pub const LIBRARY_COMMIT: &str = "51ad48a7d3010a6f87e9569224a95f82e19180a7";

/// How often an instance is ticked, in milliseconds: the library's device update rate, as the
/// Bitwig host ticks it.
pub const TICK_MS: u64 = 30;

/// A controller the library supports: its UUID, vendor and model, and the MIDI port names that
/// identify it on Linux, input and output in pairs (one pair per entry, several when the
/// controller has several names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    pub uuid: String,
    pub vendor: String,
    pub model: String,
    pub midi_inputs: usize,
    pub midi_outputs: usize,
    pub linux_ports: Vec<(Vec<String>, Vec<String>)>,
}

/// The controllers the library supports, from its catalog.
pub fn controllers() -> Vec<Controller> {
    let catalog = drivenbymoss::controller::catalog_json();
    let Some(Value::Array(entries)) = json::parse(catalog.as_bytes()) else {
        return Vec::new();
    };
    let text = |v: &Value, key: &str| match v.member(key) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let count = |v: &Value, key: &str| match v.member(key) {
        Some(Value::Number(n)) => n.parse().unwrap_or(0),
        _ => 0,
    };
    let names = |v: Option<&Value>| match v {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|i| match i {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    entries
        .iter()
        .map(|e| {
            let linux = match e.member("discovery").and_then(|d| d.member("linux")) {
                Some(Value::Array(pairs)) => pairs.iter().map(|p| (names(p.member("inputs")), names(p.member("outputs")))).collect(),
                _ => Vec::new(),
            };
            Controller {
                uuid: text(e, "uuid"),
                vendor: text(e, "vendor"),
                model: text(e, "model"),
                midi_inputs: count(e, "numMidiInPorts"),
                midi_outputs: count(e, "numMidiOutPorts"),
                linux_ports: linux,
            }
        })
        .collect()
}

/// A controller the library drives itself over USB (its in-process transport, Linux only: the NI
/// Maschine Mk2 and JAM through `libdbm_nihost.so`), with the device it looks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbController {
    pub uuid: String,
    pub vendor: String,
    pub model: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// The device's own MIDI port, which must stay closed while the library drives it: using it
    /// makes the Mk2 drop out and come back (the JAM has none).
    pub midi_port: Option<&'static str>,
}

/// The controllers the library can drive over USB.
pub fn usb_controllers() -> Vec<UsbController> {
    drivenbymoss::controller::all_factories()
        .iter()
        .filter_map(|f| {
            let device = f.hid_device()?;
            let info = f.info();
            let midi_port = (device == drivenbymoss::nihost::HidDevice::MK2).then_some("Maschine Controller MK2");
            Some(UsbController {
                uuid: info.uuid.clone(),
                vendor: info.vendor.clone(),
                model: info.hardware_model.clone(),
                vendor_id: device.vendor_id,
                product_id: device.product_id,
                midi_port,
            })
        })
        .collect()
}

/// The USB devices connected, as vendor and product IDs (Linux's `/sys/bus/usb/devices`; none
/// elsewhere).
pub fn usb_devices() -> Vec<(u16, u16)> {
    let id = |path: std::path::PathBuf| std::fs::read_to_string(path).ok().and_then(|t| u16::from_str_radix(t.trim(), 16).ok());
    let Ok(entries) = std::fs::read_dir("/sys/bus/usb/devices") else { return Vec::new() };
    entries.filter_map(Result::ok).filter_map(|e| Some((id(e.path().join("idVendor"))?, id(e.path().join("idProduct"))?))).collect()
}

/// The controller whose Linux input port is `name`, ignoring the trailing space ALSA's names may
/// have: a one-port controller found by its port, as the engine binds ports (RFC drivenbymoss,
/// step 5). With its output port's name.
pub fn controller_for_input(name: &str) -> Option<(Controller, String)> {
    let name = name.trim_end();
    controllers().into_iter().filter(|c| c.midi_inputs == 1).find_map(|c| {
        let output =
            c.linux_ports.iter().find(|(inputs, _)| inputs.first().is_some_and(|i| i.trim_end() == name)).and_then(|(_, outputs)| outputs.first().cloned());
        output.map(|o| (c, o))
    })
}

/// One controller of the library, run by the host.
pub struct Instance {
    app: Option<App>,
    backend: Rc<RecordingBackend>,
    failed: Option<String>,
    /// The time 0 of [`Instance::set_time`]: when the instance was made.
    epoch: Instant,
    /// The host's clock, as last set ([`Instance::set_time`]).
    now: Duration,
    reporter: report::ModelReporter,
}

impl Instance {
    /// A controller by its UUID ([`controllers`]), its configuration file in `config_dir`
    /// (`DrivenByMoss-<model>.config`). `host_version` names the host to the library (its colors
    /// follow the host it names). Not yet started ([`Instance::start`]).
    pub fn new(uuid: &str, config_dir: &Path, host_version: &str) -> Result<Instance, String> {
        let backend = Rc::new(RecordingBackend::default());
        let shared: Rc<dyn Backend> = backend.clone();
        let config = config_dir.to_string_lossy().into_owned();
        let created = catch_unwind(AssertUnwindSafe(|| App::new_single(shared, &config, uuid, host_version)));
        match created {
            Ok(Some(app)) => {
                Ok(Instance { app: Some(app), backend, failed: None, epoch: Instant::now(), now: Duration::ZERO, reporter: report::ModelReporter::default() })
            }
            Ok(None) => Err(format!("DrivenByMoss supports no controller {uuid}")),
            Err(_) => Err(format!("DrivenByMoss failed creating the controller {uuid}")),
        }
    }

    /// Calls the library, catching a panic: the instance is then stopped for good.
    fn call(&mut self, what: &str, f: impl FnOnce(&mut App)) {
        let Some(app) = self.app.as_mut() else { return };
        if catch_unwind(AssertUnwindSafe(|| f(app))).is_err() {
            self.app = None;
            self.failed = Some(format!("DrivenByMoss failed in {what}; the controller is stopped"));
        }
    }

    /// Why the instance stopped, if the library failed.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Starts the controller: it opens its ports (device 0) and, after its startup delay, sets up
    /// its note input and asks for the model (`refresh`).
    pub fn start(&mut self) {
        self.call("start", |app| app.start_infrastructure());
    }

    /// Lets the controller drive its device itself over USB (the library's in-process transport,
    /// [`usb_controllers`]), else it uses its MIDI ports. Before [`Instance::start`].
    pub fn enable_device_transport(&mut self) {
        #[cfg(target_os = "linux")]
        self.call("enable_device_transport", |app| app.enable_device_transport(Rc::new(drivenbymoss::nihost::SystemProvider)));
    }

    /// The controller's model setup as JSON (the library's `ModelSetup`): the note clips its views asked for, whether it
    /// wants a drum device and the like; `{}` before it runs.
    pub fn model_setup(&mut self) -> String {
        let mut json = String::from("{}");
        self.call("model_setup_json", |app| json = app.model_setup_json());
        json
    }

    /// Reads what the device sent since the last call, when the controller drives it over USB: a
    /// pad then plays without waiting for the next [`Instance::tick`]. The messages read.
    pub fn poll_devices(&mut self) -> i32 {
        let mut count = 0;
        self.call("poll_devices", |app| count = app.poll_devices());
        count
    }

    /// Runs the library on the host's clock from now on, not on the system's: `time` since the
    /// instance was made (tests, a replay, and a host that ticks on its own clock).
    pub fn set_time(&mut self, time: Duration) {
        let at = self.epoch + time;
        self.now = time;
        self.call("set_time", |app| app.set_time(at));
    }

    /// [`Instance::set_time`] in whole milliseconds.
    pub fn set_time_ms(&mut self, time_ms: u64) {
        self.set_time(Duration::from_millis(time_ms));
    }

    /// Sets one of the controller's settings by the library's ID (`App::settings` lists them),
    /// as the host's settings page would.
    pub fn set_setting(&mut self, id: i32, value: &str) {
        self.call("set_setting", |app| app.set_setting(id, value));
    }

    /// The controller's settings kept with a document (a Performance), in the library's format.
    pub fn set_document_settings(&mut self, settings: &str) {
        self.call("set_formatted_document_settings", |app| app.set_formatted_document_settings(settings));
    }

    /// The commands this host handles, for a host on the binary command form (word i bit j: the
    /// command ID 0x8000 + 64 i + j; empty: all). None: a host on the text form, whose features
    /// come from the model's `/host/features`.
    pub fn set_handled_commands(&mut self, words: Option<Vec<u64>>) {
        *self.backend.handled.borrow_mut() = words;
    }

    /// A MIDI message from the controller's input.
    pub fn midi_in(&mut self, bytes: &[u8]) {
        self.call("on_midi_event", |app| app.on_midi_event(0, bytes));
    }

    /// The model's changes, as lines of `<address> <value>` (the text form of the Bitwig host's
    /// reporter).
    pub fn update_model(&mut self, lines: &str) {
        self.call("update_model", |app| app.update_model(lines));
    }

    /// Reports the model's changes since the last report (everything after the library asked
    /// for it with `refresh`, seen by [`Instance::take_calls`]). Before [`Instance::tick`], as the
    /// Bitwig host's tick reports first.
    pub fn report(&mut self, model: &report::Model) {
        let lines = self.reporter.report(model, self.now);
        if !lines.is_empty() {
            self.update_model(&lines);
        }
    }

    /// The addresses starting with `prefix` are reported again in a moment
    /// ([`report::REPORT_AGAIN`]): after the host carried out a command that set a value, so the
    /// controller learns where the value ended up.
    pub fn report_again(&mut self, prefix: &str) {
        self.reporter.reporter.forget_later(prefix, self.now + report::REPORT_AGAIN);
    }

    /// The library's periodic work: every [`TICK_MS`].
    pub fn tick(&mut self) {
        self.call("tick", |app| app.tick());
    }

    /// What the controller asked since the last time, in order: commands, MIDI out, notes to play,
    /// the note input's filters and tables, ports opened and closed.
    /// A `refresh` among them makes the next report a whole one.
    pub fn take_calls(&mut self) -> Vec<BackendCall> {
        let calls = self.backend.take_calls();
        if calls.iter().any(|c| matches!(c.cmd(), Some(Cmd::Refresh {}))) {
            self.reporter.reporter.dump();
        }
        calls
    }

    /// The notifications to show since the last time, one per entry.
    pub fn take_notifications(&mut self) -> Vec<String> {
        let mut text = String::new();
        self.call("take_notifications", |app| text = app.take_notifications());
        text.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()
    }

    /// The library's log messages since the last time.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.backend.logs.borrow_mut())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use drivenbymoss::backend::RecordedCalls;

    /// The Maschine Mk2, as the library names it.
    fn mk2() -> Controller {
        controllers().into_iter().find(|c| c.vendor == "Native Instruments" && c.model == "Maschine Mk2").expect("the Maschine Mk2 in the catalog")
    }

    #[test]
    fn the_catalog_lists_the_maschine_mk2_with_its_ports() {
        let mk2 = mk2();
        assert!(!mk2.uuid.is_empty());
        assert_eq!((mk2.midi_inputs, mk2.midi_outputs), (1, 1));
        assert!(
            mk2.linux_ports.iter().any(|(inputs, outputs)| inputs.iter().any(|i| i.contains("Maschine MK2")) && !outputs.is_empty()),
            "{:?}",
            mk2.linux_ports
        );
    }

    #[test]
    fn a_port_finds_its_controller_by_its_trimmed_name() {
        let mk2 = mk2();
        let (input, output) = mk2.linux_ports.iter().find_map(|(i, o)| Some((i.first()?.clone(), o.first()?.clone()))).expect("a port pair");
        let (found, out) = controller_for_input(&format!("{input} ")).expect("found by its input with ALSA's trailing space");
        assert_eq!((found.uuid, out), (mk2.uuid, output));
        assert!(controller_for_input("Not a controller").is_none());
    }

    #[test]
    fn an_unknown_controller_is_refused() {
        let dir = std::env::temp_dir();
        assert!(Instance::new("00000000-0000-0000-0000-000000000000", &dir, "Oscairn").is_err());
    }

    #[test]
    fn a_started_maschine_sets_up_its_note_input_and_asks_for_the_model() {
        let dir = tempdir("start");
        let mut mk2 = Instance::new(&mk2().uuid, &dir, "Oscairn").expect("an instance");
        mk2.set_time_ms(0);
        mk2.start();
        // Its startup is delayed (a second, as the Java version's); tick through two.
        let mut calls = mk2.take_calls();
        for t in (0..=2_000).step_by(TICK_MS as usize) {
            mk2.set_time_ms(t);
            mk2.tick();
            calls.extend(mk2.take_calls());
        }
        assert!(mk2.failed().is_none());
        assert!(calls.iter().any(|c| matches!(c, BackendCall::OpenInput(0))), "opens its input: {calls:?}");
        let filters = calls.iter().find_map(|c| match c {
            BackendCall::NoteInputFilters(0, 0, f) => Some(f.clone()),
            _ => None,
        });
        assert_eq!(filters, Some(vec!["80".to_owned(), "90".to_owned()]), "notes off and on as its note input");
        assert!(calls.iter().any(|c| matches!(c, BackendCall::KeyTranslation(0, 0, t) if t.len() == 128)), "a key table");
        let commands: Vec<String> = calls
            .iter()
            .filter_map(|c| match c {
                BackendCall::Command(cmd) => Some(cmd.legacy_line()),
                _ => None,
            })
            .collect();
        assert!(commands.iter().any(|c| c.contains("refresh")), "asks for the model: {commands:?}");
        assert!(calls.as_slice().has_cmd(|_| true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tempdir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oscairn-drivenbymoss-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a test folder");
        dir
    }

    #[test]
    fn the_model_is_reported_whole_after_refresh_and_then_only_its_changes() {
        let dir = std::env::temp_dir().join(format!("oscairn-dbm-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("config dir");
        let mut mk2 = Instance::new(&mk2().uuid, &dir, "Oscairn").expect("an instance");
        let model = report::Model {
            tracks: vec![report::Track { name: "Drums".into(), kind: report::TrackKind::Instrument, level: 1.0, pan: 0.0, mute: false, solo: false, slots: Vec::new() }],
            ..report::Model::default()
        };
        mk2.report(&model);
        mk2.start();
        let (mut refreshed, mut whole_again) = (false, false);
        for t in (0..2000).step_by(TICK_MS as usize) {
            mk2.set_time_ms(t);
            let lines = mk2.reporter.report(&model, mk2.now);
            whole_again |= refreshed && lines.contains("/track/0/name Drums\n");
            mk2.update_model(&lines);
            mk2.tick();
            refreshed |= mk2.take_calls().iter().any(|c| matches!(c.cmd(), Some(Cmd::Refresh {})));
        }
        assert!(mk2.failed().is_none());
        assert!(refreshed && whole_again, "the library's refresh reports everything again");
        assert_eq!(mk2.reporter.report(&model, mk2.now), "", "then nothing until a change");
        mk2.report_again("/track/0/");
        mk2.set_time_ms(2000 + report::REPORT_AGAIN.as_millis() as u64);
        assert!(mk2.reporter.report(&model, mk2.now).contains("/track/0/name Drums\n"), "a value a command set, reported again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
