// SPDX-License-Identifier: AGPL-3.0-or-later
//! local_socket.cpp's --sounds, --instances and --parts on the Rust server: a client over the local socket, while the audio
//! renders, prepares and selects Sounds (of a plugin with contexts and of one without), and builds, mixes, plays and undoes
//! parts, wires, scenes and controls, each edit read back. What the C++ client (RemoteControl) keeps for itself stays with
//! the C++ test.
mod common;
use common::*;
use oscairn_control::json::{self, quote, Value};
use oscairn_control::session::{GRAPH_INPUT, GRAPH_OUTPUT};
use oscairn_control::{local_transport, LocalClient, LocalServer};
use std::time::{Duration, Instant};

const BLOCK: usize = 64;

struct Remote(LocalClient);
impl Remote {
    fn reply(&mut self, method: &str, params: &str) -> Res<String> {
        self.0.call(method, params, Duration::from_secs(20)).map_err(|e| format!("{method}: {e}"))
    }
    fn call(&mut self, method: &str, params: &str) -> Res<Value> {
        let reply = self.reply(method, params)?;
        result(method, &reply)
    }
    /// The number a request answers with: the id of what it made.
    fn made(&mut self, method: &str, params: &str, what: &str) -> Res<u32> {
        number(&self.call(method, params)?, what).map(|n| n as u32)
    }
    fn refuses(&mut self, method: &str, params: &str, code: &str) -> Res {
        let reply = self.reply(method, params)?;
        assert!(reply.contains(&format!(r#""code":{code}"#)), "{method} {params} is refused with {code}: {reply}");
        Ok(())
    }
    /// What `method` reads has `path` as `wanted` (JSON).
    fn reads(&mut self, method: &str, path: &str, wanted: &str) -> Res {
        let all = self.call(method, "{}")?;
        assert_eq!(at(&all, path)?, &parse(wanted)?, "{method}: {path}");
        Ok(())
    }
    /// The same within 10 s: what audio blocks or a glide bring.
    fn comes(&mut self, method: &str, params: &str, path: &str, wanted: &str) -> Res {
        let (end, wanted) = (Instant::now() + Duration::from_secs(10), parse(wanted)?);
        loop {
            let all = self.call(method, params)?;
            if at(&all, path).is_ok_and(|v| *v == wanted) {
                return Ok(());
            }
            assert!(Instant::now() < end, "{method}: {path} comes to {wanted:?}: {all:?}");
        }
    }
    /// The graph's user and part wires.
    fn owned(&mut self) -> Res<(usize, usize)> {
        let graph = self.call("graph.get", "{}")?;
        let count = |owner: &str| list(&graph, "wires").map(|w| w.iter().filter(|w| text(w, "owner") == owner).count());
        Ok((count("user")?, count("part")?))
    }
    fn wire(&mut self, which: impl Fn(&Value) -> bool) -> Res<Value> {
        let graph = self.call("graph.get", "{}")?;
        list(&graph, "wires")?.iter().find(|w| which(w)).cloned().ok_or_else(|| format!("no such wire: {:?}", graph.member("wires")))
    }
    /// The Sound `context` of the node, once `channels` play it.
    fn selected(&mut self, node: u32, context: u32, channels: &str) -> Res<Value> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let sounds = self.call("sounds.get", &format!(r#"{{"node":{node}}}"#))?;
            let found = list(&sounds, "contexts")?.iter().find(|c| is(c, "id", &context.to_string()) && is(c, "selectedChannels", channels));
            if let Some(c) = found {
                return Ok(c.clone());
            }
            assert!(Instant::now() < end, "Sound {context} plays channels {channels}: {sounds:?}");
        }
    }
    /// sounds.discard, once the audio has left the Sound.
    fn discarded(&mut self, params: &str) -> Res {
        let end = Instant::now() + Duration::from_secs(10);
        while self.reply("sounds.discard", params)?.contains("error") {
            assert!(Instant::now() < end, "a Sound left is discarded");
        }
        Ok(())
    }
}
fn parse(text: &str) -> Res<Value> {
    json::parse(text.as_bytes()).ok_or_else(|| format!("not JSON: {text}"))
}
/// `parts.0.level` of a reply.
fn at<'a>(v: &'a Value, path: &str) -> Res<&'a Value> {
    path.split('.').try_fold(v, |v, step| match v {
        Value::Array(all) => step.parse().ok().and_then(|n: usize| all.get(n)),
        _ => v.member(step),
    }).ok_or_else(|| format!("no {path} in {v:?}"))
}
fn list<'a>(v: &'a Value, name: &str) -> Res<&'a [Value]> {
    match v.member(name) {
        Some(Value::Array(all)) => Ok(all),
        _ => Err(format!("no list {name} in {v:?}")),
    }
}
fn text<'a>(v: &'a Value, name: &str) -> &'a str {
    if let Some(Value::String(s)) = v.member(name) { s } else { "" }
}
fn is(v: &Value, name: &str, wanted: &str) -> bool {
    v.member(name).is_some_and(|v| parse(wanted).is_ok_and(|w| *v == w))
}

/// `act` on a thread of its own with clients of the Session's server, as the audio renders here.
fn remotely<const N: usize>(s: &mut Rig, act: impl FnOnce([Remote; N]) -> Res + Send) -> Res {
    let mut server = LocalServer::new();
    let mut clients = Vec::new();
    for _ in 0..N {
        let (server_end, client_end) = local_transport::socket_pair().map_err(|e| e.to_string())?;
        assert!(server.adopt(server_end));
        let mut client = LocalClient::new();
        client.adopt(client_end).map_err(|e| e.to_string())?;
        clients.push(Remote(client));
    }
    let clients: [Remote; N] = clients.try_into().map_err(|_| "clients")?;
    let began = Instant::now();
    std::thread::scope(|scope| {
        let acting = scope.spawn(|| act(clients));
        let mut ticked = Ok(());
        while !acting.is_finished() {
            server.poll(&mut s.s, began.elapsed().as_nanos() as u64);
            ticked = ticked.and(block(s, BLOCK).map(|_| ()));
            std::thread::yield_now();
        }
        match acting.join() {
            Ok(done) => done.and(ticked),
            Err(panic) => std::panic::resume_unwind(panic), // its assertion, already printed
        }
    })
}
fn playing(plugin: &str, id: &str) -> Res<(Rig, u32)> {
    let mut s = session(BLOCK)?;
    let synth = s.add("synth", plugin, id)?;
    s.connect_notes(GRAPH_INPUT, synth)?;
    s.connect_audio(synth, GRAPH_OUTPUT)?;
    s.commit()?;
    Ok((s, synth))
}

/// soundClient: a plugin with contexts of its own, in the engine, with a worker each and in plugin hosts.
#[test]
fn sounds_of_a_plugin_with_contexts() -> Res {
    let Some([plugin]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("remote-sounds")?;
    let [plugin] = bundle(&home, [plugin])?;
    std::env::set_var("OSCAIRN_WORKER_BUDGET_US", "50000"); // as the C++ test's workers and hosts runs
    for (mode, worker, hosts) in placements() {
        place(&worker, hosts);
        let (mut s, node) = playing(&plugin, "")?;
        remotely(&mut s, |[mut r]| {
            assert!(is(&r.call("sounds.get", &format!(r#"{{"node":{node}}}"#))?, "capacity", "8"), "the plugin's own capacity");
            let id = r.made("sounds.prepare", &format!(r#"{{"node":{node},"name":"Remote dark","parameters":[{{"id":1,"value":0.1}},{{"id":2,"value":0.3}}]}}"#), "context")?;
            r.call("sounds.select", &format!(r#"{{"node":{node},"context":{id},"channel":2}}"#))?;
            assert_eq!(text(&r.selected(node, id, "4")?, "name"), "Remote dark");
            let discard = format!(r#"{{"node":{node},"context":{id}}}"#);
            r.refuses("sounds.discard", &discard, "-32005")?;
            r.call("sounds.select", &format!(r#"{{"node":{node},"context":0,"channel":2}}"#))?;
            r.discarded(&discard)?;
            let defaults = r.made("sounds.prepare", &format!(r#"{{"node":{node},"name":"Defaults","parameters":[]}}"#), "context")?;
            r.discarded(&format!(r#"{{"node":{node},"context":{defaults}}}"#))?;

            let folder = quote(&home.path(&format!("saved-{mode}")));
            r.call("performance.save", &format!(r#"{{"directory":{folder}}}"#))?;
            r.call("performance.load", &format!(r#"{{"directory":{folder}}}"#))?;
            let graph = r.call("graph.get", "{}")?;
            assert!(list(&graph, "nodes")?.len() == 1 && !is(at(&graph, "nodes.0")?, "id", &node.to_string()), "the old node's id went with it: {graph:?}");
            let restored = r.call("sounds.get", r#"{"node":"synth"}"#)?;
            assert_eq!(list(&restored, "contexts")?.len(), 1, "the Performance opened has its one Sound");
            Ok(())
        })
        .map_err(|e| format!("{mode}: {e}"))?;
    }
    Ok(())
}

/// instanceClient: a plugin without contexts plays a prepared Sound as an instance of its own.
#[test]
fn a_prepared_instance_of_a_plugin_without_contexts() -> Res {
    let Some([plugin]) = fixtures(["OSCAIRN_TEST_FIXTURE_V1"]) else { return Ok(()) };
    const SYNTH: &str = "org.kick.test.synth";
    const GAIN: u32 = 7;
    let home = Home::new("remote-instances")?;
    place("", 0);
    let state = home.path("sound");
    let mut own = session(BLOCK)?; // a Session of the test's own, to write the state and read the export
    let kept = own.add("own", &plugin, SYNTH)?;
    own.commit()?;
    own.set_parameter(kept, GAIN, 0.25)?;
    blocks(&mut own, BLOCK, 2)?;
    own.save_state(kept, &state).map_err(|f| f.message)?;
    let (mut s, node) = playing(&plugin, SYNTH)?;
    let exported = home.path("exported");
    remotely(&mut s, |[mut r]| {
        let this = format!(r#"{{"node":{node}}}"#);
        assert_eq!(text(&r.call("sounds.get", &this)?, "mode"), "instances");
        let id = r.made("sounds.prepare", &format!(r#"{{"node":{node},"name":"Saved","state":{}}}"#, quote(&state)), "context")?;
        r.call("sounds.select", &format!(r#"{{"node":{node},"context":{id}}}"#))?;
        r.selected(node, id, "65535")?;
        assert!(is(&r.call("state.info", &this)?, "supported", "true"), "it can save its state");
        let presets = r.call("presets.list", &this)?;
        let [preset] = list(&presets, "presets")? else { return Err(format!("the synth's one preset, not the others': {presets:?}")) };
        assert!(text(preset, "name") == "Synth only" && text(preset, "uri").starts_with("clap-preset:"), "{preset:?}");
        assert!(list(&r.call("properties.list", &this)?, "properties")?.is_empty());

        // An export holds an edit the audio has not yet given the plugin, and never writes over a state.
        r.call("params.set", &format!(r#"{{"values":[{{"node":{node},"param":{GAIN},"value":0.75}}]}}"#))?;
        let save = format!(r#"{{"node":{node},"directory":{}}}"#, quote(&exported));
        r.call("state.save", &save)?;
        r.refuses("state.save", &save, "-32005")?;
        r.call("sounds.select", &format!(r#"{{"node":{node},"context":0}}"#))?;
        r.discarded(&format!(r#"{{"node":{node},"context":{id},"cutTail":true}}"#))
    })?;
    let raw = own.graph().node(kept).map(|n| n.host.clone()).ok_or("no plugin")?;
    raw.load_state(&exported).map_err(|f| f.message)?;
    assert_eq!(raw.parameter_value(GAIN), 0.75, "the selected instance's state, with the edit");
    Ok(())
}

const DEVICES: &str = r#"[{"kind":"builtIn","port":0,"pattern":"","match":"contains"},{"kind":"usbNamed","port":0,"pattern":"^Key\\w+","match":"regex"},{"kind":"port","port":5,"pattern":"","match":"contains"}]"#;

/// partsClient: RFC 0011's parts, wires, scenes and controls.
#[test]
fn parts_and_wires_by_a_client() -> Res {
    let Some([plugin, delay]) = fixtures(["OSCAIRN_TEST_PLUGIN", "OSCAIRN_TEST_EFFECT"]) else { return Ok(()) };
    let _home = Home::new("remote-parts")?;
    place("", 0);
    let (mut s, synth) = playing(&plugin, "")?;
    let fx = s.add("fx", &delay, "")?;
    s.commit()?;
    remotely(&mut s, |[mut r, mut other]| {
        const GRAPH: &str = "graph.get";
        assert_eq!(r.owned()?, (2, 0), "the connections made are user wires");
        let part = r.made("parts.add", r#"{"name":"Keys"}"#, "part")?;
        for (index, node) in [(0, synth), (1, fx)] {
            r.call("parts.insert", &format!(r#"{{"part":{part},"index":{index},"node":{node}}}"#))?;
        }
        r.reads(GRAPH, "parts.0.name", r#""Keys""#)?;
        r.reads(GRAPH, "parts.0.chain", &format!("[{synth},{fx}]"))?;
        assert_eq!(r.owned()?, (2, 3), "the part's three wires, and the user's kept");

        // A wire of the user's with its channels and Mix.
        let graph = r.call(GRAPH, "{}")?;
        let port = |id: u32, side: &str| -> Res<f64> {
            let node = list(&graph, "nodes")?.iter().find(|n| is(n, "id", &id.to_string())).ok_or("no such node")?;
            number(at(node, &format!("{side}.0"))?, "id")
        };
        let wire = r.made("wires.connect", &format!(r#"{{"kind":"audio","from":{synth},"to":{fx},"fromPort":{},"toPort":{},"channels":[[0,1]]}}"#, port(synth, "audioOutputs")?, port(fx, "audioInputs")?), "wire")?;
        r.call("wires.mix", &format!(r#"{{"wire":{wire},"level":0.5,"pan":0.25,"mute":true,"solo":false}}"#))?;
        let read = r.wire(|w| is(w, "id", &wire.to_string()))?;
        for (name, wanted) in [("owner", r#""user""#), ("channels", "[[0,1]]"), ("level", "0.5"), ("pan", "0.25"), ("mute", "true"), ("solo", "false"), ("connected", "true")] {
            assert!(is(&read, name, wanted), "the wire's {name} is {wanted}: {read:?}");
        }

        // A bus, a send and an output through it; a control on the send.
        let room = r.made("parts.add", r#"{"name":"Room","input":{"kind":"bus"}}"#, "part")?;
        r.call("parts.send", &format!(r#"{{"part":{part},"bus":{room},"level":0.25}}"#))?;
        r.call("parts.output", &format!(r#"{{"part":{part},"bus":{room}}}"#))?;
        r.reads(GRAPH, "parts.0.bus", &room.to_string())?;
        r.reads(GRAPH, "parts.0.sends", &format!(r#"[{{"bus":{room},"level":0.25}}]"#))?;
        r.reads(GRAPH, "parts.1.input.kind", r#""bus""#)?;
        let verb = r.made("controls.add", r#"{"name":"Verb"}"#, "control")?;
        r.call("controls.targets", &format!(r#"{{"control":{verb},"targets":[{{"kind":"sendLevel","part":{part},"bus":{room}}}]}}"#))?;
        r.call("controls.set", &format!(r#"{{"control":{verb},"value":0.75}}"#))?;
        r.reads(GRAPH, "parts.0.sends.0.level", "0.75")?;
        r.call("controls.remove", &format!(r#"{{"control":{verb}}}"#))?;
        r.call("parts.send", &format!(r#"{{"part":{part},"bus":{room}}}"#))?;
        r.call("parts.output", &format!(r#"{{"part":{part},"bus":0}}"#))?;
        r.call("parts.remove", &format!(r#"{{"part":{room}}}"#))?;

        // Scenes; a control on the part's level, along its curve.
        let level = |level: f64, mute: bool| format!(r#"{{"part":{part},"level":{level},"mute":{mute}}}"#);
        let verse = r.made("scenes.add", r#"{"name":"Verse"}"#, "scene")?;
        r.call("parts.level", &level(0.5, true))?;
        let chorus = r.made("scenes.add", r#"{"name":"Chorus"}"#, "scene")?;
        r.call("scenes.select", &format!(r#"{{"scene":{verse}}}"#))?;
        r.reads(GRAPH, "scene", &verse.to_string())?;
        r.comes(GRAPH, "{}", "parts.0.level", "1")?;
        r.comes(GRAPH, "{}", "parts.0.mute", "false")?;
        for scene in [chorus, verse] {
            r.call("scenes.remove", &format!(r#"{{"scene":{scene}}}"#))?;
        }
        let knob = r.made("controls.add", r#"{"name":"Super"}"#, "control")?;
        r.call("controls.targets", &format!(r#"{{"control":{knob},"targets":[{{"kind":"partLevel","part":{part},"start":1,"end":0,"curve":"s-curve"}}]}}"#))?;
        r.call("controls.set", &format!(r#"{{"control":{knob},"value":0.25}}"#))?;
        let graph = r.call(GRAPH, "{}")?;
        assert_eq!(at(&graph, "controls.0.targets.0.curve")?, &parse(r#""s-curve""#)?);
        let faded = number(at(&graph, "parts.0")?, "level")?;
        assert!((faded - (1.0 - 0.25 * 0.25 * (3.0 - 2.0 * 0.25))).abs() < 1e-9, "the control's curve: {faded}");
        r.call("controls.remove", &format!(r#"{{"control":{knob}}}"#))?;

        // The part's input: zones, which a scene keeps, devices, limits and what it receives.
        let input = |zones: &str, more: &str| format!(r#"{{"part":{part},"input":{{"kind":"notes","zones":{zones},"devices":{DEVICES}{more}}}}}"#);
        let split = r#"[{"keys":[0,59],"transpose":12}]"#;
        r.call("parts.input", &input(split, ""))?;
        r.reads(GRAPH, "parts.0.input.zones.0.keys", "[0,59]")?;
        r.reads(GRAPH, "parts.0.input.zones.0.transpose", "12")?;
        let memo = r.made("scenes.add", r#"{"name":"Memo"}"#, "scene")?;
        r.call("parts.input", &input("[]", ""))?;
        r.reads(GRAPH, "parts.0.input.zones", "[]")?;
        r.reads(GRAPH, "scenes.0.parts.0.zones.0.keys", "[0,59]")?;
        r.call("scenes.select", &format!(r#"{{"scene":{memo}}}"#))?;
        r.comes(GRAPH, "{}", "parts.0.input.zones.0.transpose", "12")?;
        r.call("scenes.remove", &format!(r#"{{"scene":{memo}}}"#))?;
        r.reads(GRAPH, "parts.0.input.devices", DEVICES)?;
        let receive = r#"{"sustain":"none","pitchBend":"none","modulation":"own"}"#;
        r.call("parts.input", &input(split, &format!(r#","maxNotes":6,"reserve":2,"priority":9,"receive":{receive}"#)))?;
        for (name, wanted) in [("maxNotes", "6"), ("reserve", "2"), ("priority", "9"), ("receive.sustain", r#""none""#), ("receive.pitchBend", r#""none""#), ("receive.modulation", r#""own""#)] {
            r.reads(GRAPH, &format!("parts.0.input.{name}"), wanted)?;
        }

        // The panel's controls.
        r.call("assignments.link", r#"{"control":"lever:1","linked":false}"#)?;
        r.call("assignments.latch", r#"{"control":"button:1","latch":false}"#)?;
        r.call("input.set", r#"{"aftertouch":"channel"}"#)?;
        r.call("assignments.set", &format!(r#"{{"control":"wheel:2","kind":"partLevel","id":{part},"passes":true}}"#))?;
        const ASSIGNED: &str = "assignments.get";
        r.reads(ASSIGNED, "unlinked", r#"["lever:1"]"#)?;
        r.reads(ASSIGNED, "physicalControls", r#"{"button:1":{"latch":false}}"#)?;
        r.reads("input.get", "aftertouch", r#""channel""#)?;
        r.reads(ASSIGNED, "assignments.0.passes", "true")?;
        r.reads(ASSIGNED, "assignments.0.part", "0")?;
        r.refuses("assignments.latch", r#"{"control":"knob:1","latch":false}"#, "-32003")?; // only a switch latches
        r.call("assignments.link", r#"{"control":"lever:1","linked":true}"#)?;
        r.call("assignments.latch", r#"{"control":"button:1","latch":true}"#)?;
        r.call("input.set", r#"{"aftertouch":"poly"}"#)?;
        r.call("assignments.set", r#"{"control":"wheel:2","kind":"none"}"#)?;
        r.reads(ASSIGNED, "unlinked", "[]")?;
        r.reads(ASSIGNED, "physicalControls", "{}")?;
        r.reads("input.get", "aftertouch", r#""poly""#)?;
        r.call("notes.controller", r#"{"controller":64,"value":127}"#)?;
        r.call("notes.controller", r#"{"controller":64,"value":0,"channel":3}"#)?;
        r.refuses("notes.controller", r#"{"controller":123,"value":0}"#, "-32602")?; // all notes off is notes.panic's

        // A split at the chain's end, a lane's Mix and zones, a third lane.
        let sp = r.made("parts.addSplit", &format!(r#"{{"part":{part},"index":2}}"#), "split")?;
        r.call("parts.lane", &format!(r#"{{"part":{part},"split":{sp},"lane":1,"level":0.5,"mute":true,"zones":{split}}}"#))?;
        assert_eq!(r.made("parts.addLane", &format!(r#"{{"part":{part},"split":{sp}}}"#), "lane")?, 2);
        r.reads(GRAPH, "parts.0.chain", &format!(r#"[{synth},{fx},{{"split":{sp}}}]"#))?;
        let graph = r.call(GRAPH, "{}")?;
        let lanes = list(at(&graph, "parts.0.splits.0")?, "lanes")?;
        let lane = lanes.get(1).ok_or("no second lane")?;
        assert!(lanes.len() == 3 && is(lane, "level", "0.5") && is(lane, "mute", "true") && at(lane, "zones.0.keys")? == &parse("[0,59]")?, "{lanes:?}");
        r.wire(|w| is(w, "split", &sp.to_string()) && is(w, "lane", "1") && is(w, "mute", "true"))?; // its join wire carries its Mix

        // Undo. The edits above are staged: committing makes them a step of their own.
        r.call("graph.commit", "{}")?;
        r.call("parts.name", &format!(r#"{{"part":{part},"name":"Renamed"}}"#))?;
        r.call("graph.commit", "{}")?;
        r.reads("edit.history", "undo", r#""Rename Renamed""#)?;
        r.call("edit.undo", "{}")?;
        r.reads(GRAPH, "parts.0.name", r#""Keys""#)?;
        r.reads("edit.history", "redo", r#""Rename Renamed""#)?;
        r.call("edit.redo", "{}")?;
        r.reads(GRAPH, "parts.0.name", r#""Renamed""#)?;
        r.call("edit.undo", "{}")?;

        // Solo, meters, a plugin and a wire switched off.
        r.call("parts.solo", &format!(r#"{{"part":{part},"solo":true}}"#))?;
        r.reads(GRAPH, "parts.0.solo", "true")?;
        let meters = r.call("parts.meters", "{}")?;
        assert!(list(&meters, "meters")?.len() == 1 && at(&meters, "meters.0.part")? == &parse(&part.to_string())?, "{meters:?}");
        assert!(!list(&r.call("wires.meters", "{}")?, "meters")?.is_empty(), "the wires have meters");
        let enabled = |graph: &Value, kind: &str, id: u32| list(graph, kind).map(|all| all.iter().any(|n| is(n, "id", &id.to_string()) && is(n, "enabled", "true")));
        let first = r.wire(|_| true).and_then(|w| number(&w, "id"))? as u32;
        for (method, kind, name, id) in [("graph.enable", "nodes", "node", synth), ("wires.enable", "wires", "wire", first)] {
            for on in [false, true] {
                r.call(method, &format!(r#"{{"{name}":{id},"enabled":{on}}}"#))?;
                r.call("graph.commit", "{}")?;
                assert_eq!(enabled(&r.call(GRAPH, "{}")?, kind, id)?, on, "{method} {on}");
            }
        }
        r.call("parts.solo", &format!(r#"{{"part":{part},"solo":false}}"#))?;
        r.call("parts.removeSplit", &format!(r#"{{"part":{part},"split":{sp}}}"#))?;
        r.reads(GRAPH, "parts.0.chain", &format!("[{synth},{fx}]"))?;
        r.reads(GRAPH, "parts.0.splits", "[]")?;

        // A fader and pan another client moves come as controls.changed alone, and the part's fader wire has them.
        r.call("subscribe", r#"{"topics":["graph.changed","controls.changed"]}"#)?;
        std::thread::sleep(Duration::from_millis(200)); // what the edits above and subscribing itself send
        r.call("transport.get", "{}")?;
        r.0.take_notifications();
        other.call("parts.level", &level(0.25, false))?;
        other.call("parts.pan", &format!(r#"{{"part":{part},"pan":-0.5}}"#))?;
        let (end, mut heard) = (Instant::now() + Duration::from_secs(10), Vec::new());
        let moved = format!(r#"{{"part":{part},"level":0.25,"mute":false,"pan":-0.5}}"#);
        while !heard.iter().any(|n: &String| n.contains("controls.changed") && n.contains(&moved)) {
            assert!(Instant::now() < end, "the move is told: {heard:?}");
            r.0.poll().map_err(|e| e.to_string())?;
            heard.extend(r.0.take_notifications());
        }
        assert!(!heard.iter().any(|n| n.contains("graph.changed")), "with no graph to read again: {heard:?}");
        let fader = r.wire(|w| is(w, "part", &part.to_string()) && is(w, "fader", "true"))?;
        assert!(is(&fader, "level", "0.25") && is(&fader, "pan", "-0.5") && is(&fader, "mute", "false"), "{fader:?}");

        r.refuses("parts.insert", &format!(r#"{{"part":99,"index":0,"node":{synth}}}"#), "-32003")?;
        r.call("parts.move", &format!(r#"{{"part":{part},"from":1,"to":0}}"#))?;
        r.call("parts.removeNode", &format!(r#"{{"part":{part},"node":{fx}}}"#))?;
        r.call("wires.disconnect", &format!(r#"{{"wire":{wire}}}"#))?;
        assert_eq!(r.owned()?.0, 2, "the other user wires are kept");
        for (from, to) in [(synth, fx), (fx, GRAPH_OUTPUT)] {
            r.call("graph.connect", &format!(r#"{{"kind":"audio","from":{from},"to":{to}}}"#))?;
        }
        r.call("graph.remove", &format!(r#"{{"node":{fx},"userWires":"reconnect"}}"#))?;
        r.call("parts.remove", &format!(r#"{{"part":{part}}}"#))?;
        r.call("graph.commit", "{}")?;
        let graph = r.call(GRAPH, "{}")?;
        let direct = list(&graph, "wires")?.iter().filter(|w| is(w, "from", &synth.to_string()) && is(w, "to", &GRAPH_OUTPUT.to_string()) && text(w, "owner") == "user").count();
        assert!(direct == 2 && list(&graph, "nodes")?.len() == 1 && list(&graph, "parts")?.is_empty(), "the wires around a removed plugin are joined: {graph:?}");
        Ok(())
    })?;
    assert!(s.parts().is_empty() && s.wires().len() == 3, "the Session agrees with the client");
    Ok(())
}
