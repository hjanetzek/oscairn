// SPDX-License-Identifier: AGPL-3.0-or-later
//! `Session::meter`, `partMeters` and `wireMeters` (core/control/src/parts.cpp:1248-1433).

use super::{channels_of, pairs, Session, WireKind, WireOwner, GRAPH_INPUT, GRAPH_OUTPUT};
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

#[derive(Default)]
pub struct MeterShared {
    pub meters: Mutex<BTreeMap<u32, Vec<f64>>>,
    pub wire_meters: Mutex<BTreeMap<u32, Vec<f64>>>,
}
pub struct PartMeter {
    pub part: u32,
    pub peak: f64,
    pub channels: Vec<f64>,
    pub stolen: u64,
    pub hard_chokes: u64,
}

pub struct WireMeter {
    pub wire: u32,
    pub peak: f64,
    pub channels: Vec<f64>,
}

impl Session {
    /// Take each source's peaks once, then apply the wires' gains and the part faders.
    pub(crate) fn meter(&mut self) {
        let mut peaks = BTreeMap::new();
        for wire in &self.wires {
            if wire.kind == WireKind::Audio && !peaks.contains_key(&wire.from) {
                peaks.insert(wire.from, self.graph.take_peaks(wire.from));
            }
        }
        let mut wires: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
        let mut parts: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
        for wire in &self.wires {
            if wire.kind != WireKind::Audio {
                continue;
            }
            let Some(channels) = channels_of(&self.graph, wire.from, wire.from_port, false) else { continue };
            let mut bars = vec![0.0f64; (channels as usize).min(16)];
            let mut offset = 0u32;
            if wire.from != GRAPH_INPUT && wire.from != GRAPH_OUTPUT {
                if let Some(hosted) = self.graph.node(wire.from) {
                    hosted.host.ports(false, |ports| {
                        for port in ports {
                            if port.id == wire.from_port {
                                break;
                            }
                            offset += port.channels;
                        }
                    });
                }
            }
            let source = peaks.get(&wire.from).copied().unwrap_or([0.0; 16]);
            if !wire.mute {
                if let Some(compiled) = pairs(&self.graph, wire) {
                    for (from, _, gain) in compiled {
                        let at = from as usize;
                        if at < bars.len() && offset + from < 16 {
                            bars[at] = bars[at].max(f64::from(source[(offset + from) as usize]) * gain * wire.level);
                        }
                    }
                }
            }
            if wire.fader && wire.owner == WireOwner::Part && wire.via.is_empty() {
                let part = parts.entry(wire.part).or_default();
                part.resize(part.len().max(bars.len()), 0.0);
                for (channel, value) in bars.iter().enumerate() {
                    part[channel] = part[channel].max(*value);
                }
            }
            if wire.owner == WireOwner::Part && wire.enabled {
                for via in &wire.via {
                    let bus = parts.entry(via.bus).or_default();
                    bus.resize(bus.len().max(bars.len()), 0.0);
                    if via.mute {
                        continue;
                    }
                    let mut at = wire.clone();
                    at.pan = via.pan;
                    if let Some(compiled) = pairs(&self.graph, &at) {
                        for (from, _, gain) in compiled {
                            let channel = from as usize;
                            if channel < bus.len() && offset + from < 16 {
                                bus[channel] = bus[channel].max(f64::from(source[(offset + from) as usize]) * gain * via.level);
                            }
                        }
                    }
                }
            }
        }
        for part in &self.parts {
            parts.entry(part.id).or_default();
        }
        let hold = |held: &mut BTreeMap<u32, Vec<f64>>, now: &mut BTreeMap<u32, Vec<f64>>| {
            for (id, bars) in now.iter_mut() {
                if let Some(previous) = held.get(id) {
                    for (channel, value) in bars.iter_mut().enumerate() {
                        if let Some(old) = previous.get(channel) {
                            *value = value.max(old * 0.99);
                        }
                    }
                }
            }
            std::mem::swap(held, now);
        };
        let mut meters = self.shared.meter_state.meters.lock().unwrap_or_else(PoisonError::into_inner);
        let mut wire_meters = self.shared.meter_state.wire_meters.lock().unwrap_or_else(PoisonError::into_inner);
        hold(&mut meters, &mut parts);
        hold(&mut wire_meters, &mut wires);
    }

    pub fn part_meters(&self) -> Vec<PartMeter> {
        let mut out = Vec::new();
        let meters = self.shared.meter_state.meters.lock().unwrap_or_else(PoisonError::into_inner);
        for (part, channels) in meters.iter() {
            let peak = channels.iter().copied().fold(0.0, f64::max);
            let (mut stolen, mut hard_chokes) = (0, 0);
            if let Ok(nodes) = self.nodes_of(*part) {
                for node in nodes {
                    if let Some(cost) = self.graph.note_cost(node) {
                        stolen += cost.stolen + cost.stolen_for_device;
                        hard_chokes += cost.hard_chokes;
                    }
                }
            }
            out.push(PartMeter { part: *part, peak, channels: channels.clone(), stolen, hard_chokes });
        }
        out
    }

    pub fn wire_meters(&self) -> Vec<WireMeter> {
        let meters = self.shared.meter_state.wire_meters.lock().unwrap_or_else(PoisonError::into_inner);
        meters
            .iter()
            .map(|(wire, channels)| WireMeter {
                wire: *wire,
                peak: channels.iter().copied().fold(0.0, f64::max),
                channels: channels.clone(),
            })
            .collect()
    }
}
