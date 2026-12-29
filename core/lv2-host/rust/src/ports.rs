// SPDX-License-Identifier: AGPL-3.0-or-later
//! The LV2 host's port inventory and buffers (`core/lv2-host/Host.cpp:50-62, 429-523`): port kinds,
//! control ranges and flags, atom buffer sizing under `Lv2BufferLimits`, MIDI/patch classification,
//! and the per-port audio and atom storage.

use crate::clap::{Parameter, Port as HostPort, Lv2BufferLimits, CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_READONLY, CLAP_PARAM_IS_STEPPED};
use crate::lilv::uri::*;
use crate::lilv::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ignored,
    Audio,
    Control,
    Atom,
}

/// `Lv2Host::Port` (`Host.cpp:50-62`).
pub struct Port {
    pub kind: Kind,
    pub input: bool,
    pub midi: bool,
    pub time: bool,
    pub toggle: bool,
    pub optional: bool,
    pub patch: bool,
    pub requested_bytes: u32,
    pub channel: u32,
    pub midi_index: u32,
    pub control: f32,
    pub audio: Vec<f32>,
    pub atom: Vec<u64>,
    pub symbol: String,
}

impl Port {
    pub fn atom_bytes(&self) -> u32 {
        (self.atom.len() * std::mem::size_of::<u64>()) as u32
    }

    pub fn sequence(&mut self) -> *mut LV2_Atom_Sequence {
        self.atom.as_mut_ptr().cast()
    }

    pub fn sequence_const(&self) -> *const LV2_Atom_Sequence {
        self.atom.as_ptr().cast()
    }
}

/// What port setup produced, before the instance exists.
pub struct PortSetup {
    pub ports: Vec<Port>,
    pub parameters: Vec<Parameter>,
    pub inputs: Vec<HostPort>,
    pub outputs: Vec<HostPort>,
    pub note_inputs: u32,
    pub note_outputs: u32,
    pub patch_input: u32,
    pub sequence_size: i32,
    pub values: Vec<f64>,
}

fn aligned(n: u32) -> u64 {
    (n as u64 + 7) & !7u64
}

struct Ctx {
    world: *mut LilvWorld,
    plugin: *const LilvPlugin,
}

impl Ctx {
    unsafe fn is(&self, port: *const LilvPort, class: &str) -> bool {
        let n = OwnedNode::uri(self.world, class);
        lilv_port_is_a(self.plugin, port, n.as_ptr())
    }
    unsafe fn property(&self, port: *const LilvPort, name: &str) -> bool {
        let n = OwnedNode::uri(self.world, name);
        lilv_port_has_property(self.plugin, port, n.as_ptr())
    }
    unsafe fn supports(&self, port: *const LilvPort, type_: &str) -> bool {
        let n = OwnedNode::uri(self.world, type_);
        lilv_port_supports_event(self.plugin, port, n.as_ptr())
    }
}

unsafe fn number(node: *const LilvNode, fallback: f64) -> f64 {
    if !node.is_null() && (lilv_node_is_float(node) || lilv_node_is_int(node)) {
        lilv_node_as_float(node) as f64
    } else {
        fallback
    }
}

/// Parses `resize-port#minimumSize` as `std::from_chars` does after one leading '+' is removed.
fn parse_minimum_size(lexical: &str) -> Option<u64> {
    let text = lexical.strip_prefix('+').unwrap_or(lexical);
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()
}

/// `Host.cpp:429-518`: build the port list, parameters and budgets. Does not construct `Patch`.
///
/// # Safety
/// `world` and `plugin` must be valid Lilv pointers for the duration of this call.
pub unsafe fn setup(
    world: *mut LilvWorld,
    plugin: *const LilvPlugin,
    rate: f64,
    frames: u32,
    limits: Lv2BufferLimits,
    sequence_size_in: i32,
) -> Result<PortSetup, String> {
    let ctx = Ctx { world, plugin };
    let count = lilv_plugin_get_num_ports(plugin);
    if count > 256 {
        return Err("LV2 port limit exceeded (256)".to_string());
    }
    let mut ports: Vec<Port> = Vec::with_capacity(count as usize);
    let mut parameters: Vec<Parameter> = Vec::new();
    let mut inputs: Vec<HostPort> = Vec::new();
    let mut outputs: Vec<HostPort> = Vec::new();
    let mut values = vec![0f64; count as usize];
    for i in 0..count {
        let source = lilv_plugin_get_port_by_index(plugin, i);
        let symbol = node_text(lilv_port_get_symbol(plugin, source));
        let input = ctx.is(source, CORE__INPUT_PORT);
        if input == ctx.is(source, CORE__OUTPUT_PORT) {
            return Err("LV2 port has ambiguous direction".to_string());
        }
        let label = OwnedNode(lilv_port_get_name(plugin, source));
        let label_text = node_text(label.as_ptr());
        let mut port = Port {
            kind: Kind::Ignored,
            input,
            midi: false,
            time: false,
            toggle: false,
            optional: false,
            patch: false,
            requested_bytes: 0,
            channel: 0,
            midi_index: 0,
            control: 0.0,
            audio: Vec::new(),
            atom: Vec::new(),
            symbol,
        };
        values[i as usize] = 0.0;
        if ctx.is(source, CORE__AUDIO_PORT) {
            port.kind = Kind::Audio;
            port.channel = if input { inputs.len() as u32 } else { outputs.len() as u32 };
            let list = if input { &mut inputs } else { &mut outputs };
            list.push(HostPort { id: i, name: label_text, channels: 1, flags: 0 });
            port.audio.resize(frames as usize, 0.0);
        } else if ctx.is(source, CORE__CONTROL_PORT) {
            port.kind = Kind::Control;
            let (mut d, mut lo, mut hi): (*mut LilvNode, *mut LilvNode, *mut LilvNode) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            lilv_port_get_range(plugin, source, &mut d, &mut lo, &mut hi);
            let default_node = OwnedNode(d);
            let min_node = OwnedNode(lo);
            let max_node = OwnedNode(hi);
            let scale = if ctx.property(source, CORE__SAMPLE_RATE) { rate } else { 1.0 };
            let mut minimum = number(min_node.as_ptr(), 0.0) * scale;
            let mut maximum = number(max_node.as_ptr(), 1.0) * scale;
            let mut initial = number(default_node.as_ptr(), 0.0);
            if !minimum.is_finite()
                || !maximum.is_finite()
                || !initial.is_finite()
                || minimum > maximum
                || minimum.abs() > f32::MAX as f64
                || maximum.abs() > f32::MAX as f64
            {
                return Err("Invalid LV2 control range".to_string());
            }
            let mut flags = if input { CLAP_PARAM_IS_AUTOMATABLE } else { CLAP_PARAM_IS_READONLY };
            port.toggle = ctx.property(source, CORE__TOGGLED);
            if port.toggle {
                minimum = 0.0;
                maximum = 1.0;
                initial = if initial > 0.0 { 1.0 } else { 0.0 };
                flags |= CLAP_PARAM_IS_STEPPED;
            } else if ctx.property(source, CORE__INTEGER) {
                minimum = minimum.ceil();
                maximum = maximum.floor();
                if minimum > maximum {
                    return Err("LV2 integer range contains no integer".to_string());
                }
                initial = initial.trunc();
                flags |= CLAP_PARAM_IS_STEPPED;
            }
            initial = initial.clamp(minimum, maximum);
            port.control = initial as f32;
            values[i as usize] = initial;
            let logarithmic = ctx.property(source, PORT_PROPS__LOGARITHMIC);
            parameters.push(Parameter { id: i, name: label_text, module: String::new(), minimum, maximum, default_value: initial, flags, logarithmic });
        } else if ctx.is(source, ATOM__ATOM_PORT) {
            let buffer_type = OwnedNode::uri(world, ATOM__BUFFER_TYPE);
            let sequence_type = OwnedNode::uri(world, ATOM__SEQUENCE);
            let types = OwnedNodes(lilv_port_get_value(plugin, source, buffer_type.as_ptr()));
            if !lilv_nodes_contains(types.as_ptr(), sequence_type.as_ptr()) {
                if ctx.property(source, CORE__CONNECTION_OPTIONAL) {
                    ports.push(port);
                    continue;
                }
                return Err("Unsupported LV2 atom buffer type (requires Sequence)".to_string());
            }
            let minimum_key = OwnedNode::uri(world, RESIZE_PORT__MINIMUM_SIZE);
            let minimum = OwnedNode(lilv_port_get(plugin, source, minimum_key.as_ptr()));
            port.optional = ctx.property(source, CORE__CONNECTION_OPTIONAL);
            let mut requested: u64 = 0;
            let mut valid_minimum = true;
            if !minimum.0.is_null() {
                let lexical = node_text(minimum.as_ptr());
                valid_minimum = lilv_node_is_int(minimum.as_ptr()) && parse_minimum_size(&lexical).is_some_and(|v| { requested = v; true });
            }
            if !valid_minimum {
                if port.optional {
                    ports.push(port);
                    continue;
                }
                return Err(format!("Invalid LV2 Atom minimumSize on port {i}"));
            }
            let bytes = if requested > limits.max_port_bytes as u64 {
                requested
            } else {
                aligned(limits.default_bytes.max(requested as u32))
            };
            if bytes > limits.max_port_bytes as u64 {
                if port.optional {
                    ports.push(port);
                    continue;
                }
                return Err(format!("LV2 Atom port {i} requires {bytes} bytes; per-port limit is {}", limits.max_port_bytes));
            }
            port.kind = Kind::Atom;
            port.requested_bytes = bytes as u32;
            port.midi = ctx.supports(source, MIDI__MIDI_EVENT);
            port.time = ctx.supports(source, TIME__POSITION);
            port.patch = ctx.supports(source, PATCH__MESSAGE) || ctx.supports(source, PATCH__SET) || ctx.supports(source, PATCH__GET);
        } else if !ctx.property(source, CORE__CONNECTION_OPTIONAL) {
            return Err(format!("Unsupported required LV2 port: {label_text}"));
        }
        ports.push(port);
    }
    let mut sequence_size = sequence_size_in;
    let mut total_bytes: u64 = 0;
    for optional in [false, true] {
        for port in ports.iter_mut() {
            if port.kind == Kind::Atom && port.optional == optional {
                if total_bytes + port.requested_bytes as u64 > limits.max_total_bytes as u64 {
                    if optional {
                        port.kind = Kind::Ignored;
                        continue;
                    }
                    return Err(format!("LV2 Atom buffers require more than total per-instance limit of {} bytes", limits.max_total_bytes));
                }
                total_bytes += port.requested_bytes as u64;
                port.atom.resize((port.requested_bytes / 8) as usize, 0);
                sequence_size = sequence_size.max(port.atom_bytes() as i32);
            }
        }
    }
    let mut note_inputs = 0u32;
    let mut note_outputs = 0u32;
    for port in ports.iter_mut() {
        if port.kind == Kind::Atom && port.midi {
            if port.input {
                port.midi_index = note_inputs;
                note_inputs += 1;
            } else {
                port.midi_index = note_outputs;
                note_outputs += 1;
            }
        }
    }
    let mut patch_input = u32::MAX;
    for (i, port) in ports.iter().enumerate() {
        if port.kind == Kind::Atom && port.patch && port.input && patch_input == u32::MAX {
            patch_input = i as u32;
        }
    }
    Ok(PortSetup { ports, parameters, inputs, outputs, note_inputs, note_outputs, patch_input, sequence_size, values })
}
