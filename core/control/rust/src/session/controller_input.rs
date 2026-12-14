// SPDX-License-Identifier: AGPL-3.0-or-later
//! The device's control groups (control_groups.h, RFC 0024) and what the controller input keeps of them
//! (controller_input.cpp's control-thread side): the groups and ports controllers.set gives, and each group's position.
//!
//! shortcut: only what assignments.* reads so far. The MIDI and panel input (midi, control, play, pickup, links and
//! holding), the snapshot service() compiles, controllers.view's part, screen and positions, and controllers.get's
//! state come with the controller input section; until then invalidate() and set_unlinked() have nothing to refresh.

use super::Session;

/// BankKind: a part's Assign banks, the role banks, and its effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BankKind {
    #[default]
    Assign,
    Filter,
    AmpEG,
    EQ,
    Levels,
    Effects,
}
/// bankKinds, as profiles name rows.
const BANK_KINDS: [(&str, BankKind); 6] = [
    ("assign", BankKind::Assign),
    ("filter", BankKind::Filter),
    ("ampEG", BankKind::AmpEG),
    ("eq", BankKind::EQ),
    ("levels", BankKind::Levels),
    ("effects", BankKind::Effects),
];
pub fn bank_kind(name: &str) -> Option<BankKind> {
    BANK_KINDS.iter().find(|k| k.0 == name).map(|k| k.1)
}

/// ControlGroup::Role.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupRole {
    Notes,
    Screen,
    #[default]
    Assign,
    Fixed,
}
pub const GROUP_ROLES: [(&str, GroupRole); 4] =
    [("notes", GroupRole::Notes), ("screen", GroupRole::Screen), ("assign", GroupRole::Assign), ("fixed", GroupRole::Fixed)];

/// Encoding: how a control's value is sent. Steps: one value for a step up and another for a step down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Absolute,
    TwosComplement,
    BinaryOffset,
    SignMagnitude,
    Steps,
}
pub const ENCODINGS: [(&str, Encoding); 5] = [
    ("absolute", Encoding::Absolute),
    ("twosComplement", Encoding::TwosComplement),
    ("binaryOffset", Encoding::BinaryOffset),
    ("signMagnitude", Encoding::SignMagnitude),
    ("steps", Encoding::Steps),
];

/// ControlGroup::Midi::Message. Pressure: channel pressure, a group of one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MidiMessage {
    #[default]
    CC,
    Note,
    PitchBend,
    Pressure,
}
pub const MIDI_MESSAGES: [(&str, MidiMessage); 4] =
    [("cc", MidiMessage::CC), ("note", MidiMessage::Note), ("pitchBend", MidiMessage::PitchBend), ("pressure", MidiMessage::Pressure)];

/// ControlGroup::Midi: how an external controller's group talks MIDI; an empty device: not MIDI (a panel's own).
#[derive(Clone, Debug, PartialEq)]
pub struct GroupMidi {
    pub device: String,
    pub port: u32,
    pub channel: u32,
    pub channels: Vec<u32>,
    pub message: MidiMessage,
    pub numbers: Vec<u8>,
    pub encodings: Vec<Encoding>,
    pub steps: Vec<[u8; 2]>,
    pub latch: bool,
    pub feedback: bool,
}
impl Default for GroupMidi {
    fn default() -> Self {
        GroupMidi {
            device: String::new(),
            port: 1,
            channel: 1,
            channels: Vec::new(),
            message: MidiMessage::CC,
            numbers: Vec::new(),
            encodings: Vec::new(),
            steps: Vec::new(),
            latch: false,
            feedback: false,
        }
    }
}

/// ControlGroup::Row: a hardware row, a bank its row button picks directly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupRow {
    pub name: String,
    pub bank: BankKind,
}

/// ControlGroup: a group of a device's controls, its kind (knobs, faders, buttons, wheels...), count and role. follows
/// and rest come only from a host's profile, never from controllers.set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ControlGroup {
    pub role: GroupRole,
    pub kind: String,
    pub count: u32,
    pub rows: Vec<GroupRow>,
    pub modes: Vec<String>,
    pub scenes: bool,
    pub paged: bool,
    pub switches: bool,
    pub panic: bool,
    pub functions: Vec<String>,
    pub follows: Vec<String>,
    pub rest: Vec<f64>,
    pub midi: GroupMidi,
}

/// Control::ControllerPort: which input is which controller profile's port.
#[derive(Clone, Debug, PartialEq)]
pub struct ControllerPort {
    pub input: String,
    pub device: String,
    pub port: u32,
}

/// ControllerInput's control-thread state: the groups and ports as set, and where each group is.
#[derive(Default)]
pub(super) struct ControllerInput {
    pub(super) groups: Vec<ControlGroup>,
    ports: Vec<ControllerPort>,
    pub(super) positions: Vec<u32>,
}
impl ControllerInput {
    /// ControllerInput::set.
    fn set(&mut self, groups: Vec<ControlGroup>, ports: Vec<ControllerPort>) {
        self.positions = vec![0; groups.len()];
        (self.groups, self.ports) = (groups, ports);
    }
    /// ControllerInput::invalidate: the Session's assignments changed. shortcut: no snapshot to compile again yet.
    pub(super) fn invalidate(&mut self) {}
    /// ControllerInput::setUnlinked: the controllers' copy of the unlinked inputs. shortcut: the Session's is the only
    /// one until the input runs on its own threads.
    pub(super) fn set_unlinked(&mut self) {}
}

impl Session {
    /// Session::setControllers: the device's control groups and the controllers' ports, as the app resolves them.
    pub fn set_controllers(&mut self, groups: Vec<ControlGroup>, ports: Vec<ControllerPort>) -> Result<(), String> {
        if groups.len() > 64 || ports.len() > 64 {
            return Err("at most 64 control groups and 64 ports".to_owned());
        }
        // setHostControllers with no host groups, ports or ignored inputs. shortcut: no host profile yet.
        let heard: Vec<_> = self.parts.iter().map(|p| self.input_for(p, &self.physical.assignments)).collect();
        self.controller.set(groups, ports);
        // Which controllers a Sound's assignment replaces follows the groups' functions.
        let changed = self.parts.iter().zip(&heard).any(|(p, h)| self.input_for(p, &self.physical.assignments) != *h);
        if changed {
            self.build_parts()?;
            self.sync_wires()?;
        }
        Ok(())
    }
}
