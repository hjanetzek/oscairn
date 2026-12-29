// SPDX-License-Identifier: AGPL-3.0-or-later
//! A stereo part into an output port of more than two channels plays its first pair (docs/architecture.md: node-only
//! connections keep their first-stereo-pair behavior). Before, the wire was left unconnected: four device outputs
//! (`--audio-outputs 0,1,2,3`) silenced the startup Performance. Found for RFC jack (draft), whose parts play to
//! channels of their own.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use oscairn_control::json::{parse, Value};
use oscairn_control::session::{PartInput, GRAPH_OUTPUT};
use oscairn_control::{JsonRpc, Session};
use oscairn_engine_core::graph::Port;

#[test]
fn a_stereo_part_plays_the_first_pair_of_a_wider_output() {
    let Some(synth) = std::env::var("OSCAIRN_TEST_PLUGIN").ok().filter(|p| !p.is_empty()) else {
        eprintln!("OSCAIRN_TEST_PLUGIN not set: skipped");
        return;
    };
    for channels in [4, 6] {
        let mut s = Session::with_layout(48000.0, 128, Vec::new(), vec![Port { id: 0, channels }]).unwrap();
        let node = s.add("synth", &synth, "").unwrap();
        let part = s.add_part("Synth", PartInput::default(), None).unwrap();
        s.insert_into_part(part, 0, node, Default::default()).unwrap();
        s.commit().unwrap();
        let wire = s.wires().iter().find(|w| w.from == node && w.to == GRAPH_OUTPUT).expect("the part's wire to the output");
        assert!(wire.connected, "a stereo part reaches an output of {channels} channels");
        // The routes into the output: the synth's two channels to the output's first two, nothing to the others.
        let mut rpc = JsonRpc::new();
        let reply = rpc.dispatch(&mut s, br#"{"jsonrpc":"2.0","id":1,"method":"graph.get","params":{}}"#).unwrap();
        let reply = parse(reply.as_bytes()).unwrap();
        let routes = match reply.member("result").and_then(|r| r.member("connections")) {
            Some(Value::Array(a)) => a.clone(),
            _ => panic!("no connections in {}", reply.member("result").is_some()),
        };
        let number = |v: Option<&Value>| match v {
            Some(Value::Number(n)) => n.parse::<f64>().unwrap_or(-1.0),
            _ => -1.0,
        };
        let into: Vec<(f64, f64)> = routes
            .iter()
            .filter(|r| number(r.member("to")) == f64::from(GRAPH_OUTPUT))
            .map(|r| (number(r.member("toChannel")), number(r.member("channels"))))
            .collect();
        assert_eq!(into, [(0.0, 1.0), (1.0, 1.0)], "{channels} outputs: the first pair only, a route a channel");
    }
}
