// SPDX-License-Identifier: AGPL-3.0-or-later
//! MIDI ports on midir (CoreMIDI on macOS, the ALSA sequencer on Linux), a Rust API with the C table's calls over it: listed by identifier and name, opened as a
//! receiving callback or a sending connection. A Linux kernel without the sequencer (the FANTOM-0's) lists none: the
//! engine reads raw MIDI devices itself there.

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub(crate) type Receive = unsafe extern "C" fn(user: *mut c_void, bytes: *const u8, size: u32, micros: u64);

struct Callback {
    receive: Receive,
    user: *mut c_void,
}

// SAFETY: the engine's callback is made to be called from the device's thread, and its state outlives the port.
unsafe impl Send for Callback {}

impl Callback {
    fn call(&self, micros: u64, bytes: &[u8]) {
        // SAFETY: as above; `bytes` is the message, valid for the call.
        unsafe { (self.receive)(self.user, bytes.as_ptr(), bytes.len() as u32, micros) }
    }
}

pub(crate) enum Port {
    #[allow(dead_code)] // held: dropping it closes the port
    Input(Input),
    Output(Mutex<Output>),
}

/// An open input; dropping it closes the port, once a message being received is done.
pub struct Input(#[allow(dead_code)] MidiInputConnection<()>);

/// An open output.
pub struct Output(MidiOutputConnection);

impl Output {
    /// False: the system refused the message.
    pub fn send(&mut self, bytes: &[u8]) -> bool {
        self.0.send(bytes).is_ok()
    }
}

/// Every port of a direction as (identifier, name).
pub fn ports(input: bool) -> Vec<(String, String)> {
    if input {
        let Ok(midi) = MidiInput::new("oscairn") else { return Vec::new() };
        midi.ports().iter().filter_map(|p| Some((p.id(), midi.port_name(p).ok()?))).collect()
    } else {
        let Ok(midi) = MidiOutput::new("oscairn") else { return Vec::new() };
        midi.ports().iter().filter_map(|p| Some((p.id(), midi.port_name(p).ok()?))).collect()
    }
}

/// `receive` gets each message, on the system's MIDI thread, with its time in microseconds since some start.
pub fn open_input(identifier: &str, mut receive: impl FnMut(u64, &[u8]) + Send + 'static) -> Result<Input, String> {
    let mut midi = MidiInput::new("oscairn").map_err(|e| e.to_string())?;
    midi.ignore(Ignore::None); // the clock and transport messages are the engine's to use
    let port = midi.find_port_by_id(identifier).ok_or("no such MIDI input")?;
    midi.connect(&port, "oscairn input", move |micros, bytes, _| receive(micros, bytes), ()).map(Input).map_err(|e| e.to_string())
}

pub fn open_output(identifier: &str) -> Result<Output, String> {
    let midi = MidiOutput::new("oscairn").map_err(|e| e.to_string())?;
    let port = midi.find_port_by_id(identifier).ok_or("no such MIDI output")?;
    midi.connect(&port, "oscairn output").map(Output).map_err(|e| e.to_string())
}

pub(crate) fn open(input: bool, identifier: &str, receive: Receive, user: *mut c_void) -> Result<Port, String> {
    if input {
        let callback = Callback { receive, user };
        open_input(identifier, move |micros, bytes| callback.call(micros, bytes)).map(Port::Input)
    } else {
        open_output(identifier).map(|output| Port::Output(Mutex::new(output)))
    }
}

pub(crate) fn send(port: &Port, bytes: &[u8]) -> bool {
    match port {
        Port::Output(output) => output.lock().is_ok_and(|mut o| o.send(bytes)),
        Port::Input(_) => false,
    }
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Changes whenever the ports come or go: looked at once a second from a thread of the library's own, which starts with the first ask.
pub fn generation() -> u64 {
    static POLL: OnceLock<()> = OnceLock::new();
    POLL.get_or_init(|| {
        let _ = std::thread::Builder::new().name("oscairn midi ports".into()).spawn(|| {
            let signature = || (ports(true), ports(false));
            let mut last = signature();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let now = signature();
                if now != last {
                    last = now;
                    GENERATION.fetch_add(1, Relaxed);
                }
            }
        });
    });
    GENERATION.load(Relaxed)
}
