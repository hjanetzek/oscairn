// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-group-bench, RFC 0045's plugin groups: a block's time in the engine by placement policy (compute.workers: plugin,
//! chain, pool N), each plugin loaded under the group a Session would give it (placement_groups). Shapes: 22, an effect in
//! the instrument's place fed by the input into five parts of three inserts, five sends every part feeds and a master; two,
//! two instruments each through two inserts sharing a bus of two effects. Every effect is the fixture's, asleep on silent
//! input (KICK_FIXTURE_EFFECT_SLEEP; KICK_FIXTURE_WORK_US gives each block work). Prints the block's p50 and p99 at rest
//! and with every chain fed, the first block after a second of silence, the worker processes and their resident memory
//! together. Absolute times compare on one machine only.
//!   oscairn-group-bench WORKER FIXTURE.clap plugin|chain|poolN 22|two [SECONDS]

use super::measure::*;
use crate::graph::{Connection, Graph, Port, Refused, GRAPH_INPUT, GRAPH_OUTPUT};
use crate::{placement_groups, placement_policy, set_placement_policy, Event, PlacementScope};
use std::collections::{BTreeMap, BTreeSet};

/// A shape's nodes, its audio wires and which nodes are instruments.
type Shape = (Vec<String>, Vec<(String, String)>, &'static [&'static str]);
fn shape(name: &str) -> Option<Shape> {
    let wire = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    match name {
        "22" => {
            let (mut names, mut audio) = (vec!["inst".to_owned()], Vec::new());
            for p in 0..5 {
                for k in 0..3 {
                    let n = format!("p{p}-{k}");
                    audio.push((if k > 0 { format!("p{p}-{}", k - 1) } else { "inst".into() }, n.clone()));
                    names.push(n);
                }
            }
            for s in 0..5 {
                names.push(format!("s{s}"));
                audio.extend((0..5).map(|p| (format!("p{p}-2"), format!("s{s}"))));
            }
            names.push("master".into());
            audio.extend((0..5).map(|p| (format!("p{p}-2"), "master".into())));
            audio.extend((0..5).map(|s| (format!("s{s}"), "master".into())));
            Some((names, audio, &[]))
        }
        "two" => {
            let names = ["i1", "a1", "b1", "i2", "a2", "b2", "bus1", "bus2", "master"].map(str::to_owned).to_vec();
            let audio = [
                ("i1", "a1"), ("a1", "b1"), ("i2", "a2"), ("a2", "b2"), ("b1", "bus1"),
                ("b2", "bus1"), ("bus1", "bus2"), ("b1", "master"), ("b2", "master"), ("bus2", "master"),
            ];
            Some((names, audio.map(|(a, b)| wire(a, b)).to_vec(), &["i1", "i2"]))
        }
        _ => None,
    }
}

pub fn run_main() -> Result<(), String> {
    const USAGE: &str = "usage: oscairn-group-bench WORKER FIXTURE.clap plugin|chain|poolN 22|two [SECONDS]";
    let args: Vec<String> = std::env::args().collect();
    let [_, worker, plugin, policy_name, shape_name, rest @ ..] = args.as_slice() else { return Err(USAGE.into()) };
    let seconds: f64 = rest.first().map_or(Ok(5.0), |s| s.parse()).ok().filter(|s| *s > 0.0).ok_or("SECONDS is a number above 0")?;
    let hosts = match policy_name.strip_prefix("pool") {
        Some(n) => n.parse::<u32>().ok().filter(|&n| n > 0).ok_or(USAGE)?,
        None if policy_name == "plugin" || policy_name == "chain" => 0,
        None => return Err(USAGE.into()),
    };
    let (names, wires, instruments) = shape(shape_name).ok_or(USAGE)?;
    if std::env::var_os("KICK_FIXTURE_EFFECT_SLEEP").is_none() {
        std::env::set_var("KICK_FIXTURE_EFFECT_SLEEP", "1");
    }
    let mut policy = placement_policy();
    (policy.worker, policy.chain, policy.hosts) = (worker.clone(), policy_name == "chain", hosts);
    set_placement_policy(policy);

    let refused = |e: Refused| e.0.to_owned();
    let stereo = || vec![Port { id: 0, channels: 2 }];
    let (mut g, mut audio) = Graph::with_layout(RATE, FRAMES, stereo(), stereo()).map_err(refused)?;
    let groups = placement_groups(&names, &wires, "bench/");
    let mut nodes = BTreeMap::new();
    for n in &names {
        let _scope = PlacementScope::new(groups.get(n).cloned().unwrap_or_default());
        let instrument = instruments.contains(&n.as_str());
        let id = g.add(plugin, if instrument { "org.kick.test.midi" } else { "org.kick.test.effect" })?;
        nodes.insert(n.as_str(), id);
        if instrument {
            g.connect_notes(GRAPH_INPUT, id, &[]).map_err(refused)?;
        }
    }
    let node = |name: &str| nodes.get(name).copied().unwrap_or(0); // 0 is no node: refused where it is used
    let mut route = |from: u32, to: u32, gain: f64| {
        g.connect_audio(&Connection { from: (from, 0, 0), to: (to, 0, 0), channels: 2, gain, live: [0; 4] }).map_err(refused)
    };
    if shape_name == "22" {
        route(GRAPH_INPUT, node("inst"), 1.0)?;
    }
    for (a, b) in &wires {
        route(node(a), node(b), if a.starts_with('p') && b.starts_with('s') { 0.2 } else { 1.0 })?;
    }
    route(node("master"), GRAPH_OUTPUT, 1.0)?;
    g.commit(false).map_err(refused)?;
    let lanes: BTreeSet<_> = nodes.values().filter_map(|&n| g.node(n)).map(|n| n.host.lane()).collect();
    let grouped = nodes.values().filter(|&&n| g.grouped(n)).count();

    let realtime = make_realtime(period(RATE, FRAMES));
    let mut out = [vec![0.0; FRAMES as usize], vec![0.0; FRAMES as usize]];
    let (silence, tone) = ([0.0f32; FRAMES as usize], [0.1f32; FRAMES as usize]);
    let mut held = false;
    let mut pace = Pace::new(period(RATE, FRAMES));
    let mut paced = |sound: bool| {
        pace.wait();
        let input = if sound { tone.as_ptr() } else { silence.as_ptr() };
        let note = (!instruments.is_empty() && sound != held).then(|| Event::note(sound, 60, 0.8, 0, 0, 0));
        held = sound;
        block(&mut audio, &[input, input], &mut out, note.as_slice()).0
    };
    for _ in 0..800 {
        paced(false); // the workers started, past the hold
    }
    let blocks = (seconds * RATE / f64::from(FRAMES)) as u32;
    let rest = sorted((0..blocks).map(|_| paced(false)).collect());
    let fed = sorted((0..blocks).map(|_| paced(true)).collect());
    let mut first = Vec::new();
    for _ in 0..12 {
        for _ in 0..375 {
            paced(false); // a second of silence
        }
        first.push(paced(true));
        for _ in 0..20 {
            paced(true);
        }
    }
    let first = sorted(first);
    let processes = plugin_processes();
    let resident: u64 = processes.iter().map(|&pid| resident_bytes(pid)).sum();
    println!(
        "{shape_name} {policy_name}: {} processes ({} lanes), {grouped} of {} in their sources' round trip, {:.1} MiB resident; block us at rest p50 {:.0} p99 {:.0}, \
         fed p50 {:.0} p99 {:.0}; first after silence p50 {:.0} max {:.0}; missed {}{}",
        processes.len(),
        lanes.len(),
        nodes.len(),
        resident as f64 / f64::from(1 << 20),
        percentile(&rest, 0.5),
        percentile(&rest, 0.99),
        percentile(&fed, 0.5),
        percentile(&fed, 0.99),
        percentile(&first, 0.5),
        percentile(&first, 1.0),
        missed(&g, nodes.values().copied()),
        if realtime { "" } else { " (not real-time)" }
    );
    Ok(())
}
