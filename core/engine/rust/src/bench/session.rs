// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-session-bench: the engine thread's cost per block for a session shaped like a heavy take on a FANTOM-07: chain
//! placement, four piano parts (the voice fixture giving up its own voices and reporting them) each through an insert, with
//! a bus placed beside the insert by the document's wire but fed by nothing (the part's send at 0; with `send0` wired at gain
//! 0), and a lead through an insert. At rest, then each piano holding NOTES keys and the lead two (keys held, not the
//! pedal), on a real-time thread paced at the period with the load guard on. Prints the engine thread's CPU time per block,
//! the block's wall time, the worker processes and the blocks lost. Absolute times compare on one machine only.
//!   oscairn-session-bench WORKER VOICE_FIXTURE.clap [NOTES] [SECONDS] [send0]

use super::measure::*;
use crate::graph::{Graph, Refused, GRAPH_INPUT, GRAPH_OUTPUT};
use crate::{placement_groups, placement_policy, set_placement_policy, Event, PlacementScope};
use std::collections::{BTreeMap, BTreeSet};

pub fn run_main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, worker, plugin, rest @ ..] = args.as_slice() else {
        return Err("usage: oscairn-session-bench WORKER VOICE_FIXTURE.clap [NOTES] [SECONDS] [send0]".into());
    };
    let notes: i16 = rest.first().map_or(Ok(60), |n| n.parse()).ok().filter(|n| (0..=98).contains(n)).ok_or("NOTES is 0 to 98 (keys 30 to 127)")?;
    let seconds: f64 = rest.get(1).map_or(Ok(10.0), |s| s.parse()).ok().filter(|s| *s > 0.0).ok_or("SECONDS is a number above 0")?;
    let send0 = rest.get(2).is_some_and(|a| a == "send0");
    let mut policy = placement_policy();
    (policy.worker, policy.chain) = (worker.clone(), true);
    set_placement_policy(policy);
    for (name, value) in [("VOICE_US", "2"), ("DECAY_S", "30"), ("EFFECT_US", "5")] {
        std::env::set_var(format!("OSCAIRN_FIXTURE_{name}"), value);
    }

    let refused = |e: Refused| e.0.to_owned();
    let (mut g, mut audio) = Graph::new(RATE, FRAMES).map_err(refused)?;
    let (mut names, mut wires) = (Vec::new(), Vec::new());
    for p in 0..4 {
        let [piano, insert, bus] = ["piano", "insert", "bus"].map(|n| format!("{n}{p}"));
        wires.extend([(piano.clone(), insert.clone()), (insert.clone(), bus.clone())]);
        names.extend([piano, insert, bus]);
    }
    names.extend(["lead".to_owned(), "leadInsert".to_owned()]);
    wires.push(("lead".into(), "leadInsert".into()));
    let groups = placement_groups(&names, &wires, "session/");
    let mut nodes = BTreeMap::new();
    for n in &names {
        let instrument = n.starts_with("piano") || n == "lead";
        if instrument {
            std::env::set_var("OSCAIRN_FIXTURE_VOICE_BUDGET", "1");
        } else {
            std::env::remove_var("OSCAIRN_FIXTURE_VOICE_BUDGET");
        }
        let _scope = PlacementScope::new(groups.get(n).cloned().unwrap_or_default());
        nodes.insert(n.clone(), g.add(plugin, if instrument { "" } else { "org.oscairn.test.costly-effect" })?);
    }
    let node = |name: String| nodes.get(&name).copied().unwrap_or(0); // 0 is no node: refused where it is used
    for p in 0..5 {
        let (instrument, priority) = if p < 4 { (format!("piano{p}"), 8) } else { ("lead".into(), 10) };
        g.connect_notes(GRAPH_INPUT, node(instrument), &[channel_zone(p, priority)]).map_err(refused)?;
    }
    for p in 0..4 {
        let [piano, insert, bus] = ["piano", "insert", "bus"].map(|n| node(format!("{n}{p}")));
        connect(&mut g, piano, insert, 1.0)?;
        connect(&mut g, insert, GRAPH_OUTPUT, 1.0)?;
        connect(&mut g, bus, GRAPH_OUTPUT, 1.0)?;
        if send0 {
            connect(&mut g, insert, bus, 0.0)?;
        }
    }
    connect(&mut g, node("lead".into()), node("leadInsert".into()), 1.0)?;
    connect(&mut g, node("leadInsert".into()), GRAPH_OUTPUT, 1.0)?;
    g.commit(false).map_err(refused)?;
    g.set_voice_budget(-1.0);
    let lanes: BTreeSet<_> = nodes.values().filter_map(|&n| g.node(n)).map(|n| n.host.lane()).collect();
    let grouped = nodes.values().filter(|&&n| g.grouped(n)).count();

    let blocks = (seconds * RATE / f64::from(FRAMES)) as u32;
    let run = || {
        make_realtime(period(RATE, FRAMES));
        let mut out = [vec![0.0; FRAMES as usize], vec![0.0; FRAMES as usize]];
        let mut pace = Pace::new(period(RATE, FRAMES));
        let mut play = |events: &[Event]| {
            let times = block(&mut audio, &[], &mut out, events);
            pace.wait();
            times
        };
        for _ in 0..800 {
            play(&[]); // the workers started, past the hold
        }
        let rest: (Vec<f64>, Vec<f64>) = (0..blocks).map(|_| play(&[])).unzip();
        for k in 0..notes {
            let mut e: Vec<Event> = (0..4).map(|p| Event::note(true, 30 + k, 0.8, 0, p, 0)).collect();
            if k < 2 {
                e.push(Event::note(true, 80 + k, 0.8, 0, 4, 0));
            }
            play(&e);
        }
        for _ in 0..200 {
            play(&[]);
        }
        (rest, (0..blocks).map(|_| play(&[])).unzip::<f64, f64, Vec<_>, Vec<_>>())
    };
    let (rest, held) = std::thread::scope(|s| s.spawn(run).join()).map_err(|_| "the audio thread panicked")?;
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let ((rest_wall, rest_cpu), (held_wall, held_cpu)) = ((sorted(rest.0), sorted(rest.1)), (sorted(held.0), sorted(held.1)));
    let costs: Vec<_> = nodes.values().filter_map(|&n| g.note_cost(n)).collect();
    let sounding: u32 = nodes.values().map(|&n| g.sounding(n)).sum();
    let given_up: u64 = costs.iter().map(|c| c.stolen + c.stolen_for_device + c.hard_chokes + c.stolen_for_loss + c.stolen_for_deadline).sum();
    println!(
        "{} processes, {} lanes, {grouped} nodes in a group's round trip; engine thread CPU us/block mean (p50): rest {:.1} ({:.1}), {notes} notes x4 + lead {:.1} ({:.1}); \
         block wall p50/p99 us: rest {:.0}/{:.0}, held {:.0}/{:.0}; notes held at the end {}, given up {given_up}, blocks missed {}",
        plugin_processes().len(),
        lanes.len(),
        mean(&rest_cpu),
        percentile(&rest_cpu, 0.5),
        mean(&held_cpu),
        percentile(&held_cpu, 0.5),
        percentile(&rest_wall, 0.5),
        percentile(&rest_wall, 0.99),
        percentile(&held_wall, 0.5),
        percentile(&held_wall, 0.99),
        sounding,
        missed(&g, nodes.values().copied())
    );
    if notes > 0 && sounding == 0 {
        return Err("no note is held at the end".into());
    }
    Ok(())
}
