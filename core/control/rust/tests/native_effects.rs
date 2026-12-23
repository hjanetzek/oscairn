// SPDX-License-Identifier: AGPL-3.0-or-later
//! local_socket.cpp's effectClient on the Rust Session: a client over the local socket, while the audio renders, makes a
//! Delay and a second effect context of it, reads the engine they share, sets the second's own value and removes the
//! first, which the second outlives. In the engine, with a worker for each plugin, and in three plugin hosts.
//! Its own test binary: the environment and the placement policy are the process's.
use oscairn_control::json::{self, Value};
use oscairn_control::session::{Session, GRAPH_INPUT, GRAPH_OUTPUT};
use oscairn_control::{local_transport, LocalClient, LocalServer};
use std::time::{Duration, Instant};

const FRAMES: u32 = 64;
const FEEDBACK: u32 = 2; // the Delay's, the parameter effectClient sets

/// A request's reply; an RPC error is this test's failure.
fn call(client: &mut LocalClient, method: &str, params: &str) -> Result<Value, String> {
    let reply = client.call(method, params, Duration::from_secs(20)).map_err(|e| format!("{method}: {e}"))?;
    json::parse(reply.as_bytes()).and_then(|r| r.member("result").cloned()).ok_or(format!("{method}: {reply}"))
}
fn number(v: &Value, name: &str) -> Result<f64, String> {
    let Some(Value::Number(n)) = v.member(name) else { return Err(format!("no number {name} in {v:?}")) };
    n.parse().map_err(|_| format!("{name}: {n}"))
}

fn effect_client(client: &mut LocalClient, delay: &str) -> Result<(), String> {
    let none = call(client, "effects.resources", r#"{"node":"synth"}"#)?;
    assert!(matches!(none, Value::Null), "unsupported resources cross the socket");
    let first = number(&call(client, "graph.add", &format!(r#"{{"name":"delay","path":{}}}"#, json::quote(delay)))?, "node")?;
    let second = number(&call(client, "effects.create", &format!(r#"{{"name":"second","source":{first}}}"#))?, "node")?;
    for (from, to) in [("\"synth\"".to_owned(), first), (first.to_string(), second), (second.to_string(), f64::from(GRAPH_OUTPUT))] {
        call(client, "graph.connect", &format!(r#"{{"kind":"audio","from":{from},"to":{to}}}"#))?;
    }
    call(client, "graph.commit", "{}")?;
    let shared = call(client, "effects.resources", &format!(r#"{{"node":{second}}}"#))?;
    assert_eq!((number(&shared, "prepared")?, number(&shared, "capacity")?), (2.0, 16.0), "the shared engine's accounting");

    let get = |client: &mut LocalClient, node: f64| -> Result<f64, String> {
        let got = call(client, "params.get", &format!(r#"{{"values":[{{"node":{node},"param":{FEEDBACK}}}]}}"#))?;
        let Some(Value::Array(values)) = got.member("values") else { return Err(format!("params.get: {got:?}")) };
        number(values.first().ok_or("no value")?, "value")
    };
    let before = get(client, first)?;
    call(client, "params.set", &format!(r#"{{"values":[{{"node":{second},"param":{FEEDBACK},"value":0.7}}]}}"#))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while (get(client, second)? - 0.7).abs() > 1e-6 {
        assert!(Instant::now() < deadline, "the second context takes its value");
    }
    assert!((before - 0.7).abs() > 1e-6 && get(client, first)? == before, "independent parameters: the first keeps {before}");

    call(client, "graph.remove", &format!(r#"{{"node":{first}}}"#))?;
    call(client, "graph.commit", "{}")?;
    assert!((get(client, second)? - 0.7).abs() < 1e-6, "the child outlives its parent's removal, with its value");
    let left = call(client, "effects.resources", &format!(r#"{{"node":{second}}}"#))?;
    assert_eq!(number(&left, "capacity")?, 16.0, "and its engine");
    Ok(())
}

fn over_the_socket(synth: &str, delay: &str, mode: &str) -> Result<(), String> {
    let mut s = Session::new(48000.0, FRAMES)?;
    let mut audio = s.take_audio().ok_or("no audio half")?;
    let node = s.add("synth", synth, "")?;
    s.connect_notes(GRAPH_INPUT, node)?;
    s.connect_audio(node, GRAPH_OUTPUT)?;
    s.commit()?;
    let mut server = LocalServer::new();
    let (server_end, client_end) = local_transport::socket_pair().map_err(|e| e.to_string())?;
    assert!(server.adopt(server_end));
    let mut client = LocalClient::new();
    client.adopt(client_end).map_err(|e| e.to_string())?;
    let (mut left, mut right) = ([0f32; FRAMES as usize], [0f32; FRAMES as usize]);
    let began = Instant::now();
    std::thread::scope(|scope| {
        let acting = scope.spawn(|| effect_client(&mut client, delay));
        let mut ticked = Ok(());
        while !acting.is_finished() {
            server.poll(&mut s, began.elapsed().as_nanos() as u64);
            ticked = ticked.and(s.service());
            // A worker a loaded machine kept past its allowance loses a block: not this test's.
            audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], FRAMES);
            std::thread::yield_now();
        }
        match acting.join() {
            Ok(done) => done.and(ticked),
            Err(panic) => std::panic::resume_unwind(panic), // its assertion, already printed
        }
    })
    .map_err(|e| format!("{mode}: {e}"))?;
    let status = s.session_status();
    assert!(status.failures.is_empty(), "{mode}: {:?}", status.failures);
    let instances = s.engine_timing(false).instances;
    assert!(instances.iter().all(|i| (i.worker == "engine") == (mode == "engine")), "{mode}: the plugins play where they were placed: {instances:?}");
    Ok(())
}

#[test]
fn effect_contexts_over_the_socket() -> Result<(), String> {
    let var = |name: &str| std::env::var(name).ok().filter(|p| !p.is_empty());
    let (Some(synth), Some(delay)) = (var("OSCAIRN_TEST_PLUGIN"), var("OSCAIRN_TEST_EFFECT")) else {
        eprintln!("OSCAIRN_TEST_PLUGIN or OSCAIRN_TEST_EFFECT not set: skipped");
        return Ok(());
    };
    let home = std::env::temp_dir().join(format!("oscairn-native-effects-{}", std::process::id()));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::env::set_var("OSCAIRN_DATA_HOME", &home); // never the user's own data folder
    std::env::set_var("OSCAIRN_WORKER_BUDGET_US", "50000"); // as the C++ test's workers and hosts runs
    let worker = var("OSCAIRN_VERSIONS_WORKER");
    let modes: &[(&str, u32)] = if worker.is_some() { &[("engine", 0), ("workers", 0), ("hosts", 3)] } else { &[("engine", 0)] };
    for &(mode, hosts) in modes {
        let mut policy = oscairn_engine_core::placement_policy();
        policy.worker = if mode == "engine" { String::new() } else { worker.clone().unwrap_or_default() };
        policy.hosts = hosts;
        oscairn_engine_core::set_placement_policy(policy);
        over_the_socket(&synth, &delay, mode)?;
    }
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}
