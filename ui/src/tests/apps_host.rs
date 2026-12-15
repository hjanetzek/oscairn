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
    }, |_| {});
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
    let host = Host::start(socket, Some(data.clone()), Registry::default, |_, _| {}, |_| {});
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
    }, |_| {});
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

/// A stand-in engine for the supervision tests (no OSCAIRN_ENGINE needed): it makes a connection for each
/// apps.connect (counted), gives each apps.request a number, and sends what a test gives it.
struct StandIn {
    stream: std::sync::Arc<std::sync::Mutex<Option<std::os::unix::net::UnixStream>>>,
    connects: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Each apps.answer the host sent: its request and result.
    answers: std::sync::Arc<std::sync::Mutex<Vec<(u64, String)>>>,
    requests: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl StandIn {
    fn start(socket: &Path) -> StandIn {
        use std::io::{BufRead, BufReader, Write};
        use std::os::fd::AsRawFd;
        let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        let me = StandIn { stream: Default::default(), connects: Default::default(), answers: Default::default(), requests: Default::default() };
        let (stream, connects, answers, requests) = (me.stream.clone(), me.connects.clone(), me.answers.clone(), me.requests.clone());
        std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            *stream.lock().unwrap() = Some(s.try_clone().unwrap());
            let mut ends = Vec::new(); // the engine's ends of the apps' connections, kept open
            for line in BufReader::new(s.try_clone().unwrap()).lines() {
                let Ok(doc) = serde_json::from_str::<serde_json::Value>(&line.unwrap_or_default()) else { break };
                match doc["method"].as_str() {
                    Some("apps.connect") => {
                        let n = connects.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                        let (theirs, ours) = std::os::unix::net::UnixStream::pair().unwrap();
                        send_with_fd(&s, &format!("{}\n", json!({"jsonrpc": "2.0", "id": doc["id"], "result": {"app": doc["params"]["app"], "connection": n}})), theirs.as_raw_fd());
                        ends.push(ours);
                    }
                    Some("apps.answer") => answers.lock().unwrap().push((doc["params"]["request"].as_u64().unwrap_or_default(), doc["params"]["result"].as_str().unwrap_or_default().into())),
                    Some("apps.request") => {
                        requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let _ = (&s).write_all(format!("{}\n", json!({"jsonrpc": "2.0", "id": doc["id"], "result": {"request": doc["id"]}})).as_bytes());
                    }
                    _ => {}
                }
            }
        });
        me
    }

    fn send(&self, doc: serde_json::Value) {
        use std::io::Write;
        let s = self.stream.lock().unwrap();
        let _ = s.as_ref().expect("the host connected").write_all(format!("{doc}\n").as_bytes());
    }

    /// The engine closes the host's connection (as it does a client whose queue is full).
    fn close(&self) {
        let s = self.stream.lock().unwrap();
        let _ = s.as_ref().expect("the host connected").shutdown(std::net::Shutdown::Both);
    }

    fn connects(&self) -> usize {
        self.connects.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A folder of its own for a supervision test, with one app `com.example.gig` whose program is `script`.
fn supervised(name: &str, script: &str) -> (std::path::PathBuf, crate::apps::Manifest) {
    let root = std::env::temp_dir().join(format!("oscairn-ui-apps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    app(&root.join("apps"), "gig", "com.example.gig", &[SEND_PERFORMANCE], script);
    let gig = Registry::load(Some(&root.join("apps")), None).app("com.example.gig").unwrap().clone();
    (root, gig)
}

type Answers = mpsc::Receiver<(u64, Result<String, String>)>;

/// A host on a stand-in engine, its answers and reports each on a channel of their own.
fn supervising(root: &Path) -> (Host, StandIn, Answers, mpsc::Receiver<crate::apps::host::Report>) {
    let socket = root.join("engine.sock");
    let engine = StandIn::start(&socket);
    let (tx, answers) = mpsc::channel();
    let (rtx, reports) = mpsc::channel();
    let host = Host::start(socket, Some(root.join("data")), Registry::default, move |t, r| {
        let _ = tx.send((t, r));
    }, move |r| {
        let _ = rtx.send(r);
    });
    (host, engine, answers, reports)
}

/// The app's process ID, which the test scripts write to `pid` in their data folder.
fn app_pid(root: &Path) -> libc::pid_t {
    let file = root.join("data/AppData/com.example.gig/pid");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(pid) = std::fs::read_to_string(&file).ok().and_then(|t| t.trim().parse().ok()) {
            return pid;
        }
        assert!(std::time::Instant::now() < until, "the app did not start");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Whether the process is gone within `wait` (reaped by this test where it is its subreaper, Linux).
fn gone(pid: libc::pid_t, wait: std::time::Duration) -> bool {
    let until = std::time::Instant::now() + wait;
    loop {
        // SAFETY: waitpid on one process ID (only ever a child of this test's when it was orphaned to it), and signal 0
        // only asks whether it is there.
        let gone = unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) == pid || libc::kill(pid, 0) != 0 };
        if gone || std::time::Instant::now() >= until {
            return gone;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn report(reports: &mpsc::Receiver<crate::apps::host::Report>) -> crate::apps::host::Report {
    reports.recv_timeout(std::time::Duration::from_secs(15)).expect("a report")
}

const SLEEPER: &str = "#!/bin/sh\necho $$ > \"$OSCAIRN_APP_DATA/pid\"\nexec sleep 60\n";

/// Crash: an app that ends badly is reported, with its last output, and started again when next asked; its fourth
/// crash in a minute leaves it closed, and the next ask is refused without starting it.
#[test]
fn a_crashing_app_is_reported_and_started_again_at_most_three_times_a_minute() {
    let (root, gig) = supervised("crash", "#!/bin/sh\necho \"about to fail\" >&2\nexit 7\n");
    let (host, engine, answers, reports) = supervising(&root);
    for i in 1..=4 {
        host.ask(gig.clone(), SEND_PERFORMANCE, "p", i);
        let r = report(&reports);
        assert_eq!(r.app, "com.example.gig");
        let expected = if i < 4 { "gig stopped (exit 7)." } else { "gig stopped (exit 7) again and stays closed." };
        assert_eq!(r.text, expected, "crash {i}");
        assert_eq!(r.details, "about to fail\n", "its last output");
    }
    host.ask(gig, SEND_PERFORMANCE, "p", 5);
    let (token, result) = answer(&answers, String::new);
    assert_eq!(token, 5);
    assert!(result.as_ref().is_err_and(|e| e.contains("stays closed")), "{result:?}");
    assert_eq!(engine.connects(), 4, "started at most 4 times in a minute");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// The engine's connection lost: the apps started on it can no longer be reached (the engine knows them as that
/// connection's), so they are stopped, and not reported as crashes.
#[test]
fn the_apps_stop_when_the_engines_connection_is_lost() {
    reap_orphans();
    let (root, gig) = supervised("lost", SLEEPER);
    let (host, engine, _answers, reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    let pid = app_pid(&root);
    engine.close();
    assert!(gone(pid, std::time::Duration::from_secs(5)), "stopped with the connection");
    assert!(reports.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "not a crash");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// An app asked many times at once by another app: the host passes on at most 4 at a time to it, and cancels the rest
/// for the asker, so one app's answers never crowd the host's connection.
#[test]
fn the_host_passes_on_at_most_4_requests_to_one_app() {
    reap_orphans();
    let root = std::env::temp_dir().join(format!("oscairn-ui-apps-forwarded-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    app(&root.join("apps"), "gig", "com.example.gig", &["com.example.take"], SLEEPER);
    let socket = root.join("engine.sock");
    let engine = StandIn::start(&socket);
    let apps = root.join("apps");
    let host = Host::start(socket, Some(root.join("data")), move || Registry::load(Some(&apps), None), |_, _| {}, |_| {});
    let gig = Registry::load(Some(&root.join("apps")), None).app("com.example.gig").unwrap().clone();
    host.ask(gig, "com.example.take", "", 1); // the host connects; the app starts
    let pid = app_pid(&root);
    for request in 100..110 {
        engine.send(json!({"jsonrpc": "2.0", "method": "apps.requested", "params": {"request": request, "app": "com.example.asker", "action": "com.example.take", "argument": ""}}));
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while engine.answers.lock().unwrap().len() < 6 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let canceled = engine.answers.lock().unwrap().clone();
    assert_eq!(canceled, (104..110).map(|r| (r, String::new())).collect::<Vec<_>>(), "past 4, canceled");
    assert_eq!(engine.requests.load(std::sync::atomic::Ordering::SeqCst), 1 + 4, "the shell's own and 4 passed on");
    drop(host);
    assert!(gone(pid, std::time::Duration::from_secs(5)));
    let _ = std::fs::remove_dir_all(&root);
}

/// An app that starts a process of its own (`sleep`, in its group) and waits: the child's ID is in `child`.
const PARENT: &str = "#!/bin/sh\nsleep 60 &\necho $! > \"$OSCAIRN_APP_DATA/child\"\necho $$ > \"$OSCAIRN_APP_DATA/pid\"\nwait\n";

/// The ID of the process the app started (PARENT), once it is written.
fn child_pid(root: &Path) -> libc::pid_t {
    app_pid(root); // written after the child's
    std::fs::read_to_string(root.join("data/AppData/com.example.gig/child")).unwrap().trim().parse().unwrap()
}

/// Orphans reaped by this test where it can be their subreaper (Linux), so `gone` sees them go.
fn reap_orphans() {
    #[cfg(target_os = "linux")]
    // SAFETY: a flag of this process's.
    unsafe {
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1);
    }
}

/// Hang: an app the engine says has not answered its pings for 10 s is killed with what it started, and reported; 9 s
/// is not yet, nor an earlier run's connection (another number) still open in the engine, however silent.
#[test]
fn an_app_that_stops_answering_is_killed_and_reported() {
    reap_orphans();
    let (root, gig) = supervised("hang", PARENT);
    let (host, engine, _answers, reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    let (pid, child) = (app_pid(&root), child_pid(&root));
    let status = |connection: u64, silent: u64| json!({"jsonrpc": "2.0", "method": "apps.status", "params": {"apps": [{"app": "com.example.gig", "connection": connection, "silent": silent}]}});
    engine.send(status(1, 9000));
    assert!(!gone(pid, std::time::Duration::from_millis(500)), "9 s silent: not yet");
    engine.send(status(7, 60_000));
    assert!(!gone(pid, std::time::Duration::from_millis(500)), "another connection's silence is not this run's");
    engine.send(status(1, 10000));
    assert_eq!(report(&reports).text, "gig was not responding and was stopped.");
    assert!(gone(pid, std::time::Duration::from_secs(5)), "killed");
    let ended = gone(child, std::time::Duration::from_secs(5));
    // SAFETY: the process this test's app started, ended so a failure leaves nothing behind.
    unsafe { libc::kill(child, libc::SIGKILL) };
    assert!(ended, "what it started was killed with it");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// An app that ends (here closing by itself, exit 0) takes what it started with it: its whole group is killed.
#[test]
fn what_an_app_starts_ends_with_it() {
    reap_orphans();
    let (root, gig) = supervised("group", "#!/bin/sh\nsleep 60 &\necho $! > \"$OSCAIRN_APP_DATA/child\"\necho $$ > \"$OSCAIRN_APP_DATA/pid\"\nexit 0\n");
    let (host, _engine, _answers, _reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    let child = child_pid(&root);
    let ended = gone(child, std::time::Duration::from_secs(5));
    // SAFETY: as above.
    unsafe { libc::kill(child, libc::SIGKILL) };
    assert!(ended, "what it started ended with it");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// Memory counts the app's whole group: an app whose child holds the memory is stopped as if it held it itself.
#[test]
fn an_apps_children_count_toward_its_memory() {
    if std::process::Command::new("python3").arg("-c").arg("pass").status().map_or(true, |s| !s.success()) {
        eprintln!("an_apps_children_count_toward_its_memory: skipped, no python3");
        return;
    }
    reap_orphans();
    let script = "#!/bin/sh\npython3 -c 'import time; b = b\"x\" * (120 << 20); time.sleep(60)' &\necho $! > \"$OSCAIRN_APP_DATA/child\"\necho $$ > \"$OSCAIRN_APP_DATA/pid\"\nwait\n";
    let (root, mut gig) = supervised("children", script);
    gig.maximum = 50;
    let (host, _engine, _answers, reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    let child = child_pid(&root);
    let r = reports.recv_timeout(std::time::Duration::from_secs(15));
    // SAFETY: as above.
    unsafe { libc::kill(child, libc::SIGKILL) };
    assert_eq!(r.expect("a report").text, "gig used more than its 50 MB of memory and was stopped.");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// Memory: an app over its maximum for a second is let be, one over it for 3 s is killed and reported; on Linux,
/// without a cgroup, its address space has only the generous backstop (4 TiB), never a limit near its maximum.
#[test]
fn an_app_over_its_memory_maximum_for_3_s_is_stopped() {
    if std::process::Command::new("python3").arg("-c").arg("pass").status().map_or(true, |s| !s.success()) {
        eprintln!("an_app_over_its_memory_maximum_for_3_s_is_stopped: skipped, no python3");
        return;
    }
    let script = r#"#!/usr/bin/env python3
import os, resource, subprocess, sys, time
data = os.environ["OSCAIRN_APP_DATA"]
open(os.path.join(data, "rlimit"), "w").write(str(resource.getrlimit(resource.RLIMIT_AS)[0]))
# A spike of a second, in a process of its group that then ends: memory freed in this one may stay counted (macOS
# keeps a freed large block) or come back uncounted (a block marked reusable), so neither spike nor hold would be true.
subprocess.run([sys.executable, "-c", "import time; b = b'x' * (120 << 20); time.sleep(1)"], check=True)
time.sleep(0.5)
open(os.path.join(data, "held"), "w").write("")
b = b"x" * (120 << 20)  # for good
time.sleep(60)
"#;
    let (root, mut gig) = supervised("memory", script);
    gig.maximum = 50;
    let (host, _engine, _answers, reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    let r = report(&reports);
    assert_eq!(r.text, "gig used more than its 50 MB of memory and was stopped.");
    let data = root.join("data/AppData/com.example.gig");
    assert!(data.join("held").exists(), "the second's spike was let be");
    if cfg!(target_os = "linux") && std::env::var_os("OSCAIRN_CGROUP").is_none() {
        assert_eq!(std::fs::read_to_string(data.join("rlimit")).unwrap(), (4u64 << 40).to_string(), "RLIMIT_AS at 4 TiB");
    }
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// Output: stdout and stderr go to the app's log, moved aside at 1 MB while it runs (so at most 2 MB on disk), and its
/// last 64 KiB are in its report.
#[test]
fn an_apps_output_is_logged_rotated_at_1_mb_and_its_end_reported() {
    let (root, gig) = supervised("output", "#!/bin/sh\nhead -c 3200000 /dev/zero | tr '\\0' x\necho\necho the end >&2\nexit 3\n");
    let (host, _engine, _answers, reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    let r = report(&reports);
    assert_eq!(r.text, "gig stopped (exit 3).");
    assert_eq!(r.details.len(), 64 * 1024, "the last 64 KiB");
    assert!(r.details.ends_with("xxx\nthe end\n"), "{:?}", &r.details[r.details.len() - 20..]);
    let logs = root.join("data/Logs/apps");
    let size = |f: &str| std::fs::metadata(logs.join(f)).map_or(0, |m| m.len());
    assert!(size("com.example.gig.log.1") > 0, "moved aside while it ran");
    assert!(size("com.example.gig.log") <= 1 << 20 && size("com.example.gig.log.1") <= 1 << 20, "{} {}", size("com.example.gig.log"), size("com.example.gig.log.1"));
    assert!(std::fs::read_to_string(logs.join("com.example.gig.log")).unwrap().ends_with("the end\n"));
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

/// Orphans: the shell killed outright (SIGKILL, nothing of it runs after) takes its apps with it. The shell is this
/// test binary again, running `the_shell_killed` (which does nothing unless asked through its variable).
#[test]
fn an_app_ends_when_the_shell_is_killed() {
    shell_killed("killed", false);
}

/// The same with the shell's whole process group killed (a terminal's, `kill -- -pgid`): the watcher is not in it.
#[test]
fn an_app_ends_when_the_shells_group_is_killed() {
    shell_killed("group-killed", true);
}

fn shell_killed(name: &str, group: bool) {
    use std::os::unix::process::CommandExt;
    let root = std::env::temp_dir().join(format!("oscairn-ui-apps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    // The orphaned app comes to this test, so it can be reaped (a container's PID 1 may never reap it).
    reap_orphans();
    let mut shell = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::apps_host::the_shell_killed", "--nocapture", "--test-threads", "1"])
        .env("OSCAIRN_TEST_SHELL_KILLED", &root)
        .stdout(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = app_pid(&root);
    assert!(!gone(pid, std::time::Duration::from_millis(200)), "the app runs");
    let target = if group { -(shell.id() as libc::pid_t) } else { shell.id() as libc::pid_t };
    // SAFETY: the shell this test started (or its own group), not yet reaped.
    assert_eq!(unsafe { libc::kill(target, libc::SIGKILL) }, 0);
    shell.wait().unwrap();
    let ended = gone(pid, std::time::Duration::from_secs(5));
    if !ended {
        // SAFETY: the app this test started, ended so a failure leaves nothing behind.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    assert!(ended, "the app ended with the shell");
    let _ = std::fs::remove_dir_all(&root);
}

/// The shell for an_app_ends_when_the_shell_is_killed: starts an app, then waits to be killed.
#[test]
fn the_shell_killed() {
    let Some(root) = std::env::var_os("OSCAIRN_TEST_SHELL_KILLED").map(std::path::PathBuf::from) else { return };
    app(&root.join("apps"), "gig", "com.example.gig", &[SEND_PERFORMANCE], SLEEPER);
    let gig = Registry::load(Some(&root.join("apps")), None).app("com.example.gig").unwrap().clone();
    let (host, _engine, _answers, _reports) = supervising(&root);
    host.ask(gig, SEND_PERFORMANCE, "p", 1);
    std::thread::sleep(std::time::Duration::from_secs(60));
}
