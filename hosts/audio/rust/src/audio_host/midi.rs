// SPDX-License-Identifier: AGPL-3.0-or-later
//! `AudioEngine`'s MIDI ports: every input open into the callback and the controllers, every output fed by a thread that
//! sends each message when it is due.
//!
//! shortcut: no raw MIDI devices, so a Linux kernel without the ALSA sequencer (the FANTOM-0's) has no ports here; port
//! `RawMidi.h`'s reader before this host runs there.

use super::callback::{unpack, Shared};
use super::devices::{Backend, MidiInput, MidiOutput};
use crate::null_backend::MidiPortInfo;
use oscairn_control::session::{ControllerMidi, EndpointKind, MidiEndpoint};
use oscairn_engine_core::process::steady_ns;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

/// `note_zone.h`'s `maxSources`: ports are numbered from 1 to one below it.
const MAX_SOURCES: u8 = 64;

type Outputs = Arc<Mutex<Vec<(u8, MidiOutput)>>>;
fn lock(outputs: &Outputs) -> MutexGuard<'_, Vec<(u8, MidiOutput)>> {
    outputs.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct Midi {
    shared: Arc<Shared>,
    controllers: ControllerMidi,
    inputs: Vec<MidiInput>,
    input_numbers: BTreeMap<String, u8>, // by identifier: a device keeps its number while the engine runs
    output_numbers: BTreeMap<String, u8>,
    outputs: Outputs,
    stopping: Arc<AtomicBool>,
    sender: Option<JoinHandle<()>>,
}

/// The number of the port `identifier`: the one it has, else the lowest free. With every one given, that of a port not
/// among `present`, if those may be given again: a new device plays rather than wait for one that may never return, which
/// then gets another number when it does. A port that is there keeps its own.
fn number(numbers: &mut BTreeMap<String, u8>, identifier: &str, present: Option<&[MidiPortInfo]>) -> Option<u8> {
    if let Some(&known) = numbers.get(identifier) {
        return Some(known);
    }
    let free = (1..MAX_SOURCES).find(|n| !numbers.values().any(|used| used == n)).or_else(|| {
        let absent = numbers.keys().find(|id| present.is_some_and(|present| !present.iter().any(|p| p.identifier == **id))).cloned()?;
        numbers.remove(&absent)
    })?;
    numbers.insert(identifier.to_owned(), free);
    Some(free)
}

/// Every desktop port is reported as USB, as the C++ engine does.
fn endpoint(source: u8, name: String) -> MidiEndpoint {
    MidiEndpoint { kind: EndpointKind::Usb, source, name, port: 0 }
}

impl Midi {
    pub fn new(shared: Arc<Shared>, controllers: ControllerMidi) -> Result<Self, String> {
        let (outputs, stopping) = (Outputs::default(), Arc::<AtomicBool>::default());
        let sender = {
            let (shared, outputs, stopping) = (shared.clone(), outputs.clone(), stopping.clone());
            std::thread::Builder::new().name("oscairn-midi-out".into()).spawn(move || send(&shared, &outputs, &stopping))
        }
        .map_err(|e| format!("the MIDI output thread did not start: {e}"))?;
        let (input_numbers, output_numbers) = Default::default();
        Ok(Midi { shared, controllers, inputs: Vec::new(), input_numbers, output_numbers, outputs, stopping, sender: Some(sender) })
    }

    /// Every input opened again: those that did.
    pub fn open_inputs(&mut self, backend: &Backend) -> Vec<MidiEndpoint> {
        self.inputs.clear(); // each waits for its message in progress
        let mut endpoints = Vec::new();
        let ports = backend.midi_ports(true);
        for port in &ports {
            let Some(source) = number(&mut self.input_numbers, &port.identifier, Some(&ports)) else { continue };
            let (shared, controllers) = (self.shared.clone(), self.controllers.clone());
            match backend.open_midi_input(&port.identifier, Arc::new(move |bytes| shared.incoming(&controllers, source, bytes))) {
                Ok(input) => {
                    self.inputs.push(input);
                    endpoints.push(endpoint(source, port.name.clone()));
                }
                Err(e) => eprintln!("oscairn: the MIDI input {} did not open: {e}", port.name),
            }
        }
        eprintln!("oscairn: {} MIDI inputs open", endpoints.len());
        endpoints
    }

    /// Every output opened again: those that did.
    // shortcut: past 63 outputs ever seen, new ones are not opened until the engine restarts (as the C++).
    pub fn open_outputs(&mut self, backend: &Backend) -> Vec<MidiEndpoint> {
        let (mut endpoints, mut opened) = (Vec::new(), Vec::new());
        for port in backend.midi_ports(false) {
            let Some(source) = number(&mut self.output_numbers, &port.identifier, None) else { continue };
            match backend.open_midi_output(&port.identifier) {
                Ok(output) => {
                    opened.push((source, output));
                    endpoints.push(endpoint(source, port.name));
                }
                Err(e) => eprintln!("oscairn: the MIDI output {} did not open: {e}", port.name),
            }
        }
        *lock(&self.outputs) = opened;
        endpoints
    }
}

impl Drop for Midi {
    fn drop(&mut self) {
        self.inputs.clear();
        self.stopping.store(true, Relaxed);
        if let Some(sender) = self.sender.take() {
            sender.thread().unpark();
            let _ = sender.join(); // it ends; a panic there was said by the panic itself
        }
    }
}

/// `AudioEngine::Sender::run`: what the callback queued, each message to the outputs it names when it is due.
fn send(shared: &Shared, outputs: &Outputs, stopping: &AtomicBool) {
    let mut waiting: Vec<[u64; 3]> = Vec::new();
    while !stopping.load(Relaxed) {
        shared.outgoing.drain(|message| waiting.push(message));
        let any = {
            let mut outputs = lock(outputs);
            waiting.sort_by_key(|&[due, ..]| due); // stable: messages due together keep their order
            let now = steady_ns() as u64;
            let due = waiting.partition_point(|&[due, ..]| due <= now);
            for [_, ports, message] in waiting.drain(..due) {
                let (bytes, size, _) = unpack(message);
                outputs.iter_mut().filter(|(number, _)| ports >> number & 1 == 1).for_each(|(_, output)| output.send(&bytes[..size]));
            }
            if outputs.is_empty() {
                waiting.clear();
            }
            !outputs.is_empty()
        };
        // Well inside the audio's latency, after which every message is due; with no output open what comes goes nowhere.
        std::thread::park_timeout(Duration::from_millis(if any { 1 } else { 100 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_keep_their_numbers_and_an_absent_inputs_is_given_again() {
        let mut numbers = BTreeMap::new();
        for n in 1..MAX_SOURCES {
            assert_eq!(number(&mut numbers, &format!("port {n}"), None), Some(n));
        }
        assert_eq!(number(&mut numbers, "port 7", None), Some(7), "known");
        assert_eq!(number(&mut numbers, "new", None), None, "an output's is never given again");
        // The new port is listed first, before ports that have their numbers and are there: theirs are not taken.
        let named = |name: String| MidiPortInfo { identifier: name.clone(), name };
        let mut present = vec![named("new".into())];
        present.extend((1..MAX_SOURCES).filter(|&n| n != 9).map(|n| named(format!("port {n}"))));
        assert_eq!(number(&mut numbers, "new", Some(&present)), Some(9), "port 9 alone is not there");
        assert_eq!(numbers.get("port 9"), None);
        for n in (1..MAX_SOURCES).filter(|&n| n != 9) {
            assert_eq!(number(&mut numbers, &format!("port {n}"), Some(&present)), Some(n), "still its own");
        }
        assert_eq!(number(&mut numbers, "port 9", Some(&present)), None, "back, with every number in use");
        present.retain(|p| p.identifier != "port 5");
        assert_eq!(number(&mut numbers, "port 9", Some(&present)), Some(5), "back, once another has gone");
    }
}
