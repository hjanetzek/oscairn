// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The panel holder as a process of its own, as oscairn-panel-holder runs it: its signals (SIGTERM
// stops it, a reader attaching or going wakes it by SIGIO) and, on Linux, the takeover guard, the
// same cases ../../tests/panel_reader.cpp runs on the C++ holder; then what only this holder does
// (issue 29): dead readers not counted, a refusal said once, the handover to a newer holder. The device is a named pipe of
// messages; standard input is the doorbell the seam's wait reads a byte of, as the driver's ioctl
// waits. No test harness (Cargo.toml): the holder must be its process's main thread, for the
// signals to reach its wait.

use oscairn_fantom_link::{hold_panel, PanelDevice};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::mem::ManuallyDrop;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{FromRawFd, IntoRawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread::sleep;
use std::time::{Duration, Instant};

const NONBLOCK: i32 = if cfg!(target_os = "linux") { 0o4000 } else { 4 };

/// The child: holds `device` until it is stopped, its log on standard error.
fn hold(device: &str, socket: &str, take_over: bool) -> i32 {
    // SAFETY: standard input, open for the process's whole life and never closed here.
    let mut bell = ManuallyDrop::new(unsafe { File::from_raw_fd(0) });
    let open = |path: &str, _| {
        eprintln!("seam: open");
        let file = OpenOptions::new().read(true).write(true).custom_flags(NONBLOCK).open(path);
        file.map(|f| f.into_raw_fd()).map_err(|e| e.raw_os_error().unwrap_or(5))
    };
    let wait = move |_| match bell.read(&mut [0]) {
        Err(e) if e.kind() == ErrorKind::Interrupted => Ok(0), // the driver's returns 0 for a signal too
        Ok(1) => Ok(0),
        _ => Err(5),
    };
    hold_panel(device, socket, |line| eprintln!("{line}"), PanelDevice { open: Some(Box::new(open)), wait: Some(Box::new(wait)), patience: 300, take_over })
}

struct Holder {
    child: Child,
    log: Receiver<String>,
}

impl Holder {
    fn start(device: &str, socket: &str) -> Holder {
        Holder::run("hold", device, socket)
    }

    fn run(mode: &str, device: &str, socket: &str) -> Holder {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([mode, device, socket])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the holder starts");
        let (send, log) = channel();
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|l| send.send(l)));
        Holder { child, log }
    }

    /// The next line of its log, within five seconds.
    fn says(&self, line: &str) {
        let got = self.log.recv_timeout(Duration::from_secs(5));
        assert_eq!(got.as_deref(), Ok(line));
        sleep(Duration::from_millis(100)); // back in its wait: a signal before that is only seen at the next message
    }

    fn signal(&self, name: &str) {
        assert!(Command::new("kill").args([name, &self.child.id().to_string()]).status().unwrap().success());
    }

    fn ends(mut self, status: i32) {
        for _ in 0..500 {
            if let Some(ended) = self.child.try_wait().unwrap() {
                assert_eq!(ended.code(), Some(status));
                assert_eq!(self.log.iter().next(), None, "nothing more is logged");
                return;
            }
            sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        panic!("the holder does not end");
    }
}

fn queue(device: &str, message: &[u8; 4]) {
    OpenOptions::new().write(true).open(device).unwrap().write_all(message).unwrap();
}

fn hears(reader: &mut UnixStream, message: &[u8; 4]) {
    reader.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut got = [0; 4];
    reader.read_exact(&mut got).unwrap();
    assert_eq!(&got, message);
}

/// Readers that went while the holder was busy do not fill its eight, and a refusal is said once.
fn the_eight_readers(device: &str, socket: &str) {
    let holder = Holder::start(device, socket);
    holder.says("seam: open");
    holder.says(&format!("holding {device}; readers attach at {socket}"));
    let attach = |n| {
        let reader = UnixStream::connect(socket).unwrap();
        holder.says(&format!("a reader attached ({n} now)"));
        reader
    };
    let mut readers: Vec<_> = (1..=8).map(attach).collect();
    // Two more, live ones beside eight live: each ended, one line.
    for _ in 0..2 {
        let mut ninth = UnixStream::connect(socket).unwrap();
        ninth.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(ninth.read(&mut [0]).unwrap(), 0, "turned away");
        sleep(Duration::from_millis(100)); // back in its wait
    }
    holder.says("a ninth reader turned away");
    drop(readers.pop());
    holder.says("a reader detached (7 left)");
    readers.push(attach(8));
    // All eight go while the holder is stopped: the engine started again is taken in.
    holder.signal("-STOP");
    drop(readers);
    let _engine = UnixStream::connect(socket).unwrap();
    holder.signal("-CONT");
    for left in (0..8).rev() {
        holder.says(&format!("a reader detached ({left} left)"));
    }
    holder.says("a reader attached (1 now)");
    holder.signal("-TERM");
    holder.says(&format!("released {device}"));
    holder.ends(0);
}

fn the_handover(device: &str, socket: &str) {
    let old = Holder::start(device, socket);
    old.says("seam: open");
    old.says(&format!("holding {device}; readers attach at {socket}"));
    let mut engine = UnixStream::connect(socket).unwrap();
    old.says("a reader attached (1 now)");

    // A new holder that goes in the middle: the old one keeps the panel.
    let mut gone = UnixStream::connect(socket).unwrap();
    gone.write_all(b"OSCAIRN-PANEL-HANDOVER\n").unwrap();
    old.says("a reader attached (2 now)");
    let mut answer = [0; 3];
    gone.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"OK\n");
    drop(gone);
    old.says("a handover was asked for and not completed; this holder keeps the panel");

    // The real one: the device is not opened again (no "seam: open") and the reader stays attached. A control touched at
    // that moment: its message goes to the new holder too, a reader until its request is seen, ahead of the answer.
    queue(device, b"\x84\x09\x03\x74");
    let mut new = Holder::run("take-over", device, socket);
    new.says("took the panel over from the holder that ran, never closed, with 1 readers");
    new.says(&format!("holding {device}; readers attach at {socket}"));
    old.says("a reader attached (2 now)");
    old.says("handed the panel over to a newer holder");
    old.ends(0);
    hears(&mut engine, b"\x84\x09\x03\x74");

    // The new holder is a whole one: its wait wakes for the device, for readers coming and for the one it was given going.
    queue(device, b"\x84\x09\x03\x75");
    new.child.stdin.as_mut().unwrap().write_all(b"!").unwrap();
    hears(&mut engine, b"\x84\x09\x03\x75");
    sleep(Duration::from_millis(100)); // back in its wait
    let _dump = UnixStream::connect(socket).unwrap();
    new.says("a reader attached (2 now)");
    drop(engine);
    new.says("a reader detached (1 left)");
    new.signal("-TERM");
    new.says(&format!("released {device}"));
    new.ends(0);

    // A holder from before the handover reads the request and says nothing: it keeps the panel.
    let before = UnixListener::bind(socket).unwrap();
    let refused = Holder::run("take-over", device, socket);
    refused.says(&format!("the panel holder that runs did not hand the panel over (one from before the handover cannot); it keeps {device}"));
    refused.ends(1);
    drop(before);

    // None runs (a socket left behind is not one): started as usual.
    let first = Holder::run("take-over", device, socket);
    first.says("seam: open");
    first.says(&format!("holding {device}; readers attach at {socket}"));
    first.signal("-TERM");
    first.says(&format!("released {device}"));
    first.ends(0);
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if let [_, mode, device, socket] = &arguments[..] {
        if mode == "hold" || mode == "take-over" {
            std::process::exit(hold(device, socket, mode == "take-over"));
        }
    }
    let base = format!("/tmp/oscairn-holding-{}", std::process::id());
    let (device, socket) = (format!("{base}.device"), format!("{base}.sock"));
    assert!(Command::new("mkfifo").arg(&device).status().unwrap().success());

    let mut holder = Holder::start(&device, &socket);
    holder.says("seam: open");
    holder.says(&format!("holding {device}; readers attach at {socket}"));

    // A second one refuses before it opens the device; its look at the socket wakes the first.
    let second = Holder::start(&device, &socket);
    second.says(&format!("another panel holder runs ({socket} is taken); not opening {device}"));
    second.ends(1);
    holder.says("a reader attached (1 now)");
    holder.says("a reader detached (0 left)");

    // Attaching and going each wake the wait, with nothing from the device.
    let mut one = UnixStream::connect(&socket).unwrap();
    holder.says("a reader attached (1 now)");
    let mut two = UnixStream::connect(&socket).unwrap();
    holder.says("a reader attached (2 now)");
    // Three messages queued, one wake: all of them to both.
    let messages = *b"\x84\x09\x03\x74\x84\x09\x03\x75\x82\x3e\x00\x00";
    OpenOptions::new().write(true).open(&device).unwrap().write_all(&messages).unwrap();
    holder.child.stdin.as_mut().unwrap().write_all(b"!").unwrap();
    for reader in [&mut one, &mut two] {
        reader.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut got = [0; 12];
        reader.read_exact(&mut got).unwrap();
        assert_eq!(got, messages);
    }
    sleep(Duration::from_millis(100));
    drop(one);
    holder.says("a reader detached (1 left)");

    // SIGTERM ends the wait at once, and the device is let go.
    let asked = Instant::now();
    assert!(Command::new("kill").arg(holder.child.id().to_string()).status().unwrap().success());
    holder.says(&format!("released {device}"));
    assert!(asked.elapsed() < Duration::from_secs(1), "promptly");
    holder.ends(0);
    assert!(!std::path::Path::new(&socket).exists());

    // While another process (this one) has the device open, it is never opened. /proc says who, so Linux only.
    if cfg!(target_os = "linux") {
        let open = OpenOptions::new().read(true).write(true).open(&device).unwrap();
        let refused = Holder::start(&device, &socket);
        refused.says(&format!("process {} holds {device}; not opening it (a second open can crash the kernel)", std::process::id()));
        refused.ends(1);
        drop(open);
    }
    the_eight_readers(&device, &socket);
    the_handover(&device, &socket);
    std::fs::remove_file(&device).unwrap();
    println!("the panel holder as a process: ok");
}
