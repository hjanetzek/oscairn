// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The panel holder as a process of its own, as oscairn-panel-holder runs it: its signals (SIGTERM
// stops it, a reader attaching or going wakes it by SIGIO) and, on Linux, the takeover guard. The
// same cases ../../tests/panel_reader.cpp runs on the C++ holder. The device is a named pipe of
// messages; standard input is the doorbell the seam's wait reads a byte of, as the driver's ioctl
// waits. No test harness (Cargo.toml): the holder must be its process's main thread, for the
// signals to reach its wait.

use oscairn_fantom_link::{hold_panel, PanelDevice};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::mem::ManuallyDrop;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{FromRawFd, IntoRawFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread::sleep;
use std::time::{Duration, Instant};

const NONBLOCK: i32 = if cfg!(target_os = "linux") { 0o4000 } else { 4 };

/// The child: holds `device` until it is stopped, its log on standard error.
fn hold(device: &str, socket: &str) -> i32 {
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
    hold_panel(device, socket, |line| eprintln!("{line}"), PanelDevice { open: Some(Box::new(open)), wait: Some(Box::new(wait)), patience: 300 })
}

struct Holder {
    child: Child,
    log: Receiver<String>,
}

impl Holder {
    fn start(device: &str, socket: &str) -> Holder {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["hold", device, socket])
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

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if let [_, mode, device, socket] = &arguments[..] {
        if mode == "hold" {
            std::process::exit(hold(device, socket));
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
    std::fs::remove_file(&device).unwrap();
    println!("the panel holder as a process: ok");
}
