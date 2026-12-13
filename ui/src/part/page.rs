// SPDX-License-Identifier: AGPL-3.0-or-later
//! The PART page (#531): the part's settings as the parameters of a page drawn from the host's own layout file
//! (`ui/layouts/part.json`, docs/layout-file.md), by the same renderer as a plugin's page (params.rs). The page asks
//! the engine nothing: the shell gives it this part's parameters, values and value texts whole (`page`), and a value
//! the page sets comes back here (`page_set`), which edits the part with the requests the Part settings list sends.
//!
//! A choice is a stepped parameter whose value is the choice's place in its list (an output, a key, notes at once).
//! An action is a list whose first value names the thing and the rest are what can be done to it (the name: Rename,
//! Remove part, the screen keys; the sound: Load, Save as, Insert effects): choosing one does it, and the value goes back
//! to the first. A hidden fact
//! a visibility rule needs (the part takes notes, a send's bus is there) is a read-only parameter on no page.

use super::{pan_text, signed, Item, Menu, Outcome, Screen, RECEIVE};
use crate::play::{devices_name, fraction, level_at, note_name};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The page's parameters (as `params.list` words them), their values, and each value's text by parameter and value bits.
pub type Page = (Value, Vec<(u32, f64)>, HashMap<(u32, u64), String>);

/// The host's layout file of the PART page.
pub const LAYOUT: &str = include_str!("../../layouts/part.json");

/// The sends the page has room for: the layout file names one slider for each.
pub const SENDS: u32 = 8;

const NAME: u32 = 1;
const POWER: u32 = 2;
const MUTE: u32 = 3;
const SOLO: u32 = 4;
const SOUND: u32 = 5;
const LEVEL: u32 = 6;
const PAN: u32 = 7;
const KEY_LOW: u32 = 8;
const KEY_HIGH: u32 = 9;
const VELOCITY_LOW: u32 = 10;
const VELOCITY_HIGH: u32 = 11;
const TRANSPOSE: u32 = 12;
const OCTAVE: u32 = 13;
const DEVICES: u32 = 20;
const CHANNEL: u32 = 21;
const KEY_INPUT: u32 = 22;
/// The receive classes from here on, in `CLASSES`' order.
const RECEIVES: u32 = 23;
const OUTPUT: u32 = 40;
const MIDI_OUT: u32 = 41;
const MIDI_CHANNEL: u32 = 42;
/// Send n (1 to `SENDS`) is `SEND + n`; whether its bus is there, `SEND_SHOWN + n`.
const SEND: u32 = 50;
const SEND_SHOWN: u32 = 60;
const MAX_NOTES: u32 = 70;
const RESERVE: u32 = 71;
const PRIORITY: u32 = 72;
const KEY: u32 = 80;
const SCALE: u32 = 81;
/// Hidden facts for visibility rules: the part takes notes, it is no bus, it has note input wires, a key of its own.
const TAKES_NOTES: u32 = 90;
const NOT_BUS: u32 = 91;
const HAS_INPUT: u32 = 92;
const OWN_KEY: u32 = 93;

/// What `parts.input`'s `receive` names, the pedals first, with the page's names.
const CLASSES: [(&str, &str); 10] = [
    ("sustain", "Sustain pedal"),
    ("sostenuto", "Sostenuto pedal"),
    ("soft", "Soft pedal"),
    ("pitchBend", "Pitch bend"),
    ("modulation", "Mod wheel"),
    ("breath", "Breath"),
    ("foot", "Foot controller"),
    ("expression", "Expression"),
    ("portamento", "Portamento"),
    ("aftertouch", "Aftertouch"),
];

/// The choice items by their parameter.
fn choice_item(id: u32) -> Option<Item> {
    Some(match id {
        CHANNEL => Item::Channel,
        OUTPUT => Item::Output,
        MIDI_CHANNEL => Item::MidiChannel,
        MAX_NOTES => Item::MaxNotes,
        RESERVE => Item::Reserve,
        PRIORITY => Item::Priority,
        KEY => Item::Key,
        SCALE => Item::Scale,
        _ => return None,
    })
}

/// A parameter of the page as `params.list` words one; its default (what Reset puts back) the least it can be from 0.
fn param(id: u32, name: &str, min: f64, max: f64, stepped: bool) -> Value {
    json!({"id": id, "name": name, "module": "Part", "minimum": min, "maximum": max, "defaultValue": min.max(0.).min(max), "stepped": stepped})
}

impl Screen {
    /// The part's own settings as the PART page shows them: its parameters (as `params.list` gives a plugin's), their
    /// values, and the texts of each value shown. What was said last (a refusal) is `said`.
    pub fn page(&self) -> Page {
        // shortcut: the PART page shows one zone, the part's first (its input's), as the Part settings list does; a lane
        // per zone of a split needs the zones' keys on the chain's lanes and a layout element that repeats per zone.
        let mut list = Vec::new();
        let mut values = Vec::new();
        let mut texts = HashMap::new();
        // A stepped parameter's words are its values' from the minimum; a continuous one's, its value's.
        let mut put = |p: Value, value: f64, words: Vec<String>| {
            let id = p["id"].as_u64().unwrap_or(0) as u32;
            let min = p["minimum"].as_f64().unwrap_or(0.);
            let stepped = p["stepped"] == true;
            for (k, w) in words.into_iter().enumerate() {
                texts.insert((id, if stepped { min + k as f64 } else { value }.to_bits()), w);
            }
            list.push(p);
            values.push((id, value));
        };
        let flag = |key: &str| self.part[key].as_bool().unwrap_or(false);
        let on_off = || vec!["Off".to_string(), "On".to_string()];
        let notes = self.part["input"]["kind"] == "notes";
        let not_bus = self.part["input"]["kind"] != "bus";
        let mut name_choices = vec![if self.removing { "Remove part? Choose it again".to_string() } else { self.part["name"].as_str().unwrap_or_default().to_string() }, "Rename…".into(), "Remove part…".into()];
        if self.keys && not_bus {
            name_choices.push("Play on the screen keys…".into());
        }
        put(param(NAME, "Name", 0., name_choices.len() as f64 - 1., true), 0., name_choices);
        put(json!({"id": POWER, "name": "Power", "module": "Part", "minimum": 0, "maximum": 1, "defaultValue": 1, "stepped": true}), self.plugin_on() as u8 as f64, on_off());
        put(param(MUTE, "Mute", 0., 1., true), flag("mute") as u8 as f64, on_off());
        put(param(SOLO, "Solo", 0., 1., true), flag("solo") as u8 as f64, on_off());
        put(param(SOUND, "Sound", 0., 3., true), 0., vec![self.sound_name(), "Load sound…".into(), "Save as sound…".into(), "Insert effects…".into()]);
        let level = self.part["level"].as_f64().unwrap_or(1.);
        put(json!({"id": LEVEL, "name": "Level", "module": "Part", "minimum": 0, "maximum": 1, "defaultValue": 1, "stepped": false}), fraction(level, 1.) as f64, vec![super::db(level)]);
        let pan = self.part["pan"].as_f64().unwrap_or(0.);
        put(param(PAN, "Pan", -1., 1., false), pan, vec![pan_text(pan)]);
        let (low, high, transpose) = self.zone();
        let (low_velocity, high_velocity) = self.velocities();
        let keys = |field: &str, id: u32, name: &str| json!({"id": id, "name": name, "module": "Part", "field": field, "index": 1, "minimum": 0, "maximum": 127, "defaultValue": if id.is_multiple_of(2) { 0 } else { 127 }, "stepped": true});
        put(keys("keyLow", KEY_LOW, "Lowest key"), low as f64, (0..128).map(note_name).collect());
        put(keys("keyHigh", KEY_HIGH, "Highest key"), high as f64, (0..128).map(note_name).collect());
        put(keys("velocityLow", VELOCITY_LOW, "Lowest velocity"), low_velocity as f64, vec![]);
        put(keys("velocityHigh", VELOCITY_HIGH, "Highest velocity"), high_velocity as f64, vec![]);
        let (octave, semitones) = split_transpose(transpose);
        put(param(TRANSPOSE, "Transpose", -11., 11., true), semitones as f64, (-11..=11).map(signed).collect());
        put(param(OCTAVE, "Octave", -2., 2., true), octave as f64, (-2..=2).map(signed).collect());
        let mut menu = |id: u32, name: &str, m: Menu, summary: String| {
            let rules = self.rules(m);
            let mut words = vec![summary];
            words.extend(self.options(m).into_iter().map(|(label, o)| {
                let ticked = match &o {
                    None => rules.is_empty(),
                    Some(r) => rules.contains(r),
                };
                format!("{}{label}", if ticked { "✓ " } else { "" })
            }));
            put(param(id, name, 0., words.len() as f64 - 1., true), 0., words);
        };
        menu(DEVICES, "Plays from", Menu::Devices, devices_name(&self.part["input"]["devices"]));
        menu(MIDI_OUT, "MIDI out", Menu::MidiOut, self.midi_out_name());
        put(param(KEY_INPUT, "Key input", 0., 1., true), self.input_on() as u8 as f64, on_off());
        for (k, (_, name)) in CLASSES.iter().enumerate() {
            // The pedals as the Part settings list words them; the other classes come from devices, not pedals.
            let words: Vec<String> = if k < 3 { RECEIVE.iter().map(|r| r.1.to_string()).collect() } else { ["Every device", "None", "Its devices'"].map(String::from).to_vec() };
            put(param(RECEIVES + k as u32, name, 0., 2., true), self.receive(k) as f64, words);
        }
        for (id, item) in [(CHANNEL, Item::Channel), (OUTPUT, Item::Output), (MIDI_CHANNEL, Item::MidiChannel), (MAX_NOTES, Item::MaxNotes), (RESERVE, Item::Reserve), (PRIORITY, Item::Priority), (KEY, Item::Key), (SCALE, Item::Scale)] {
            let (choices, now) = self.choices(item).unwrap_or_default();
            let at = choices.iter().position(|c| *c == now).unwrap_or(0);
            let name = match item {
                Item::Channel => "Channel",
                Item::Output => "Plays to",
                Item::MidiChannel => "MIDI out channel",
                Item::MaxNotes => "Notes at once",
                Item::Reserve => "Reserved notes",
                Item::Priority => "Priority",
                Item::Key => "Key",
                _ => "Scale",
            };
            put(param(id, name, 0., choices.len().max(1) as f64 - 1., true), at as f64, choices.iter().map(|c| self.choice_text(item, *c)).collect());
        }
        let buses = self.buses();
        for n in 1..=SENDS {
            let bus = buses.get(n as usize - 1);
            let level = bus.map_or(0., |b| self.send_level_of(b.0));
            let name = bus.map_or_else(|| format!("Send {n}"), |b| format!("Send to {}", b.1));
            put(param(SEND + n, &name, 0., 1., false), fraction(level, 1.) as f64, vec![super::db(level)]);
            put(json!({"id": SEND_SHOWN + n, "name": format!("Send {n} shown"), "module": "Part", "minimum": 0, "maximum": 1, "stepped": true, "flags": crate::grid::FLAG_READONLY}), bus.is_some() as u8 as f64, vec![]);
        }
        for (id, name, on) in [(TAKES_NOTES, "Takes notes", notes), (NOT_BUS, "Not a bus", not_bus), (HAS_INPUT, "Has key input", !self.input_wires().is_empty()), (OWN_KEY, "Own key", self.part["key"].is_object())] {
            put(json!({"id": id, "name": name, "module": "Part", "minimum": 0, "maximum": 1, "stepped": true, "flags": crate::grid::FLAG_READONLY}), on as u8 as f64, vec![]);
        }
        (json!({"parameters": list}), values, texts)
    }

    /// Values the page set: each applied to the part with the request the Part settings list sends for it. What it
    /// leads to (the keyboard for a name, the sound chooser, the part removed) is the last thing that is not Stay.
    pub fn page_set(&mut self, values: &[(u32, f64)]) -> Outcome {
        let mut outcome = Outcome::Stay;
        for &(id, value) in values {
            let to = value.round() as i64;
            let o = match id {
                NAME => match to {
                    1 => self.press(Item::Name),
                    2 => self.press(Item::Remove),
                    3 => self.press(Item::Keyboard),
                    _ => Outcome::Stay,
                },
                SOUND => match to {
                    // Load and Save as both open the sound chooser, where saving is (sounds.rs); the chain screen edits
                    // what the column only lists (splits, presets, removing a plugin).
                    1 | 2 => Outcome::Sound,
                    3 => Outcome::Chain,
                    _ => Outcome::Stay,
                },
                POWER if (to == 1) != self.plugin_on() => self.press(Item::PluginOn),
                MUTE if (to == 1) != self.part["mute"].as_bool().unwrap_or(false) => self.press(Item::Mute),
                SOLO if (to == 1) != self.part["solo"].as_bool().unwrap_or(false) => self.press(Item::Solo),
                KEY_INPUT if (to == 1) != self.input_on() => self.press(Item::InputOn),
                LEVEL => {
                    let level = level_at(value as f32, 1.);
                    if self.part["level"].as_f64() != Some(level) {
                        self.part["level"] = json!(level);
                        self.send_level();
                    }
                    Outcome::Stay
                }
                PAN => {
                    let pan = (value.clamp(-1., 1.) * 100.).round() / 100.;
                    if self.part["pan"].as_f64() != Some(pan) {
                        self.part["pan"] = json!(pan);
                        let params = json!({"part": self.id, "pan": pan});
                        self.edit("parts.pan", params);
                    }
                    Outcome::Stay
                }
                KEY_LOW | KEY_HIGH | TRANSPOSE | OCTAVE => {
                    let (low, high, transpose) = self.zone();
                    let (octave, semitones) = split_transpose(transpose);
                    let (l, h, t) = match id {
                        KEY_LOW => (to.clamp(0, 127), high.max(to.clamp(0, 127)), transpose),
                        KEY_HIGH => (low.min(to.clamp(0, 127)), to.clamp(0, 127), transpose),
                        TRANSPOSE => (low, high, (octave * 12 + to.clamp(-11, 11)).clamp(-super::TRANSPOSE, super::TRANSPOSE)),
                        _ => (low, high, (to.clamp(-2, 2) * 12 + semitones).clamp(-super::TRANSPOSE, super::TRANSPOSE)),
                    };
                    if (l, h, t) != (low, high, transpose) {
                        self.set_zone(l, h, t);
                        self.send_input();
                    }
                    Outcome::Stay
                }
                VELOCITY_LOW | VELOCITY_HIGH => {
                    let (low, high) = self.velocities();
                    let to = to.clamp(0, 127);
                    let (l, h) = if id == VELOCITY_LOW { (to, high.max(to)) } else { (low.min(to), to) };
                    if (l, h) != (low, high) {
                        self.set_velocities(l, h);
                        self.send_input();
                    }
                    Outcome::Stay
                }
                DEVICES | MIDI_OUT if to >= 1 => {
                    let menu = if id == DEVICES { Menu::Devices } else { Menu::MidiOut };
                    if let Some((_, o)) = self.options(menu).into_iter().nth(to as usize - 1) {
                        self.toggle(menu, o);
                    }
                    Outcome::Stay
                }
                id if (RECEIVES..RECEIVES + CLASSES.len() as u32).contains(&id) => {
                    self.set_receive((id - RECEIVES) as usize, to.clamp(0, 2) as usize);
                    Outcome::Stay
                }
                id if id > SEND && id <= SEND + SENDS => {
                    if let Some((bus, _)) = self.buses().get((id - SEND) as usize - 1).cloned() {
                        let was = self.send_level_of(bus);
                        let level = level_at(value as f32, 1.);
                        if level != was {
                            self.set_send(bus, level);
                        }
                    }
                    Outcome::Stay
                }
                id => {
                    if let (Some(item), Some((choices, now))) = (choice_item(id), choice_item(id).and_then(|i| self.choices(i))) {
                        let at = choices.iter().position(|c| *c == now).unwrap_or(0) as i64;
                        if to != at {
                            self.dial_choice(item, to - at);
                        }
                    }
                    Outcome::Stay
                }
            };
            if o != Outcome::Stay {
                outcome = o;
            }
        }
        // Remove part waits for a second choice of it; anything else lets it go.
        if !values.iter().any(|&(id, v)| id == NAME && v.round() == 2.) {
            self.removing = false;
        }
        outcome
    }

    pub fn said(&self) -> &str {
        &self.said
    }

    /// A class's receive (`CLASSES`): its place in `RECEIVE`, every device's when the part names none.
    fn receive(&self, class: usize) -> usize {
        RECEIVE.iter().position(|r| self.part["input"]["receive"][CLASSES[class].0] == r.0).unwrap_or(0)
    }

    fn set_receive(&mut self, class: usize, to: usize) {
        if to == self.receive(class) {
            return;
        }
        if !self.part["input"]["receive"].is_object() {
            self.part["input"]["receive"] = json!({});
        }
        let receive = &mut self.part["input"]["receive"];
        if to == 0 {
            receive.as_object_mut().map(|r| r.remove(CLASSES[class].0));
        } else {
            receive[CLASSES[class].0] = json!(RECEIVE[to].0);
        }
        self.send_input();
    }
}

/// A transpose in semitones as octaves and the semitones left, each toward zero: +13 is +1 and +1, −13 is −1 and −1.
fn split_transpose(t: i64) -> (i64, i64) {
    (t / 12, t % 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transpose_splits_into_octaves_and_semitones_toward_zero() {
        assert_eq!(split_transpose(0), (0, 0));
        assert_eq!(split_transpose(13), (1, 1));
        assert_eq!(split_transpose(-13), (-1, -1));
        assert_eq!(split_transpose(24), (2, 0));
        assert_eq!(split_transpose(-5), (0, -5));
    }
}
