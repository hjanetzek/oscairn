// SPDX-License-Identifier: AGPL-3.0-or-later
//! A part's own ports (RFC jack-audio-and-midi, draft: a zynthian chain per Oscairn part): a JACK MIDI input and a stereo
//! output pair of a part alone, from a pool of slots the host has. Each slot is a 2-channel graph output port of the
//! graph's layout and a MIDI input; the host registers its JACK ports under the names a client gives when a part takes
//! the slot and unregisters them when the part lets it go.
//!
//! Which part holds which slot is the Session's state at run time, not the Performance's: it is not saved, and undo does
//! not open ports again. A slot is let go when its part no longer uses it, however that comes about: `parts.remove`,
//! `parts.jack {jack: null}`, an undo or redo that removes the part or moves it off the slot's port, and every Performance
//! opened in place of this one (performance.new, performance.load, library.load, a state load), which clears the history.

use super::parts::{check_input, DeviceRule};
use super::{channels_of, Session, GRAPH_OUTPUT};

/// The longest name a part's port takes: JACK's own limit is 255 bytes with the client's name and ':' before it.
pub const MAX_PORT_NAME: usize = 64;

/// The message for a call that asks for ports a part's own on an engine with none.
pub const NO_PART_PORTS: &str = "this engine has no ports of a part's own: start it with --audio jack";

/// The names a part's own ports get (RFC jack, draft): a JACK MIDI input and two audio outputs, as the client (zynthian)
/// names them; an empty name: that port is not made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartPortNames {
    pub midi_in: String,
    pub outputs: [String; 2],
}

/// What a slot opened: its graph output port (an output port ID of the graph's layout, 2 channels), and its MIDI input's
/// name as the host's MIDI endpoint list will show it (the endpoint is of kind Jack).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenedPorts {
    pub output: Option<u32>,
    pub midi_in: Option<String>,
}

/// A host's pool of ports of a part's own: `slots()` of them; `open` registers a slot's ports under the names, the ports
/// exist when it returns; `close` removes them. Called on the control thread.
pub trait PartPorts: Send {
    fn slots(&self) -> usize;
    fn open(&mut self, slot: usize, names: &PartPortNames) -> Result<OpenedPorts, String>;
    fn close(&mut self, slot: usize);
}

/// A slot a part holds: the part, the names it was opened with and what it opened.
#[derive(Clone, Debug)]
struct Held {
    part: u32,
    names: PartPortNames,
    opened: OpenedPorts,
}

/// The host's pool and who holds each slot.
#[derive(Default)]
pub(super) struct State {
    host: Option<Box<dyn PartPorts>>,
    slots: Vec<Option<Held>>,
}

impl State {
    /// A slot now held (one of the pool's: the pool chose it).
    fn hold(&mut self, slot: usize, held: Held) {
        if let Some(s) = self.slots.get_mut(slot) {
            *s = Some(held);
        }
    }
}

/// A port's name: 1 to MAX_PORT_NAME bytes, no ':' (JACK's separator of client and port) and no control characters.
fn check_port_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_PORT_NAME {
        return Err(format!("a port's name is 1 to {MAX_PORT_NAME} bytes"));
    }
    if name.chars().any(|c| c == ':' || c.is_control()) {
        return Err("a port's name has no ':' and no control characters".into());
    }
    Ok(())
}

/// The names together: at least one port, both outputs or neither, each name valid and none twice (JACK's names are one
/// list for a client; a MIDI input's device rule matches ignoring ASCII case, so case alone does not tell two apart).
fn check_names(names: &PartPortNames) -> Result<(), String> {
    let given: Vec<&str> = std::iter::once(names.midi_in.as_str()).chain(names.outputs.iter().map(String::as_str)).filter(|n| !n.is_empty()).collect();
    if given.is_empty() {
        return Err("a part's ports need at least one name".into());
    }
    if names.outputs[0].is_empty() != names.outputs[1].is_empty() {
        return Err("a part's outputs are a pair: both named or neither".into());
    }
    for (i, name) in given.iter().enumerate() {
        check_port_name(name)?;
        if given.iter().take(i).any(|n| n.eq_ignore_ascii_case(name)) {
            return Err(format!("the port name {name} is given twice"));
        }
    }
    Ok(())
}

/// Whether any of the names is one of `other`'s, ignoring ASCII case.
fn shares_a_name(names: &PartPortNames, other: &PartPortNames) -> bool {
    let list = |n: &PartPortNames| -> Vec<String> {
        std::iter::once(&n.midi_in).chain(n.outputs.iter()).filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase()).collect()
    };
    let theirs = list(other);
    list(names).iter().any(|n| theirs.contains(n))
}

/// The device rule that takes notes from exactly the MIDI input `endpoint`, of kind jack.
fn jack_rule(endpoint: &str) -> DeviceRule {
    DeviceRule::jack(endpoint)
}

impl Session {
    /// The host's pool of ports of a part's own (none: the null device, cpal). A pool replaced lets every slot of the last one go;
    /// the parts stay as they are.
    pub fn set_part_ports(&mut self, ports: Option<Box<dyn PartPorts>>) {
        self.close_part_slots(|_, _| true);
        let slots = ports.as_ref().map_or(0, |p| p.slots());
        self.part_ports.host = ports;
        self.part_ports.slots = vec![None; slots];
    }

    /// The pool: its slots and how many are free; none without one.
    pub fn part_ports_pool(&self) -> Option<(usize, usize)> {
        self.part_ports.host.as_ref()?;
        let slots = &self.part_ports.slots;
        Some((slots.len(), slots.iter().filter(|s| s.is_none()).count()))
    }

    /// A part's own ports, when it holds a slot: the names they were given and what the slot opened.
    pub fn part_ports_of(&self, part: u32) -> Option<(&PartPortNames, &OpenedPorts)> {
        self.part_ports.slots.iter().flatten().find(|h| h.part == part).map(|h| (&h.names, &h.opened))
    }

    /// `parts.add` with ports of the part's own: the first free slot opened under `names`, and a part playing to its output
    /// port and taking notes from its MIDI input alone. Refused, nothing is left: a slot that opened is closed again.
    pub fn add_part_with_ports(&mut self, name: &str, names: &PartPortNames) -> Result<(u32, OpenedPorts), String> {
        let (slot, opened) = self.open_part_slot(names, None)?;
        let mut input = super::PartInput::default();
        if let Some(endpoint) = &opened.midi_in {
            input.devices = vec![jack_rule(endpoint)];
        }
        match self.add_part(name, input, opened.output) {
            Ok(part) => {
                self.part_ports.hold(slot, Held { part, names: names.clone(), opened: opened.clone() });
                Ok((part, opened))
            }
            Err(e) => {
                self.close_slot(slot);
                Err(e)
            }
        }
    }

    /// `parts.jack`: a part's own ports set, changed (its last slot closed first, opened again if the new one is refused) or,
    /// with no names, let go: the part then plays to the main output and takes notes from every input.
    pub fn set_part_ports_of(&mut self, part: u32, names: Option<&PartPortNames>) -> Result<Option<OpenedPorts>, String> {
        self.find_part(part)?;
        let held = self.part_ports.slots.iter().position(|h| h.as_ref().is_some_and(|h| h.part == part));
        let Some(names) = names else {
            if self.part_ports.host.is_none() {
                return Err(NO_PART_PORTS.into());
            }
            let Some(slot) = held else { return Ok(None) }; // none of its own: as it is
            self.point_part(part, &OpenedPorts::default())?;
            self.close_slot(slot);
            return Ok(None);
        };
        if let Some(h) = held.and_then(|slot| self.part_ports.slots.get(slot)?.as_ref()) {
            if &h.names == names {
                return Ok(Some(h.opened.clone())); // as it is
            }
        }
        check_names(names)?; // before the old slot closes
        let old = held.and_then(|slot| self.part_ports.slots.get_mut(slot)?.take().map(|h| (slot, h)));
        if let (Some((slot, _)), Some(host)) = (&old, self.part_ports.host.as_mut()) {
            host.close(*slot);
        }
        let reopen = |s: &mut Session, refusal: String| -> String {
            let Some((slot, h)) = old.clone() else { return refusal };
            match s.part_ports.host.as_mut().map(|host| host.open(slot, &h.names)) {
                Some(Ok(opened)) => {
                    s.part_ports.hold(slot, Held { opened, ..h });
                    refusal
                }
                // Its old ports could not be made again: the part plays to the main output, as with no ports of its own.
                _ => {
                    let _ = s.point_part(part, &OpenedPorts::default());
                    format!("{refusal}; its last ports could not be opened again, so it plays to the main output")
                }
            }
        };
        let (slot, opened) = match self.open_part_slot(names, old.as_ref().map(|(slot, _)| *slot)) {
            Ok(o) => o,
            Err(e) => return Err(reopen(self, e)),
        };
        if let Err(e) = self.point_part(part, &opened) {
            self.close_slot(slot);
            return Err(reopen(self, e));
        }
        self.part_ports.hold(slot, Held { part, names: names.clone(), opened: opened.clone() });
        Ok(Some(opened))
    }

    /// The part plays to `opened`'s output (the main output when it has none) and takes notes from its MIDI input alone (from
    /// every input when it has none); its other input settings stay.
    fn point_part(&mut self, part: u32, opened: &OpenedPorts) -> Result<(), String> {
        let main = self.graph.output_ports().first().map(|p| p.id).ok_or("the graph has no audio outputs")?;
        let output = opened.output.unwrap_or(main);
        if channels_of(&self.graph, GRAPH_OUTPUT, output, true).is_none() {
            return Err("no such graph output port".into());
        }
        let mut input = self.find_part(part)?.input.clone();
        input.devices = opened.midi_in.iter().map(|e| jack_rule(e)).collect();
        check_input(&input)?;
        self.edit_wires(|s| {
            if let Some(p) = s.parts.iter_mut().find(|p| p.id == part) {
                (p.input, p.bus, p.output) = (input, 0, output);
            }
            s.build_parts()
        })
    }

    /// The first free slot (or `prefer`, when free) opened under `names`, checked: names valid and in no other slot, an
    /// output port of the layout's of 2 channels, a MIDI input when one was named. Refused, the slot is closed again.
    fn open_part_slot(&mut self, names: &PartPortNames, prefer: Option<usize>) -> Result<(usize, OpenedPorts), String> {
        if self.part_ports.host.is_none() {
            return Err(NO_PART_PORTS.into());
        }
        check_names(names)?;
        if let Some(h) = self.part_ports.slots.iter().flatten().find(|h| shares_a_name(names, &h.names)) {
            return Err(format!("a port name is in use by part {}", h.part));
        }
        let slots = &self.part_ports.slots;
        let slot = prefer.filter(|&s| slots.get(s).is_some_and(Option::is_none)).or_else(|| slots.iter().position(Option::is_none));
        let Some(slot) = slot else {
            return Err(format!("every one of the engine's {} slots for a part's own ports is taken", slots.len()));
        };
        let opened = self.part_ports.host.as_mut().map_or_else(|| Err(NO_PART_PORTS.to_owned()), |h| h.open(slot, names))?;
        let checked = (|| {
            if names.outputs[0].is_empty() {
                if opened.output.is_some() {
                    return Err("the host opened outputs that were not asked for".to_owned());
                }
            } else {
                let port = opened.output.ok_or("the host opened no outputs for the part")?;
                if channels_of(&self.graph, GRAPH_OUTPUT, port, true) != Some(2) {
                    return Err("the host's output for the part is no 2-channel graph output port".to_owned());
                }
                if self.part_ports.slots.iter().flatten().any(|h| h.opened.output == Some(port)) {
                    return Err("the host's output for the part is another slot's".to_owned());
                }
            }
            match (&opened.midi_in, names.midi_in.is_empty()) {
                (None, false) => Err("the host opened no MIDI input for the part".to_owned()),
                (Some(_), true) => Err("the host opened a MIDI input that was not asked for".to_owned()),
                (Some(e), false) if !jack_rule(e).valid() || e.is_empty() => Err("the host's MIDI input name is not one a device rule takes".to_owned()),
                _ => Ok(()),
            }
        })();
        if let Err(e) = checked {
            if let Some(host) = self.part_ports.host.as_mut() {
                host.close(slot);
            }
            return Err(e);
        }
        Ok((slot, opened))
    }

    /// A slot closed and free.
    fn close_slot(&mut self, slot: usize) {
        if let Some(s) = self.part_ports.slots.get_mut(slot) {
            *s = None;
        }
        if let Some(h) = self.part_ports.host.as_mut() {
            h.close(slot);
        }
    }

    /// The held slots `gone` says of (slot, holder) closed.
    fn close_part_slots(&mut self, gone: impl Fn(&Session, &Held) -> bool) {
        let closing: Vec<usize> = self.part_ports.slots.iter().enumerate().filter_map(|(i, h)| h.as_ref().filter(|h| gone(self, h)).map(|_| i)).collect();
        for slot in closing {
            self.close_slot(slot);
        }
    }

    /// The slots whose parts no longer use them let go: a part gone (removed, undone, another Performance opened), or one that
    /// plays elsewhere than its slot's output (or takes notes elsewhere than its MIDI input, for a slot with no outputs).
    /// After every commit (undo and redo commit too) and at each control tick, for an edit not committed yet.
    pub(super) fn reconcile_part_ports(&mut self) {
        if self.part_ports.slots.iter().all(Option::is_none) {
            return;
        }
        self.close_part_slots(|s, h| {
            let Some(p) = s.parts.iter().find(|p| p.id == h.part) else { return true };
            match (&h.opened.output, &h.opened.midi_in) {
                (Some(port), _) => p.bus != 0 || p.output != *port,
                (None, Some(endpoint)) => p.input.devices != [jack_rule(endpoint)],
                (None, None) => true,
            }
        });
    }

    /// Every slot let go: a Performance opened in place of this one, whose parts are not the last one's.
    pub(super) fn let_go_part_ports(&mut self) {
        self.close_part_slots(|_, _| true);
    }
}
