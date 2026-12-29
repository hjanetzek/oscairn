// SPDX-License-Identifier: AGPL-3.0-or-later
#![allow(clippy::indexing_slicing)]
//! parts.state, parts.add's `stateFile` and parts.loadState (RFC jack-audio-and-midi, draft: a zynthian chain per Oscairn
//! part): a part written alone as a Sound, packed into a file of its own, and played again from it in a new part (with its
//! own ports or not) or in place of another part's chain, in no library; a file from outside refused whole, nothing added.
//! The pool of part ports is a fake that records what it is asked, as in part_ports.rs. Its own test binary: the data and
//! temporary folders are the process's.
mod common;
use common::*;
use oscairn_control::json::{self, Value};
use oscairn_control::session::{OpenedPorts, PartInput, PartPortNames, PartPorts};
use oscairn_control::{JsonRpc, Session};
use oscairn_engine_core::graph::Port;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PRESSURE: u32 = 3; // the Basic Synth's
const SLOTS: usize = 4;
const FIRST_PORT: u32 = 100;

/// The system's temporary folder in the test's own (TMPDIR), where the states' folders are made, given back when dropped.
struct Temporary(PathBuf, Option<String>);
impl Temporary {
    fn new(home: &Home) -> Res<Temporary> {
        let folder = home.0.join("tmp");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let was = std::env::var("TMPDIR").ok();
        fixture_env("TMPDIR", Some(&folder.to_string_lossy()));
        Ok(Temporary(folder, was))
    }
    /// The folders of the moment the Session made in it.
    fn folders(&self) -> usize {
        std::fs::read_dir(&self.0).map(|list| list.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with(".oscairn-state-")).count()).unwrap_or(0)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        fixture_env("TMPDIR", self.1.as_deref());
    }
}

/// A pool of SLOTS slots, slot n's output graph output port FIRST_PORT + n, recording what it is asked.
struct Fake(Arc<Mutex<Vec<String>>>);
impl PartPorts for Fake {
    fn slots(&self) -> usize {
        SLOTS
    }
    fn open(&mut self, slot: usize, names: &PartPortNames) -> Result<OpenedPorts, String> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("open {slot}"));
        Ok(OpenedPorts {
            output: (!names.outputs[0].is_empty()).then_some(FIRST_PORT + slot as u32),
            midi_in: (!names.midi_in.is_empty()).then(|| format!("oscairn:{}", names.midi_in)),
        })
    }
    fn close(&mut self, slot: usize) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("close {slot}"));
    }
}
fn rig() -> Res<(Rig, Arc<Mutex<Vec<String>>>)> {
    let folders = session(FRAMES)?.bundled_plugins().to_vec();
    let outputs = std::iter::once(0).chain((0..SLOTS as u32).map(|n| FIRST_PORT + n)).map(|id| Port { id, channels: 2 }).collect();
    let mut s = Session::with_layout(48000.0, FRAMES as u32, vec![Port { id: 0, channels: 2 }], outputs)?;
    s.set_bundled_plugins(folders);
    let audio = s.take_audio().ok_or("no audio half")?;
    let log = Arc::new(Mutex::new(Vec::new()));
    s.set_part_ports(Some(Box::new(Fake(log.clone()))));
    Ok((Rig { audio, s }, log))
}
/// What the pool was asked since the last look.
fn calls(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    std::mem::take(&mut *log.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}
const JACK: &str = r#"{"midiIn":"lead_in","outputs":["lead_l","lead_r"]}"#;

fn reply(rpc: &mut JsonRpc, s: &mut Session, method: &str, params: &str) -> Res<Value> {
    let text = ask(rpc, s, method, params);
    json::parse(text.as_bytes()).ok_or_else(|| format!("{method}: {text}"))
}
fn ok(rpc: &mut JsonRpc, s: &mut Session, method: &str, params: &str) -> Res<Value> {
    let r = reply(rpc, s, method, params)?;
    r.member("result").cloned().ok_or_else(|| format!("{method} {params}: {r:?}"))
}
/// The error code of a reply, or none.
fn code(v: &Value) -> Option<String> {
    match v.member("error").and_then(|e| e.member("code")) {
        Some(Value::Number(n)) => Some(n.clone()),
        _ => None,
    }
}
fn word(v: &Value, key: &str) -> Option<String> {
    match v.member(key) {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}
fn the_part(s: &Session, id: u32) -> Res<oscairn_control::session::Part> {
    s.parts().iter().find(|p| p.id == id).cloned().ok_or_else(|| format!("no part {id}"))
}
/// The Pressure of the synth a part plays.
fn pressure(s: &Session, part: u32) -> Res<f64> {
    let node = *the_part(s, part)?.chain.first().ok_or("the part plays nothing")?;
    s.parameter(node, PRESSURE)
}
/// The part's own controls, by name and value.
fn controls(s: &Session, part: u32) -> Vec<(String, f64)> {
    s.macros().iter().filter(|m| m.part == part).map(|m| (m.name.clone(), (m.value * 1000.0).round() / 1000.0)).collect()
}
/// Every file under `root`, by path.
fn files(root: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                all.push(e.path());
            }
        }
    }
    all.sort();
    all
}
fn quoted(path: &Path) -> String {
    json::quote(&path.to_string_lossy())
}
/// A part "Keys" playing the synth at Pressure 0.75, with a control of its own, "Tone" at 0.3.
fn keys(s: &mut Rig, synth: &str) -> Res<u32> {
    let part = s.add_part("Keys", PartInput::default(), None)?;
    let node = s.add("synth", synth, "")?;
    s.insert_into_part(part, 0, node, Default::default())?;
    s.commit()?;
    s.set_parameter(node, PRESSURE, 0.75)?;
    let tone = s.add_macro("Tone", part)?;
    s.set_macro(tone, 0.3)?;
    blocks(s, FRAMES, 4)?;
    Ok(part)
}

/// A part taken alone as a Sound and played again: in a new part after it was removed, by its own name or another, with
/// its own ports too, and in place of another part's chain, whose input, output, level and ports stay. Its parameter and
/// control come back each time; taking it changes nothing of what is open and writes no library item; the folder unpacked
/// goes once the Sound is read, and what was read stays (saved and opened again, undone and done again).
#[test]
fn a_part_state_round_trips() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("part-state")?;
    let tmp = Temporary::new(&home)?;
    let [synth] = bundle(&home, [synth])?;
    place("", 0);
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    let part = keys(&mut s, &synth)?;
    let data = home.0.join("home");
    let (unsaved, before) = (s.performance_info().unsaved, files(&data));
    let file = home.0.join("keys.ospf");
    let got = ok(&mut rpc, &mut s, "parts.state", &format!(r#"{{"part":{part},"file":{}}}"#, quoted(&file)))?;
    let size = std::fs::metadata(&file).map_err(|e| e.to_string())?.len();
    assert_eq!(word(&got, "file").as_deref(), Some(&*file.to_string_lossy()));
    assert_eq!((number(&got, "bytes")?, number(&got, "part")?, word(&got, "name")), (size as f64, f64::from(part), Some("Keys".into())));
    assert_eq!((s.performance_info().unsaved, files(&data)), (unsaved, before), "nothing of what is open changed, no library item");
    assert_eq!((the_part(&s, part)?.name, the_part(&s, part)?.chain.len()), ("Keys".into(), 1));
    assert_eq!(tmp.folders(), 0, "the Sound written is gone once packed");
    let again = reply(&mut rpc, &mut s, "parts.state", &format!(r#"{{"part":{part},"file":{}}}"#, quoted(&file)))?;
    assert_eq!(code(&again).as_deref(), Some("-32005"), "a file already there is refused: {again:?}");
    assert_eq!(std::fs::metadata(&file).map_err(|e| e.to_string())?.len(), size, "and not written over");

    s.remove_part(part)?;
    s.commit()?;
    let added = number(&ok(&mut rpc, &mut s, "parts.add", &format!(r#"{{"stateFile":{}}}"#, quoted(&file)))?, "part")? as u32;
    blocks(&mut s, FRAMES, 4)?;
    assert_eq!(the_part(&s, added)?.name, "Keys", "the Sound's name");
    assert!((pressure(&s, added)? - 0.75).abs() < 1e-6, "{}", pressure(&s, added)?);
    assert_eq!(controls(&s, added), [("Tone".to_owned(), 0.3)], "its control is back");
    assert_eq!(tmp.folders(), 0, "the folder unpacked goes once the Sound is read");

    let lead = ok(&mut rpc, &mut s, "parts.add", &format!(r#"{{"name":"Lead","jack":{JACK},"stateFile":{}}}"#, quoted(&file)))?;
    let lead_id = number(&lead, "part")? as u32;
    blocks(&mut s, FRAMES, 4)?;
    let port = number(lead.member("jack").ok_or("no jack in the reply")?, "port")? as u32;
    assert_eq!(calls(&log), ["open 0"]);
    let lead_part = the_part(&s, lead_id)?;
    assert_eq!((lead_part.name.as_str(), lead_part.output, port), ("Lead", FIRST_PORT, FIRST_PORT), "its name and its own port");
    assert!((pressure(&s, lead_id)? - 0.75).abs() < 1e-6 && controls(&s, lead_id) == [("Tone".to_owned(), 0.3)]);

    // In place of another part's chain: its input, output, level and own ports stay.
    let bass = number(&ok(&mut rpc, &mut s, "parts.add", &format!(r#"{{"name":"Bass","jack":{}}}"#, JACK.replace("lead", "bass")))?, "part")? as u32;
    s.set_part_level(bass, 0.4, false)?;
    let echo = s.add_macro("Echo", bass)?;
    s.set_macro(echo, 0.5)?;
    s.commit()?;
    calls(&log);
    let was = the_part(&s, bass)?;
    assert!(was.chain.is_empty());
    let loaded = ok(&mut rpc, &mut s, "parts.loadState", &format!(r#"{{"part":{bass},"stateFile":{}}}"#, quoted(&file)))?;
    assert!(matches!(loaded.member("accepted"), Some(Value::Bool(true))), "{loaded:?}");
    blocks(&mut s, FRAMES, 4)?;
    let now = the_part(&s, bass)?;
    assert_eq!((now.input.devices, now.output, now.bus, now.level), (was.input.devices, was.output, was.bus, was.level), "the part's input, output and level stay");
    assert!(calls(&log).is_empty(), "its ports stay");
    assert!((pressure(&s, bass)? - 0.75).abs() < 1e-6, "{}", pressure(&s, bass)?);
    assert_eq!(controls(&s, bass), [("Tone".to_owned(), 0.3)], "its own control replaced by the Sound's");
    assert_eq!(tmp.folders(), 0);

    // What was read is held: undone and done again, saved and opened again, with the folder long gone.
    assert!(s.undo()? && the_part(&s, bass)?.chain.is_empty(), "undone");
    assert!(s.redo()?, "done again");
    blocks(&mut s, FRAMES, 4)?;
    assert!((pressure(&s, bass)? - 0.75).abs() < 1e-6);
    let saved = home.path("Saved");
    s.save_performance(&saved)?;
    s.load_performance(&saved, true)?;
    blocks(&mut s, FRAMES, 4)?;
    let lead = s.parts().iter().find(|p| p.name == "Lead").map(|p| p.id).ok_or("no Lead")?;
    assert!((pressure(&s, lead)? - 0.75).abs() < 1e-6, "saved and opened afresh: {}", pressure(&s, lead)?);
    Ok(())
}

/// A part's state from outside is refused whole: no such file, another kind of file, a path out of its folder, cut short,
/// a Performance's state, a Sound that does not read. parts.add adds no part and leaves no ports open; parts.loadState
/// leaves the part as it plays; no folder of the moment is left, nothing is written outside.
#[test]
fn hostile_part_states_are_refused_with_nothing_added() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("part-state-hostile")?;
    let tmp = Temporary::new(&home)?;
    let [synth] = bundle(&home, [synth])?;
    place("", 0);
    let (mut s, log) = rig()?;
    let mut rpc = JsonRpc::new();
    let part = keys(&mut s, &synth)?;
    let good = home.0.join("keys.ospf");
    ok(&mut rpc, &mut s, "parts.state", &format!(r#"{{"part":{part},"file":{}}}"#, quoted(&good)))?;
    let whole = std::fs::read(&good).map_err(|e| e.to_string())?;
    let performance = home.0.join("performance.ospf");
    ok(&mut rpc, &mut s, "performance.state", &format!(r#"{{"file":{}}}"#, quoted(&performance)))?;
    let pack = |files: &[(&str, &[u8])]| {
        let mut out = b"OSPF".to_vec();
        out.extend(1u32.to_le_bytes());
        out.extend((files.len() as u32).to_le_bytes());
        for (path, bytes) in files {
            out.extend((path.len() as u32).to_le_bytes());
            out.extend(path.as_bytes());
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend(*bytes);
        }
        out
    };
    let cases: Vec<(&str, Option<Vec<u8>>, &str)> = vec![
        ("no such file", None, "cannot open"),
        ("another kind", Some(b"OSPX not a state".to_vec()), "no state header"),
        ("a path up", Some(pack(&[("sound.json", b"{}"), ("../escaped", b"x")])), "outside its folder"),
        ("cut short", Some(whole[..whole.len() - 5].to_vec()), "ends early"),
        ("a Performance's state", Some(std::fs::read(&performance).map_err(|e| e.to_string())?), "no sound.json"),
        ("a Sound that does not read", Some(pack(&[("sound.json", b"{\"format\":")])), ""),
    ];
    let parts = s.parts().len();
    for (what, bytes, says) in cases {
        let file = home.0.join(format!("{}.ospf", what.replace(' ', "-")));
        if let Some(bytes) = &bytes {
            std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        }
        for params in [format!(r#"{{"stateFile":{}}}"#, quoted(&file)), format!(r#"{{"name":"Lead","jack":{JACK},"stateFile":{}}}"#, quoted(&file))] {
            let r = reply(&mut rpc, &mut s, "parts.add", &params)?;
            assert_eq!(code(&r).as_deref(), Some("-32005"), "{what}: refused: {r:?}");
            let message = r.member("error").and_then(|e| word(e, "message")).unwrap_or_default();
            assert!(message.contains(says), "{what}: {message}");
            assert_eq!(s.parts().len(), parts, "{what}: no part added");
            let asked = calls(&log);
            assert!(asked.iter().filter(|c| c.starts_with("open")).count() == asked.iter().filter(|c| c.starts_with("close")).count(), "{what}: no ports left open: {asked:?}");
        }
        let r = reply(&mut rpc, &mut s, "parts.loadState", &format!(r#"{{"part":{part},"stateFile":{}}}"#, quoted(&file)))?;
        assert_eq!(code(&r).as_deref(), Some("-32005"), "{what}: parts.loadState refused: {r:?}");
        assert!((pressure(&s, part)? - 0.75).abs() < 1e-6 && controls(&s, part) == [("Tone".to_owned(), 0.3)], "{what}: the part plays as it did");
        assert_eq!(tmp.folders(), 0, "{what}: no folder left");
        assert!(!tmp.0.join("escaped").exists(), "{what}: nothing written outside");
    }
    let r = reply(&mut rpc, &mut s, "parts.loadState", &format!(r#"{{"part":999,"stateFile":{}}}"#, quoted(&good)))?;
    assert_eq!(code(&r).as_deref(), Some("-32005"), "no such part: {r:?}");
    Ok(())
}

/// The shapes: parts.state needs its file, parts.add's jack is not with an input or output, a part's state goes to no app,
/// and session.hello names both methods.
#[test]
fn part_state_shapes() -> Res {
    let home = Home::new("part-state-shapes")?;
    let _tmp = Temporary::new(&home)?;
    let (mut s, _log) = rig()?;
    let mut rpc = JsonRpc::new();
    let part = s.add_part("Keys", PartInput::default(), None)?;
    s.commit()?;
    let file = home.0.join("empty.ospf");
    for (method, params) in [
        ("parts.state", format!(r#"{{"part":{part}}}"#)),
        ("parts.state", format!(r#"{{"part":{part},"file":1}}"#)),
        ("parts.add", format!(r#"{{"jack":{JACK},"output":0,"stateFile":{}}}"#, quoted(&file))),
        ("parts.loadState", format!(r#"{{"part":{part}}}"#)),
        ("parts.loadState", format!(r#"{{"part":{part},"stateFile":{},"x":1}}"#, quoted(&file))),
    ] {
        let r = reply(&mut rpc, &mut s, method, &params)?;
        assert_eq!(code(&r).as_deref(), Some("-32602"), "{method} {params}: {r:?}");
    }
    let empty = ok(&mut rpc, &mut s, "parts.state", &format!(r#"{{"part":{part},"file":{}}}"#, quoted(&file)))?;
    assert_eq!(word(&empty, "name").as_deref(), Some("Keys"), "an empty part has a state too");
    let mut app = JsonRpc::new();
    app.restrict(u32::MAX);
    let other = home.0.join("other.ospf");
    for (method, params) in [
        ("parts.state", format!(r#"{{"part":{part},"file":{}}}"#, quoted(&other))),
        ("parts.loadState", format!(r#"{{"part":{part},"stateFile":{}}}"#, quoted(&file))),
        ("parts.add", format!(r#"{{"stateFile":{}}}"#, quoted(&file))),
        ("performance.load", format!(r#"{{"stateFile":{}}}"#, quoted(&file))),
    ] {
        let r = reply(&mut app, &mut s, method, &params)?;
        assert_eq!(code(&r).as_deref(), Some("-32008"), "{method} from an app: {r:?}");
    }
    assert!(!other.exists(), "an app wrote nothing");
    let hello = ask(&mut rpc, &mut s, "session.hello", "{}");
    assert!(hello.contains(r#""parts.state""#) && hello.contains(r#""parts.loadState""#), "{hello}");
    Ok(())
}
