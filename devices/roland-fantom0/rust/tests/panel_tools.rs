// SPDX-License-Identifier: AGPL-3.0-or-later
//
// oscairn-panel-dump and oscairn-panel-holder (../src/bin) as programs: their usage, refusals, exit
// statuses and output, the dump against a stand-in holder's socket. No device: the holder is given
// a plain file, whose wait fails as anything's that is not Roland's driver does. The dump against
// the C++ holder is ../../tests/panel_reader.cpp; the holder's loop is panel_holder.rs and
// panel_holder_process.rs.

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const DUMP: &str = env!("CARGO_BIN_EXE_oscairn-panel-dump");
const HOLDER: &str = env!("CARGO_BIN_EXE_oscairn-panel-holder");
const MAP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../panels/fantom-07.json");

/// A path of this test's own, short enough for a socket's name.
fn path(name: &str) -> PathBuf {
    let path = PathBuf::from(format!("/tmp/oscairn-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn run(program: &str, arguments: &[&str]) -> (i32, String, String) {
    text(Command::new(program).args(arguments).output().expect("runs"))
}

fn text(out: Output) -> (i32, String, String) {
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn a_wrong_usage_is_refused() {
    for arguments in [&[][..], &[MAP, "--socket"], &[MAP, "--other", "1"], &[MAP, "--seconds", "1", "x"]] {
        assert_eq!(run(DUMP, arguments), (2, String::new(), "usage: oscairn-panel-dump MAP [--socket NAME] [--seconds N]\n".into()), "{arguments:?}");
    }
    for arguments in [&[][..], &["a", "b"], &["a", "--socket"], &["a", "--other", "b"], &["a", "--socket", "b", "c"], &["--take-over"]] {
        assert_eq!(run(HOLDER, arguments), (2, String::new(), "usage: oscairn-panel-holder DEVICE [--socket NAME] [--take-over]\n".into()), "{arguments:?}");
    }
    use std::os::unix::ffi::OsStrExt;
    let out = Command::new(HOLDER).arg(std::ffi::OsStr::from_bytes(b"/dev/\xff")).output().expect("runs");
    assert_eq!(text(out).0, 2, "a device whose name is not UTF-8");
}

#[test]
fn the_dump_refuses_without_a_map_or_a_holder() {
    let (status, _, error) = run(DUMP, &["/no/such/map"]);
    assert!(status == 2 && error.starts_with("oscairn-panel-dump: cannot read the panel map /no/such/map: "), "{status} {error}");
    let bad = path("dump-bad-map");
    std::fs::write(&bad, "{").unwrap();
    assert_eq!(run(DUMP, &[bad.to_str().unwrap()]), (2, String::new(), "oscairn-panel-dump: panel map: not valid JSON\n".into()));
    std::fs::remove_file(bad).unwrap();
    let none = path("dump-no-holder");
    let none = none.to_str().unwrap();
    let error = format!("oscairn-panel-dump: no panel holder at {none}; start oscairn-panel-holder first (docs/fantom-0.md, \"The panel holder\")\n");
    assert_eq!(run(DUMP, &[MAP, "--socket", none]), (1, String::new(), error));
}

/// The dump attached to a holder that sends `bytes` and keeps the connection; ended by SIGTERM once
/// `lines` lines are out.
fn dump(name: &str, bytes: &[u8], lines: usize) -> (i32, String, String) {
    let socket = path(name);
    let holder = UnixListener::bind(&socket).unwrap();
    let mut child = Command::new(DUMP).arg(MAP).arg("--socket").arg(&socket).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("runs");
    let (mut reader, _) = holder.accept().unwrap();
    reader.write_all(bytes).unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut out = Vec::new();
    while out.iter().filter(|&&b| b == b'\n').count() < lines {
        let mut byte = [0];
        assert_eq!(stdout.read(&mut byte).unwrap(), 1, "the dump goes on: {}", String::from_utf8_lossy(&out));
        out.push(byte[0]);
    }
    assert!(Command::new("kill").arg(child.id().to_string()).status().unwrap().success());
    stdout.read_to_end(&mut out).unwrap();
    std::fs::remove_file(socket).unwrap();
    let (status, _, error) = text(child.wait_with_output().unwrap());
    (status, String::from_utf8(out).unwrap(), error)
}

#[test]
fn the_dump_prints_each_message_then_the_table() {
    // As the C++ dump printed the same bytes. Fader 1 at 500 and 20, a dial's turn back, a kind the map does not know, a byte outside any message, a message cut short.
    let bytes = [0x84, 9, 12, 116, 0x84, 9, 0, 20, 0x83, 6, 120, 15, 0x9f, 1, 2, 3, 0x55, 0x84, 9, 0x82, 0x7f, 7, 0];
    let (status, out, error) = dump("dump", &bytes, 5);
    assert_eq!((status, error.as_str()), (0, ""));
    assert_eq!(
        out,
        "\
84 09 0c 74  analog    id 9     value 500    fader:1
84 09 00 14  analog    id 9     value 20     fader:1
83 06 78 0f  encoder   id 6     value -1     data
9f 01 02 03  unknown   id 0     value 0      -
82 7f 07 00  switchOn  id 1023  value 128    -

kind       id     count   low     high    control
unknown    0      1       0       0       -
encoder    6      1       -1      -1      data
analog     9      2       20      500     fader:1
switchOn   1023   1       128     128     -
"
    );
}

#[test]
fn the_dump_ends_with_the_program_it_is_piped_to() {
    let socket = path("dump-pipe");
    let holder = UnixListener::bind(&socket).unwrap();
    let mut child = Command::new(DUMP).arg(MAP).arg("--socket").arg(&socket).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("runs");
    let (mut reader, _) = holder.accept().unwrap();
    drop(child.stdout.take());
    for _ in 0..500 {
        // Again each time: another test's program being started may hold the pipe's end for a moment.
        let _ = reader.write_all(&[0x84, 9, 12, 116]);
        if let Some(status) = child.try_wait().unwrap() {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(status.signal(), Some(13), "SIGPIPE, as any program's");
            std::fs::remove_file(socket).unwrap();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    panic!("the dump did not end");
}

#[test]
fn the_holder_ends_on_a_device_that_is_not_the_panel() {
    let (device, socket) = (path("holder-device"), path("holder-socket"));
    let (device, socket) = (device.to_str().unwrap(), socket.to_str().unwrap());
    let lines = |error: &str| -> Vec<String> {
        // "2026-11-12 21:04:05 oscairn-panel-holder: ..."
        let line = |l: &str| {
            let (when, what) = l.split_at(19);
            assert!(when.bytes().enumerate().all(|(i, b)| [b'-', b' ', b':'].contains(&b) == [4, 7, 10, 13, 16].contains(&i)), "a time: {l}");
            what.strip_prefix(" oscairn-panel-holder: ").unwrap_or_else(|| panic!("{l}")).to_string()
        };
        error.lines().map(line).collect()
    };
    let (status, out, error) = run(HOLDER, &[device, "--socket", socket]);
    assert_eq!((status, out.as_str()), (1, ""));
    assert_eq!(lines(&error), [format!("cannot open {device}: No such file or directory")]);

    std::fs::write(device, "").unwrap();
    let (status, _, error) = run(HOLDER, &[device, "--socket", socket]);
    let lines = lines(&error);
    assert_eq!(status, 1, "{error}");
    assert_eq!(lines[0], format!("holding {device}; readers attach at {socket}")); // oscairn-fantom-start waits for this line
    assert!(lines[1].starts_with(&format!("waiting on {device}: ")), "{error}");
    assert_eq!(lines[2..], [format!("released {device}")]);
    assert!(!std::path::Path::new(socket).exists());
    std::fs::remove_file(device).unwrap();
}

/// While another process (this one) has the device open the holder waits, two seconds, and gives up
/// without opening it; meanwhile signal 42 (docs/fantom-0.md, "Signal 42") does not end it.
#[test]
#[cfg(target_os = "linux")]
fn the_holder_waits_for_a_held_device_and_ignores_signal_42() {
    let (device, socket) = (path("held-device"), path("held-socket"));
    let held = std::fs::File::create(&device).unwrap();
    let child = Command::new(HOLDER).arg(&device).arg("--socket").arg(&socket).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("runs");
    std::thread::sleep(Duration::from_millis(500));
    assert!(Command::new("kill").args(["-42", &child.id().to_string()]).status().unwrap().success());
    let (status, _, error) = text(child.wait_with_output().unwrap());
    drop(held);
    std::fs::remove_file(&device).unwrap();
    let refusal = format!("process {} holds {}; not opening it (a second open can crash the kernel)\n", std::process::id(), device.display());
    assert!(status == 1 && error.ends_with(&refusal) && error.lines().count() == 1, "{status} {error}");
}
