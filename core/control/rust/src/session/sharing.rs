// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0021 slice 3 and RFC 0045: shared instrument instances and the `OSCAIRN_SHARING` policy.

use super::{Session, WireKind};
use oscairn_engine_core::context::SoundContext as SharedSoundContext;
use oscairn_engine_core::graph::Host;
use oscairn_engine_core::pool::SoundParameter;
use std::path::Path;
use std::sync::Arc;

const AUDIO_PORT_IS_MAIN: u32 = 1; // sound_context.cpp:62

fn descriptor(host: &Host) -> (String, String, String) {
    host.descriptor(|d| {
        (
            d.path.to_string_lossy().into_owned(),
            d.id.to_string_lossy().into_owned(),
            d.name.to_string_lossy().into_owned(),
        )
    })
}

fn same_path(a: &str, b: &str) -> bool {
    a == b || match (std::fs::canonicalize(Path::new(a)), std::fs::canonicalize(Path::new(b))) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

impl Session {
    /// Session::addInstance, without the automatic sharing in Session::add.
    pub(super) fn add_instance(&mut self, name: &str, path: &str, plugin_id: &str) -> Result<u32, String> {
        if !name.is_empty() && self.nodes.values().any(|n| n == name) {
            return Err(format!("duplicate node name: {name}"));
        }
        let id = self.graph.add(path, plugin_id)?;
        self.nodes.insert(id, name.to_owned());
        self.observe(id);
        self.staged = true;
        Ok(id)
    }

    fn observe(&mut self, id: u32) {
        if let Some(node) = self.graph.node(id) {
            let values: Vec<_> = node
                .host
                .parameters(|ps| ps.iter().map(|p| ((id, p.id), node.host.parameter_value(p.id))).collect());
            self.observed.extend(values);
        }
    }

    /// Session::sharingSource: an existing instance of the same plugin with room, when sharing is biased on.
    pub(super) fn sharing_source(&self, path: &str, plugin_id: &str) -> Option<u32> {
        if !Self::shares_parts() {
            return None;
        }
        for (&node, _) in &self.nodes {
            let host = &self.graph.node(node)?.host;
            let (other, id, _) = descriptor(host);
            if (!plugin_id.is_empty() && id != plugin_id) || !same_path(&other, path) {
                continue;
            }
            if let Some(context) = host.context() {
                if context.engine.room() != 0 {
                    return Some(node);
                }
            } else {
                if self.off_main(node, host) {
                    continue;
                }
                if SharedSoundContext::lead(host).is_some_and(|engine| engine.room() != 0) {
                    return Some(node);
                }
            }
        }
        None
    }

    fn off_main(&self, node: u32, host: &Host) -> bool {
        let main = host.ports(false, |ps| ps.iter().filter(|p| p.flags & AUDIO_PORT_IS_MAIN != 0).map(|p| p.id).collect::<Vec<_>>());
        self.wires
            .iter()
            .any(|w| w.kind == WireKind::Audio && w.from == node && !main.contains(&w.from_port))
    }

    /// Session::lead: make a plain node the first context of its engine, preserving its main output and wires.
    fn lead(&mut self, node: u32) -> Result<Option<Arc<SharedSoundContext>>, String> {
        let Some(host) = self.graph.node(node).map(|n| n.host.clone()) else { return Ok(None) };
        if let Some(context) = host.context() {
            return Ok(Some(context.clone()));
        }
        if self.off_main(node, &host) {
            return Ok(None);
        }
        let Some(engine) = SharedSoundContext::lead(&host) else { return Ok(None) };
        let context = SharedSoundContext::new(engine, 0, 0, None, false)?;
        self.graph.share(node, Arc::new(Host::Context(context)))?;
        self.staged = true; // session.cpp:112
        Ok(self.graph.node(node).and_then(|n| n.host.context()))
    }

    fn first(&mut self, node: u32) -> Result<(), String> {
        if self.lead(node)?.is_some() {
            return Ok(());
        }
        let name = self.graph.node(node).map(|n| descriptor(&n.host).2).unwrap_or_default();
        Err(format!(
            "{name} cannot share its instance: it needs native sound contexts, an output bus parameter, sounds saved on their own and one sound on every channel"
        ))
    }

    /// Session::shareInstrument, including another engine's spill when the source has no room.
    pub(crate) fn share_instrument(&mut self, name: &str, source: u32) -> Result<u32, String> {
        if !name.is_empty() && self.nodes.values().any(|n| n == name) {
            return Err(format!("duplicate node name: {name}"));
        }
        if self.graph.node(source).is_none() {
            return Err(format!("no node {source}"));
        }
        self.first(source)?;
        let (plugin_path, plugin_id, plugin_name) = self.graph.node(source).map(|n| descriptor(&n.host)).unwrap_or_default();
        let mut engine = self.graph.node(source).and_then(|n| n.host.context()).map(|c| c.engine.clone());
        if engine.as_ref().is_none_or(|e| e.room() == 0) {
            engine = self.nodes.keys().find_map(|&node| {
                if self.performance.leaving.contains(&node) {
                    return None;
                }
                let host = &self.graph.node(node)?.host;
                let context = host.context()?;
                let (id, path, _) = descriptor(host);
                (id == plugin_id && path == plugin_path && context.engine.room() != 0).then(|| context.engine.clone())
            });
        }
        let Some(engine) = engine else {
            let id = self.add_instance(name, &plugin_path, &plugin_id)?;
            self.first(id)?;
            return Ok(id);
        };
        let channel = engine.free_channel().ok_or_else(|| "the shared engine's channel or output bus is taken or missing".to_owned())?;
        let bus = engine.free_bus().ok_or_else(|| "the shared engine's channel or output bus is taken or missing".to_owned())?;
        let patch = [SoundParameter { id: engine.bus_parameter, value: f64::from(bus) }];
        let sound = engine
            .host
            .prepare_sound(if name.is_empty() { &plugin_name } else { name }, &patch, "", "", "", "", "")
            .map_err(|f| f.message)?;
        let context = match SharedSoundContext::new(engine.clone(), channel, bus, Some(sound), false) {
            Ok(context) => context,
            Err(error) => {
                let _ = engine.host.discard_sound(sound, false); // session.cpp:197
                return Err(error);
            }
        };
        let id = self.graph.add_host(Arc::new(Host::Context(context)))?;
        self.nodes.insert(id, name.to_owned());
        self.observe(id);
        self.staged = true;
        Ok(id)
    }

    fn effect_source(&self, node: u32) -> u32 {
        let Some(context) = self.graph.node(node).and_then(|n| n.host.context()) else { return node };
        self.graph
            .nodes()
            .find(|(id, n)| {
                !self.performance.leaving.contains(id)
                    && n.host.context().is_some_and(|c| Arc::ptr_eq(&c.engine.group, &context.engine.group))
            })
            .map_or(node, |(id, _)| id)
    }

    /// The `shared` object in graph.get: the lead node, MIDI channel and output bus.
    pub(crate) fn shared_info(&self, node: u32) -> Option<(u32, u16, u32)> {
        let context = self.graph.node(node)?.host.context()?;
        Some((self.effect_source(node), context.channel, context.bus))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;


    #[test]
    fn failed_share_discards_its_prepared_sound() -> Result<(), String> {
        let Ok(path) = std::env::var("OSCAIRN_TEST_PLUGIN") else {
            eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
            return Ok(());
        };
        let mut session = Session::new(48000.0, 256)?;
        let source = session.add_instance("source", &path, "")?;
        let host = session.graph.node(source).ok_or("source node")?.host.clone();
        let sound = host.prepare_sound("fill", &[], "", "", "", "", "").map_err(|f| f.message)?;
        let mut refused = false;
        for _ in 0..1024 {
            if !host.select_sound(sound, -1).map_err(|f| f.message)? {
                refused = true;
                break;
            }
        }
        assert!(refused, "the plugin's selection queue was filled");
        let before = host.sound_contexts().len();
        assert!(session.share_instrument("shared", source).is_err(), "selection is full");
        assert_eq!(host.sound_contexts().len(), before, "the prepared sound was discarded");
        Ok(())
    }

    #[test]
    fn lead_marks_the_graph_staged_before_a_later_failure() -> Result<(), String> {
        let Ok(path) = std::env::var("OSCAIRN_TEST_PLUGIN") else {
            eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
            return Ok(());
        };
        let mut session = Session::new(48000.0, 256)?;
        let source = session.add_instance("source", &path, "")?;
        session.commit()?;
        assert!(!session.staged());
        // more.rs:297 rejects a sound name longer than 63 bytes, after lead has changed the graph.
        let name = "x".repeat(64);
        assert!(session.share_instrument(&name, source).is_err(), "the long sound name is refused");
        assert!(session.graph.node(source).and_then(|n| n.host.context()).is_some(), "lead ran");
        assert!(session.staged(), "the lead graph change remains staged");
        Ok(())
    }
}
