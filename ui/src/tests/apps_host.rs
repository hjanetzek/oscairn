// SPDX-License-Identifier: AGPL-3.0-or-later
//! The apps' host (apps/host.rs) against the real engine (OSCAIRN_ENGINE; skipped without one), with two apps that are
//! small Python programs: a setlist app that takes Performances (it writes each to its data folder and answers), and
//! an app that asks for one to be added, which the host gives the app chosen. Each is started from its manifest with a
//! connection the engine made for it, never the socket.

use super::*;
use crate::apps::{host::Host, platform, Registry, SEND_PERFORMANCE};
use std::path::Path;
use std::sync::mpsc;

/// The setlist app: answers pings, and each Performance sent is a line of `added.txt` in its data folder.
const GIG: &str = r#"#!/usr/bin/env python3
import json, os, socket, sys
s = socket.socket(fileno=int(os.environ["OSCAIRN_CONTROL_FD"]))
data = os.environ["OSCAIRN_APP_DATA"]
print("gig started", flush=True)
n = 0
def send(method, params):
    global n
    n += 1
    s.sendall((json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params}) + "\n").encode())
for line in s.makefile("r"):
    m = json.loads(line)
    p = m.get("params", {})
    if m.get("method") == "apps.ping":
        send("apps.pong", {"ping": p["ping"]})
    elif m.get("method") == "apps.requested" and p["action"] == "oscairn.send.performance":
        with open(os.path.join(data, "added.txt"), "a") as f:
            f.write(p["argument"] + "\n")
        send("apps.answer", {"request": p["request"], "result": "Gig"})
"#;

/// The asking app: told `go`, it asks its host for a Performance to be added and answers `go` with what came back.
const ASKER: &str = r#"#!/usr/bin/env python3
import json, os, socket
s = socket.socket(fileno=int(os.environ["OSCAIRN_CONTROL_FD"]))
n = 0
go = None
mine = {}
def send(method, params):
    global n
    n += 1
    s.sendall((json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params}) + "\n").encode())
    return n
for line in s.makefile("r"):
    m = json.loads(line)
    p = m.get("params", {})
    if m.get("method") == "apps.ping":
        send("apps.pong", {"ping": p["ping"]})
    elif m.get("method") == "apps.requested" and p["action"] == "com.example.go":
        go = p["request"]
        send("apps.request", {"action": "oscairn.send.performance", "argument": "from-asker"})
    elif m.get("method") == "apps.answered" and go is not None:
        send("apps.answer", {"request": go, "result": "asked:" + p.get("result", "")})
        go = None
"#;

fn app(root: &Path, folder: &str, id: &str, offers: &[&str], script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.py"), script).unwrap();
    std::fs::set_permissions(dir.join("app.py"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let offers: Vec<_> = offers.iter().map(|a| json!({"action": a})).collect();
    let manifest = json!({"format": "oscairn.app", "version": 1, "id": id, "name": folder, "builds": {platform(): "app.py"}, "offers": offers, "permissions": ["library"]});
    std::fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
}

fn answer(rx: &mpsc::Receiver<(u64, Result<String, String>)>, log: impl Fn() -> String) -> (u64, Result<String, String>) {
    rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| panic!("no answer in 20 s; {}", log()))
}

#[test]
fn the_host_starts_the_app_chosen_and_relays_requests_both_ways() {
    let Some(engine) = RealEngine::start("apps-host", &[]) else {
        eprintln!("the_host_starts_the_app_chosen_and_relays_requests_both_ways: skipped, OSCAIRN_ENGINE is not set");
        return;
    };
    if std::process::Command::new("python3").arg("-c").arg("pass").status().map_or(true, |s| !s.success()) {
        eprintln!("the_host_starts_the_app_chosen_and_relays_requests_both_ways: skipped, no python3");
        return;
    }
    engine.call("session.hello", json!({})); // the engine listens
    let root = engine.home.join("apps-test");
    let (apps, config, data) = (root.join("apps"), root.join("config"), root.join("data"));
    app(&apps, "gig", "com.example.gig", &[SEND_PERFORMANCE], GIG);
    app(&apps, "asker", "com.example.asker", &["com.example.go"], ASKER);
    let (tx, rx) = mpsc::channel();
    let (a, c) = (apps.clone(), config.clone());
    let host = Host::start(engine.socket.clone(), Some(data.clone()), move || Registry::load(Some(&a), Some(&c)), move |t, r| {
        let _ = tx.send((t, r));
    });
    let log = |id: &str| std::fs::read_to_string(data.join(format!("Logs/apps/{id}.log"))).unwrap_or_default();
    let added = || std::fs::read_to_string(data.join("AppData/com.example.gig/added.txt")).unwrap_or_default();
    let mut registry = Registry::load(Some(&apps), Some(&config));
    let gig = registry.app("com.example.gig").unwrap().clone();
    // The shell's own request: the app is started with its connection and answers.
    host.ask(gig.clone(), SEND_PERFORMANCE, "p1", 1);
    assert_eq!(answer(&rx, || log("com.example.gig")), (1, Ok("Gig".into())));
    host.ask(gig, SEND_PERFORMANCE, "p2", 2);
    assert_eq!(answer(&rx, || log("com.example.gig")), (2, Ok("Gig".into())));
    assert_eq!(added(), "p1\np2\n");
    assert_eq!(log("com.example.gig"), "gig started\n", "started once, its output in its log");
    // An app's own request: with the shell's Setlist and the gig app both taking Performances and none chosen, it is
    // canceled; once the gig app is chosen, it is the one that answers.
    let asker = registry.app("com.example.asker").unwrap().clone();
    host.ask(asker.clone(), "com.example.go", "", 3);
    assert_eq!(answer(&rx, || log("com.example.asker")), (3, Ok("asked:".into())));
    registry.choose(SEND_PERFORMANCE, Some("com.example.gig")).unwrap();
    host.ask(asker, "com.example.go", "", 4);
    assert_eq!(answer(&rx, || log("com.example.asker")), (4, Ok("asked:Gig".into())));
    assert_eq!(added(), "p1\np2\nfrom-asker\n");
    // An app that cannot start is said, not waited on.
    let mut broken = registry.app("com.example.gig").unwrap().clone();
    broken.id = "com.example.broken".into();
    broken.executable = Some(root.join("nothing-here"));
    host.ask(broken, SEND_PERFORMANCE, "p3", 5);
    let (token, result) = answer(&rx, String::new);
    assert_eq!(token, 5);
    assert!(result.is_err(), "{result:?}");
    drop(host); // the shell quits: its apps stop
}
