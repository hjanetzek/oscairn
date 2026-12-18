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

use crate::json::{self, Value};

/// The commit of drivenbymoss-rust this crate is pinned to (`Cargo.toml`'s `rev`): its recorded
/// sessions are the ones the replay test plays (tests/drivenbymoss_replay.rs).
pub const LIBRARY_COMMIT: &str = "418a57cb6af59c7a320e5d7d77ee96dbbeb7c1ef";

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

/// The controller whose Linux input port is `name`, ignoring the trailing space ALSA's names may
/// have: a one-port controller found by its port, as the engine binds ports (RFC drivenbymoss,
/// step 5). With its output port's name.
pub fn controller_for_input(name: &str) -> Option<(Controller, String)> {
    let name = name.trim_end();
    controllers().into_iter().filter(|c| c.midi_inputs == 1).find_map(|c| {
        let output = c.linux_ports.iter().find(|(inputs, _)| inputs.first().is_some_and(|i| i.trim_end() == name)).and_then(|(_, outputs)| outputs.first().cloned());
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
            Ok(Some(app)) => Ok(Instance { app: Some(app), backend, failed: None, epoch: Instant::now() }),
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

    /// Runs the library on the host's clock from now on, not on the system's: `time` since the
    /// instance was made (tests, a replay, and a host that ticks on its own clock).
    pub fn set_time(&mut self, time: Duration) {
        let at = self.epoch + time;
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

    /// The library's periodic work: every [`TICK_MS`].
    pub fn tick(&mut self) {
        self.call("tick", |app| app.tick());
    }

    /// What the controller asked since the last time, in order: commands, MIDI out, notes to play,
    /// the note input's filters and tables, ports opened and closed.
    pub fn take_calls(&mut self) -> Vec<BackendCall> {
        self.backend.take_calls()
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
        assert!(mk2.linux_ports.iter().any(|(inputs, outputs)| inputs.iter().any(|i| i.contains("Maschine MK2")) && !outputs.is_empty()), "{:?}", mk2.linux_ports);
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
        let commands: Vec<String> = calls.iter().filter_map(|c| match c {
            BackendCall::Command(cmd) => Some(cmd.legacy_line()),
            _ => None,
        }).collect();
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
}
