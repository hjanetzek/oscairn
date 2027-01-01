// SPDX-License-Identifier: AGPL-3.0-or-later
//! Parameter automation from the host (RFC jack-audio-and-midi, draft: modulation from the host): the targets a client
//! registers (`automation.target`), on the control thread; the host's audio callback reads its TPI area's records and
//! hands each to `SessionAudio::automate`, which the graph applies at its frame of the block.
//!
//! A target is a node's parameter, by index (below `AUTOMATION_TARGETS`), the same for the same parameter while its node
//! plays. A target whose node goes (a part removed, a Performance or Sound loaded, `parts.loadState`, `graph.remove`:
//! node IDs change) or whose parameter goes is dropped, and every client hears which (`automation.dropped`), checked at
//! each commit and each service tick. While records drive a target's value its values are not published as changes
//! (no echo), and a save writes its base (`automation.base`) where one was given, not the value the records have it at.

use super::{Session, SessionAudio};
use oscairn_engine_core::graph::Host;
use oscairn_engine_core::graph::{AutomateResult, AutomationKind, AutomationTarget, AUTOMATION_TARGETS};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Weak};

/// The TPI version the engine reads (clapjack's `TPI_VERSION`).
pub const AUTOMATION_VERSION: u32 = 1;
/// The drops kept for clients that have not heard them yet; one further back hears that it missed some.
const DROPS_KEPT: usize = AUTOMATION_TARGETS;

/// What the host attached: its TPI area's version and the JACK port a renderer connects its order output to, if any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutomationAttached {
    pub version: u32,
    pub order_port: String,
}

/// `session.status`'s `automation`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutomationStatus {
    pub version: u32,
    /// The targets registered now.
    pub targets: usize,
    pub attached: Option<AutomationAttached>,
    /// The records refused since the engine started: an unknown target, a value not finite, a `MOD` on a parameter that
    /// takes none; and past a block's room.
    pub invalid: u64,
    pub full: u64,
}

/// The drops after a client's cursor.
pub struct AutomationDrops {
    pub latest: u64,
    /// Some went past what is kept: the client registers every target again.
    pub lost: bool,
    pub targets: Vec<u32>,
}

struct Target {
    node: u32,
    param: u32,
    host: Weak<Host>,
    revision: u64, // its plugin's parameter revision when last checked
    base: Option<f64>,
}

#[derive(Default)]
pub(super) struct State {
    targets: Vec<Option<Target>>, // by index; grows to AUTOMATION_TARGETS at most
    by_address: BTreeMap<(u32, u32), u32>,
    registered: usize,
    attached: Option<AutomationAttached>,
    drops: VecDeque<(u64, u32)>,
    sequence: u64,
}

impl Session {
    /// `automation.target`: the index of `node`'s parameter `param` as an automation target, registered if it is not.
    pub fn automation_target(&mut self, node: u32, param: u32) -> Result<u32, String> {
        if let Some(&t) = self.automation.by_address.get(&(node, param)) {
            return Ok(t);
        }
        let host = self.graph.node(node).map(|n| n.host.clone()).ok_or_else(|| format!("no node {node}"))?;
        let info = self.find_parameter(node, param)?;
        if info.flags & clap_sys::ext::params::CLAP_PARAM_IS_READONLY != 0 {
            return Err(format!("parameter {param} on node {node} is read-only"));
        }
        let a = &mut self.automation;
        let index = match a.targets.iter().position(Option::is_none) {
            Some(i) => i,
            None if a.targets.len() < AUTOMATION_TARGETS => {
                a.targets.push(None);
                a.targets.len() - 1
            }
            None => return Err(format!("every one of the engine's {AUTOMATION_TARGETS} automation targets is taken")),
        };
        let target = AutomationTarget {
            node,
            param,
            minimum: info.minimum,
            maximum: info.maximum,
            modulatable: info.flags & clap_sys::ext::params::CLAP_PARAM_IS_MODULATABLE != 0,
            stepped: info.flags & clap_sys::ext::params::CLAP_PARAM_IS_STEPPED != 0,
            value: self.parameter(node, param)?,
            control: self.sent_modulation(&host, param),
        };
        let t = index as u32;
        if !self.graph.set_automation_target(t, target) {
            return Err("no room for the automation target".into());
        }
        let revision = host.revision();
        let a = &mut self.automation;
        if let Some(slot) = a.targets.get_mut(index) {
            *slot = Some(Target { node, param, host: Arc::downgrade(&host), revision, base: None });
        }
        a.by_address.insert((node, param), t);
        a.registered += 1;
        Ok(t)
    }

    /// `automation.release`: the target unregistered, its offset back to the controls' own modulation; its value stays.
    pub fn automation_release(&mut self, target: u32) -> Result<(), String> {
        let t = self.take_target(target).ok_or_else(|| format!("no automation target {target}"))?;
        self.end_offset(target, &t);
        Ok(())
    }

    /// `automation.base`: the plain value a save writes for the target while records drive it.
    pub fn automation_base(&mut self, target: u32, value: f64) -> Result<(), String> {
        let (node, param) = self.automation_address(target).ok_or_else(|| format!("no automation target {target}"))?;
        if !value.is_finite() {
            return Err("a base is a finite number".into());
        }
        let info = self.find_parameter(node, param)?;
        let mut value = value.clamp(info.minimum, info.maximum);
        if info.flags & clap_sys::ext::params::CLAP_PARAM_IS_STEPPED != 0 {
            value = value.trunc();
        }
        if let Some(Some(t)) = self.automation.targets.get_mut(target as usize) {
            t.base = Some(value);
        }
        Ok(())
    }

    /// A target's node and parameter.
    pub fn automation_address(&self, target: u32) -> Option<(u32, u32)> {
        self.automation.targets.get(target as usize)?.as_ref().map(|t| (t.node, t.param))
    }
    /// A target's base, if one was given.
    pub fn automation_base_of(&self, target: u32) -> Option<f64> {
        self.automation.targets.get(target as usize)?.as_ref()?.base
    }

    /// The host's TPI area, attached (its version and order port) or not: what `session.status` tells clients.
    pub fn set_automation_attached(&mut self, attached: Option<AutomationAttached>) {
        self.automation.attached = attached;
    }

    /// `session.status`'s `automation`.
    pub fn automation_status(&self) -> AutomationStatus {
        let (invalid, full) = self.graph.automation_refused();
        AutomationStatus { version: AUTOMATION_VERSION, targets: self.automation.registered, attached: self.automation.attached.clone(), invalid, full }
    }

    /// The targets dropped after `cursor` (a client's first look: the latest, with none).
    pub fn automation_dropped_after(&self, cursor: Option<u64>) -> AutomationDrops {
        let a = &self.automation;
        let Some(cursor) = cursor else { return AutomationDrops { latest: a.sequence, lost: false, targets: Vec::new() } };
        let lost = cursor > a.sequence || a.drops.front().is_some_and(|&(s, _)| cursor + 1 < s);
        AutomationDrops { latest: a.sequence, lost, targets: a.drops.iter().filter(|&&(s, _)| s > cursor).map(|&(_, t)| t).collect() }
    }

    /// Whether records drive `node`'s `param` now: its values are theirs, not changes to publish.
    pub(super) fn automation_echo(&self, node: u32, param: u32) -> bool {
        self.automation.by_address.get(&(node, param)).is_some_and(|&t| self.graph.automation_engaged(t).0)
    }

    /// Targets whose node or parameter went dropped, each told to clients (at a commit and at each service tick).
    pub(super) fn reconcile_automation(&mut self) {
        if self.automation.registered == 0 {
            return;
        }
        let mut gone = Vec::new();
        for (i, t) in self.automation.targets.iter_mut().enumerate() {
            let Some(t) = t else { continue };
            let host = self.graph.node(t.node).map(|n| n.host.clone());
            let same = host.as_ref().is_some_and(|h| t.host.upgrade().is_some_and(|w| Arc::ptr_eq(&w, h)));
            let Some(host) = host.filter(|_| same) else {
                gone.push(i as u32);
                continue;
            };
            let revision = host.revision();
            if revision != t.revision {
                t.revision = revision;
                if !host.parameters(|ps| ps.iter().any(|p| p.id == t.param)) {
                    gone.push(i as u32);
                }
            }
        }
        for target in gone {
            if let Some(t) = self.take_target(target) {
                self.end_offset(target, &t);
                let a = &mut self.automation;
                a.sequence += 1;
                if a.drops.len() == DROPS_KEPT {
                    a.drops.pop_front();
                }
                a.drops.push_back((a.sequence, target));
            }
        }
    }

    /// Before `node` saves: each of its targets that records drive and that has a base held (its records wait) and the base
    /// set in the plugin, so its state holds the base; what `restore_bases` puts back after.
    pub(super) fn hold_bases(&mut self, node: u32) -> Vec<(u32, u32, f64)> {
        let Some(host) = self.graph.node(node).map(|n| n.host.clone()) else { return Vec::new() };
        let mut held = Vec::new();
        for (i, t) in self.automation.targets.iter().enumerate() {
            let Some(t) = t.as_ref().filter(|t| t.node == node) else { continue };
            let target = i as u32;
            let Some(base) = t.base.filter(|_| self.graph.automation_engaged(target).0) else { continue };
            self.graph.hold_automation_target(target, true);
            let value = self.graph.automation_value(target);
            if host.set_parameter(t.param, base) {
                held.push((target, t.param, value));
            } else {
                self.graph.hold_automation_target(target, false);
            }
        }
        held
    }
    /// After `hold_bases`' save: the records' values back, and their records let through again.
    pub(super) fn restore_bases(&mut self, node: u32, held: Vec<(u32, u32, f64)>) {
        let host = self.graph.node(node).map(|n| n.host.clone());
        for (target, param, value) in held {
            if let Some(h) = &host {
                let _ = h.set_parameter(param, value);
            }
            self.graph.hold_automation_target(target, false);
        }
    }

    fn take_target(&mut self, target: u32) -> Option<Target> {
        let t = self.automation.targets.get_mut(target as usize)?.take()?;
        self.graph.clear_automation_target(target);
        let a = &mut self.automation;
        a.by_address.remove(&(t.node, t.param));
        a.registered -= 1;
        while a.targets.last().is_some_and(Option::is_none) {
            a.targets.pop();
        }
        Some(t)
    }
    /// A target let go while records had its offset: the controls' own modulation alone again.
    fn end_offset(&mut self, target: u32, t: &Target) {
        let Some(host) = t.host.upgrade().filter(|h| self.graph.node(t.node).is_some_and(|n| Arc::ptr_eq(&n.host, h))) else { return };
        if !self.graph.automation_engaged(target).1 {
            return;
        }
        let control = self.sent_modulation(&host, t.param);
        let _ = self.graph.queue_modulation(t.node, t.param, control);
    }
}

impl SessionAudio {
    /// A TPI record for `target` into the next block (`process`'s, called after this for the same block): `SET` the
    /// value, `RAMP` to it over `dur_frames` (geometric with `log`, where both ends have one sign and neither is 0), `MOD`
    /// an offset in the parameter's own units ramped to over `dur_frames`, `RELEASE` the target's offset back to 0 and its
    /// ramps stopped; at `frame` of the block. Called by the host's audio callback once per record. Allocates nothing,
    /// takes no lock.
    pub fn automate(&mut self, target: u32, kind: AutomationKind, value: f64, frame: u32, dur_frames: u32, log: bool) -> AutomateResult {
        self.graph.automate(target, kind, value, frame, dur_frames, log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oscairn_clap_host::{Descriptor, Instance, Parameter, StandInPlugin};

    /// A stand-in with `count` parameters, 0..count (the last read-only), as a node.
    fn stand_in(session: &mut Session, count: u32) -> Result<u32, String> {
        let parameter = |id: u32| Parameter {
            id,
            name: Default::default(),
            module: Default::default(),
            minimum: 0.0,
            maximum: 10.0,
            default_value: 1.0,
            flags: if id + 1 == count { clap_sys::ext::params::CLAP_PARAM_IS_READONLY } else { 0 },
            widget: 0,
            priority: 0,
            range_high: u32::MAX,
            group: 0,
            role: 0,
            view: 0,
            field: 0,
            index: 0,
            algorithms: Vec::new(),
            seconds: Vec::new(),
            logarithmic: false,
        };
        let plugin = StandInPlugin {
            descriptor: Descriptor::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            note_inputs: 0,
            note_outputs: 0,
            parameters: (0..count).map(parameter).collect(),
            reason: "test stand-in".into(),
        };
        let node = session.graph.add_host(Arc::new(Host::direct(Instance::stand_in(plugin))))?;
        session.nodes.insert(node, format!("stand-in-{node}"));
        Ok(node)
    }

    #[test]
    fn targets_fill_the_table_and_no_more() -> Result<(), String> {
        let mut s = Session::new(48_000.0, 64)?;
        let node = stand_in(&mut s, AUTOMATION_TARGETS as u32 + 2)?;
        for param in 0..AUTOMATION_TARGETS as u32 {
            assert_eq!(s.automation_target(node, param)?, param);
        }
        assert_eq!(s.automation_target(node, 7)?, 7, "the same again");
        let refused = s.automation_target(node, AUTOMATION_TARGETS as u32).err().unwrap_or_default();
        assert!(refused.contains("automation targets is taken"), "{refused}");
        assert!(s.automation_target(node, AUTOMATION_TARGETS as u32 + 1).is_err_and(|e| e.contains("read-only")));
        assert!(s.automation_target(node + 1, 0).is_err_and(|e| e.contains("no node")));
        s.automation_release(9)?;
        assert_eq!(s.automation_target(node, AUTOMATION_TARGETS as u32)?, 9, "a released index is taken again");
        assert_eq!(s.automation_status().targets, AUTOMATION_TARGETS);
        Ok(())
    }

    #[test]
    fn a_base_is_within_the_range_and_targets_go_with_their_node() -> Result<(), String> {
        let mut s = Session::new(48_000.0, 64)?;
        let node = stand_in(&mut s, 3)?;
        let t = s.automation_target(node, 1)?;
        s.automation_base(t, 42.0)?;
        assert_eq!(s.automation_base_of(t), Some(10.0));
        assert!(s.automation_base(t, f64::NAN).is_err());
        assert!(s.automation_base(t + 1, 1.0).is_err());
        let first = s.automation_dropped_after(None).latest;
        s.remove(node, false)?;
        s.commit()?;
        let drops = s.automation_dropped_after(Some(first));
        assert!(drops.targets == [t] && !drops.lost);
        assert!(s.automation_address(t).is_none());
        assert!(s.automation_dropped_after(Some(drops.latest)).targets.is_empty());
        Ok(())
    }
}
