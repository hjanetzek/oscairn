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

/// Sends `line` to `to` with `fd` riding on it (SCM_RIGHTS), as the engine sends an apps.connect reply.
fn send_with_fd(to: &std::os::unix::net::UnixStream, line: &str, fd: std::os::fd::RawFd) {
    use std::os::fd::AsRawFd;
    let mut control = [0u64; 4];
    let mut io = libc::iovec { iov_base: line.as_ptr() as *mut _, iov_len: line.len() };
    // SAFETY: plain data; every pointer is to a live buffer of the length given, for the call.
    unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &mut io;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<i32>() as u32) as _;
        let header = libc::CMSG_FIRSTHDR(&message);
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<i32>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(header).cast::<i32>(), fd);
        assert_eq!(libc::sendmsg(to.as_raw_fd(), &message, 0), line.len() as isize);
    }
}

/// With a stand-in engine (no OSCAIRN_ENGINE needed): the connection asked for carries exactly the manifest's
/// permissions, never more, and the app started with it ends when the shell quits.
#[test]
fn the_host_asks_for_exactly_the_manifests_permissions_and_its_apps_end_when_it_quits() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    let root = std::env::temp_dir().join(format!("oscairn-ui-apps-quit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (apps, data, socket) = (root.join("apps"), root.join("data"), root.join("engine.sock"));
    app(&apps, "gig", "com.example.gig", &[SEND_PERFORMANCE], "#!/bin/sh\necho $$ > \"$OSCAIRN_APP_DATA/pid\"\nexec sleep 60\n");
    let listener = UnixListener::bind(&socket).unwrap();
    let engine = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let connect: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(connect["method"], "apps.connect");
        let (theirs, ours) = UnixStream::pair().unwrap();
        send_with_fd(&stream, &format!("{}\n", json!({"jsonrpc": "2.0", "id": connect["id"], "result": {"connected": true}})), theirs.as_raw_fd());
        drop(theirs);
        // The request that follows is taken and answered with a request number; the app's end is kept open.
        let request: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        let _ = (&stream).write_all(format!("{}\n", json!({"jsonrpc": "2.0", "id": request["id"], "result": {"request": 1}})).as_bytes());
        (connect["params"].clone(), ours, stream)
    });
    let gig = Registry::load(Some(&apps), None).app("com.example.gig").unwrap().clone();
    assert_eq!(gig.permissions, ["library"]);
    let host = Host::start(socket, Some(data.clone()), Registry::default, |_, _| {});
    host.ask(gig, SEND_PERFORMANCE, "p1", 1);
    let (params, _app_end, _engine_end) = engine.join().unwrap();
    assert_eq!(params, json!({"app": "com.example.gig", "permissions": ["library"]}), "exactly the manifest's grants");
    let pid_file = data.join("AppData/com.example.gig/pid");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|t| t.trim().parse::<libc::pid_t>().ok()) {
            break pid;
        }
        assert!(std::time::Instant::now() < until, "the app did not start");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    // SAFETY: signal 0 only asks whether the process is there.
    assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "the app runs");
    drop(host); // the shell quits
    // SAFETY: as above.
    let gone = unsafe { libc::kill(pid, 0) } != 0;
    if !gone {
        // SAFETY: the app this test started, ended so a failure leaves nothing behind.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    assert!(gone, "the app ends when the shell quits");
    let _ = std::fs::remove_dir_all(&root);
}

/// A refused apps.connect takes no descriptor: the one riding with the next app's reply (here in the same write, so it
/// is received before the refusal is read) still goes to that app.
#[test]
fn a_refused_connection_does_not_take_the_next_apps_descriptor() {
    use std::io::{BufRead, BufReader};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    let root = std::env::temp_dir().join(format!("oscairn-ui-apps-refused-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (apps, data, socket) = (root.join("apps"), root.join("data"), root.join("engine.sock"));
    let started = "#!/bin/sh\necho $$ > \"$OSCAIRN_APP_DATA/pid\"\nexec sleep 60\n";
    app(&apps, "first", "com.example.first", &[SEND_PERFORMANCE], started);
    app(&apps, "second", "com.example.second", &[SEND_PERFORMANCE], started);
    let listener = UnixListener::bind(&socket).unwrap();
    let engine = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let mut next = || serde_json::from_str::<serde_json::Value>(&lines.next().unwrap().unwrap()).unwrap();
        let (first, second) = (next(), next());
        let (theirs, ours) = UnixStream::pair().unwrap();
        let refused = json!({"jsonrpc": "2.0", "id": first["id"], "error": {"code": -32602, "message": "refused"}});
        let made = json!({"jsonrpc": "2.0", "id": second["id"], "result": {"connected": true}});
        send_with_fd(&stream, &format!("{refused}\n{made}\n"), theirs.as_raw_fd());
        drop(theirs);
        (ours, stream)
    });
    let registry = Registry::load(Some(&apps), None);
    let (tx, rx) = mpsc::channel();
    let host = Host::start(socket, Some(data.clone()), Registry::default, move |t, r| {
        let _ = tx.send((t, r));
    });
    host.ask(registry.app("com.example.first").unwrap().clone(), SEND_PERFORMANCE, "p1", 1);
    host.ask(registry.app("com.example.second").unwrap().clone(), SEND_PERFORMANCE, "p2", 2);
    let (token, result) = answer(&rx, String::new);
    assert_eq!(token, 1);
    assert!(result.is_err(), "{result:?}");
    let _ends = engine.join().unwrap();
    let pid_file = data.join("AppData/com.example.second/pid");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !pid_file.exists() {
        assert!(std::time::Instant::now() < until, "the second app started with its own connection");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}
