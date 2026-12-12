// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-replay-rust (RFC 0049 step 4): the Rust control layer driven in process from a
//! transcript's requests and host lines, as core/control/tests/replay.cpp drives the C++ one; what
//! it answers is recorded through OSCAIRN_TRANSCRIPT, which replay.py sets and then compares.
//!   oscairn-replay-rust [--fixture KEY=PATH]... TRANSCRIPT|-
//! With "-" the lines come from stdin and each answer also goes to stdout, one line per line that
//! has one. Host lines the Rust Session cannot do yet (repeat, env) stop the replay with an error.

use oscairn_control::session::SessionAudio;
use oscairn_control::{transcript::mark, JsonRpc, Session};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::Path;

/// A path inside a JSON string.
fn escaped(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// A path as `std::filesystem::path::generic_string` writes it.
fn generic(path: &Path) -> String {
    let s = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s
    }
}

#[derive(Default)]
struct Replay {
    fixtures: BTreeMap<String, String>, // KEY: its path, written "<KEY>" in the transcript
    session: Option<Session>,
    audio: Option<SessionAudio>,
    clients: BTreeMap<u32, JsonRpc>,
    live: bool,
}

impl Replay {
    fn answer(&self, line: &str) {
        if self.live {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        }
    }
    fn expand(&self, line: &[u8], json: bool) -> Vec<u8> {
        let mut line = line.to_vec();
        for (key, path) in &self.fixtures {
            let (from, to) = (format!("<{key}>").into_bytes(), if json { escaped(path) } else { path.clone() }.into_bytes());
            while let Some(at) = line.windows(from.len()).position(|w| w == from.as_slice()) {
                line.splice(at..at + from.len(), to.iter().copied());
            }
        }
        line
    }
    /// The session and client `n`, made at its first line.
    fn client(&mut self, n: u32) -> Result<(&mut Session, &mut JsonRpc), String> {
        let session = self.session.as_mut().ok_or("no '! session' line before this one")?;
        Ok((session, self.clients.entry(n).or_default()))
    }
    /// `blocks` blocks of `length` frames, each between two control ticks: whether all were silent, and an FNV-1a hash
    /// of their samples' bits, left then right, block by block.
    fn render(&mut self, blocks: u32, length: u32) -> Result<(), String> {
        let (Some(session), Some(audio)) = (self.session.as_mut(), self.audio.as_mut()) else { return Err("no '! session' line before this one".into()) };
        if length == 0 || length > session.frames {
            return Err("render: frames beyond the session's block".into());
        }
        let (mut left, mut right) = (vec![0f32; length as usize], vec![0f32; length as usize]);
        let mut hash: u64 = 1_469_598_103_934_665_603; // as the C++ driver starts it (FNV-1a's basis, its last digit left out)
        let mut silent = true;
        for _ in 0..blocks {
            session.service();
            if !audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], length) {
                return Err("render failed".into());
            }
            session.service();
            for x in left.iter().chain(&right) {
                silent = silent && x.abs() <= 1e-6;
                for b in x.to_bits().to_le_bytes() {
                    hash = (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
        }
        let reply = format!(r#"{{"silent":{silent},"hash":"{hash:016x}"}}"#);
        mark(format!("< {reply}").as_bytes());
        self.answer(&reply);
        Ok(())
    }
    fn line(&mut self, text: &[u8]) -> Result<(), String> {
        if text.is_empty() || text.first() == Some(&b'#') {
            mark(text);
            return Ok(());
        }
        let at = text.iter().take_while(|c| c.is_ascii_digit()).count();
        let n = if at > 0 { std::str::from_utf8(text.get(..at).unwrap_or_default()).ok().and_then(|d| d.parse().ok()).ok_or("bad client number")? } else { 1 };
        let tag = *text.get(at).ok_or("no tag")?;
        let rest = text.get(at + 2..).unwrap_or_default();
        match tag {
            b'<' => return Ok(()), // what was answered then; replay.py compares
            b'>' => {
                let message = self.expand(rest, true);
                let (session, client) = self.client(n)?;
                let reply = client.dispatch(session, &message).unwrap_or_default();
                self.answer(&reply);
                return Ok(());
            }
            b'!' => {}
            _ => return Err("unknown tag".into()),
        }
        let rest = String::from_utf8_lossy(rest).into_owned();
        let mut words = rest.split_whitespace();
        match words.next().unwrap_or_default() {
            "poll" => {
                let now = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                let (session, client) = self.client(n)?;
                let list = client.notifications(session, now);
                self.answer(&format!("[{}]", list.join(",")));
            }
            "restrict" => {
                let bits = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                self.client(n)?.1.restrict(bits);
            }
            "fixture" => {
                let key = words.next().unwrap_or_default();
                if key == "data" {
                    return Ok(()); // this run's own, marked at the start
                }
                let path = self.fixtures.get(key).ok_or_else(|| format!("no --fixture {key}=PATH given"))?;
                mark(format!("! fixture {key} {path}").as_bytes());
            }
            "session" => {
                let rate: f64 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
                let frames: u32 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                if self.session.is_some() || rate <= 0.0 || frames == 0 {
                    return Err("one session, with a rate and a block size".into());
                }
                let mut session = Session::new(rate, frames)?;
                self.audio = session.take_audio();
                self.session = Some(session);
                mark(text);
            }
            "startup" => {
                // As an engine starts: a node played from the notes in, into the output, committed.
                let line = String::from_utf8_lossy(&self.expand(text.get(2..).unwrap_or_default(), false)).into_owned();
                let (name, path) = line.get(8..).and_then(|rest| rest.split_once(' ')).ok_or("startup NAME PATH")?;
                let session = self.session.as_mut().ok_or("no '! session' line before this one")?;
                let node = session.add(name, path)?;
                session.connect_notes(oscairn_control::session::GRAPH_INPUT, node)?;
                session.connect_audio(node, oscairn_control::session::GRAPH_OUTPUT)?;
                session.commit()?;
                mark(format!("! {line}").as_bytes());
            }
            "render" => {
                let blocks: u32 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                let length: u32 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                mark(text);
                self.render(blocks, length)?;
            }
            _ => return Err("unknown host line".into()),
        }
        Ok(())
    }
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let mut r = Replay::default();
    let mut from = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--fixture" {
            let Some(f) = args.next() else { return 2 };
            let Some((key, path)) = f.split_once('=') else { return 2 };
            r.fixtures.insert(key.to_owned(), generic(Path::new(path)));
        } else if from.is_none() {
            from = Some(a);
        } else {
            return 2;
        }
    }
    let Some(from) = from else {
        eprintln!("usage: oscairn-replay-rust [--fixture KEY=PATH]... TRANSCRIPT|-");
        return 2;
    };
    // A data folder of the run's own, so a transcript never sees the user's: <data>.
    let data = std::env::temp_dir().join(format!("oscairn-replay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    if std::fs::create_dir_all(&data).is_err() {
        eprintln!("cannot make {}", data.display());
        return 2;
    }
    std::env::set_var("OSCAIRN_DATA_HOME", &data);
    let data_path = generic(&data);
    mark(format!("! fixture data {data_path}").as_bytes());
    r.fixtures.insert("data".into(), data_path);
    r.live = from == "-";
    let input: Box<dyn BufRead> = if r.live {
        Box::new(std::io::stdin().lock())
    } else {
        match std::fs::File::open(&from) {
            Ok(f) => Box::new(std::io::BufReader::new(f)),
            Err(_) => {
                eprintln!("cannot read {from}");
                return 2;
            }
        }
    };
    let mut status = 0;
    for (number, text) in input.split(b'\n').enumerate() {
        let Ok(text) = text else { break };
        if let Err(e) = r.line(&text) {
            eprintln!("{from}:{}: {e}", number + 1);
            status = 1;
            break;
        }
    }
    r.clients.clear();
    r.audio = None;
    r.session = None;
    let _ = std::fs::remove_dir_all(&data);
    status
}
