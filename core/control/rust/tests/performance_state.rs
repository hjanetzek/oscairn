// SPDX-License-Identifier: AGPL-3.0-or-later
//! performance.state and performance.load's `state`: the open Performance as one text a host keeps in a file of its own (a
//! zynthian snapshot), and opened again from it, neither remembered nor reloadable; a text from outside refused whole, the
//! playing Performance as it was. Its own test binary: the data and temporary folders are the process's.
mod common;
use common::*;
use oscairn_control::json::{self, Value};
use oscairn_control::session::{GRAPH_INPUT, GRAPH_OUTPUT, MAX_STATE_FILES, MAX_STATE_TEXT};
use oscairn_control::{JsonRpc, Session};
use std::path::{Path, PathBuf};

const BLOCK: usize = 512;
const PRESSURE: u32 = 3; // the Basic Synth's

/// The system's temporary folder in the test's own (TMPDIR), where the states' folders are made, given back when dropped.
struct Temporary(PathBuf, Option<String>);
impl Temporary {
    fn new(home: &Home) -> Res<Temporary> {
        let folder = home.0.join("tmp");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let was = std::env::var("TMPDIR").ok();
        fixture_env("TMPDIR", Some(&folder.to_string_lossy()));
        assert_eq!(std::env::temp_dir(), folder, "the temporary folder is the test's");
        Ok(Temporary(folder, was))
    }
    /// The folders of the moment the Session made in it, a state's among them.
    fn folders(&self) -> usize {
        std::fs::read_dir(&self.0).map(|list| list.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with(".oscairn-state-")).count()).unwrap_or(0)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        fixture_env("TMPDIR", self.1.as_deref());
    }
}

fn instrument(s: &mut Rig, synth: &str) -> Res<u32> {
    let id = s.add("synth", synth, "")?;
    s.connect_notes(GRAPH_INPUT, id)?;
    s.connect_audio(id, GRAPH_OUTPUT)?;
    s.commit()?;
    Ok(id)
}
fn pressure(s: &Session) -> Res<f64> {
    s.parameter(node(s, "synth")?, PRESSURE)
}
fn reply(rpc: &mut JsonRpc, s: &mut Session, method: &str, params: &str) -> Res<Value> {
    let text = ask(rpc, s, method, params);
    json::parse(text.as_bytes()).ok_or_else(|| format!("{method}: {text}"))
}
fn word(v: &Value, key: &str) -> Res<String> {
    match v.member(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(format!("no {key} in {}", shown(v))),
    }
}
/// The error code of a reply, or none.
fn code(v: &Value) -> Option<String> {
    match v.member("error").and_then(|e| e.member("code")) {
        Some(Value::Number(n)) => Some(n.clone()),
        _ => None,
    }
}
/// performance.state's reply: its text, and it checked to name what is open.
fn state(rpc: &mut JsonRpc, s: &mut Session) -> Res<String> {
    let r = reply(rpc, s, "performance.state", "{}")?;
    let got = r.member("result").ok_or_else(|| format!("performance.state: {}", shown(&r)))?;
    let info = s.performance_info();
    assert_eq!((word(got, "id")?, word(got, "name")?, got.member("unsaved")), (info.id, info.name, Some(&Value::Bool(info.unsaved))), "performance.state names what is open");
    let mut keys: Vec<&str> = match got {
        Value::Object(members) => members.iter().map(|(k, _)| k.as_str()).collect(),
        _ => Vec::new(),
    };
    keys.sort_unstable();
    assert_eq!(keys, ["id", "name", "state", "unsaved"]);
    word(got, "state")
}
fn load_state(rpc: &mut JsonRpc, s: &mut Session, state: &str) -> Res<Value> {
    reply(rpc, s, "performance.load", &format!(r#"{{"state":{}}}"#, json::quote(state)))
}

/// base64, the test's own.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let digit = |n: u32| char::from(DIGITS.get((n & 63) as usize).copied().unwrap_or(b'A'));
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        out.push(digit(n >> 18));
        out.push(digit(n >> 12));
        out.push(if chunk.len() > 1 { digit(n >> 6) } else { '=' });
        out.push(if chunk.len() > 2 { digit(n) } else { '=' });
    }
    out
}
/// A pack: "OSPF", `version`, the count and each file by its path and bytes.
fn pack(magic: &[u8], version: u32, count: u32, files: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut out = magic.to_vec();
    out.extend(version.to_le_bytes());
    out.extend(count.to_le_bytes());
    for (path, bytes) in files {
        out.extend((path.len() as u32).to_le_bytes());
        out.extend(*path);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(*bytes);
    }
    out
}

/// A reply as the test tells it, its start only.
fn shown(v: &Value) -> String {
    format!("{v:?}").chars().take(300).collect()
}

fn read(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap_or_default()
}

/// A Performance with a plugin, changed since it was saved, taken as a state and opened again from it after another: the
/// change is back, nothing of it is remembered (last.json, the asset roots), performance.reload has no folder to read, and
/// the state's folder stays while it is open, going when another Performance opens.
#[test]
#[cfg(unix)] // the data folder named by its canonical path, as session.rs's snapshot test
fn a_state_round_trips_without_being_remembered() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("state-round-trip")?;
    let tmp = Temporary::new(&home)?;
    let [synth] = bundle(&home, [synth])?;
    place("", 0);
    let data = home.0.join("home").canonicalize().map_err(|e| e.to_string())?;
    let (saved, other) = (data.join("Saved"), data.join("Other"));
    let mut s = session(BLOCK)?;
    let mut rpc = JsonRpc::new();
    s.reopen_performance()?; // so that what opens and saves is remembered
    let id = instrument(&mut s, &synth)?;
    s.set_parameter(id, PRESSURE, 0.25)?;
    s.save_performance(&other.to_string_lossy())?;
    s.set_parameter(id, PRESSURE, 0.5)?;
    s.save_performance(&saved.to_string_lossy())?;
    s.set_parameter(id, PRESSURE, 0.75)?;
    blocks(&mut s, BLOCK, 2)?;
    let first = s.performance_info();
    assert!(first.unsaved, "changed since it was saved");
    let (last, roots) = (read(&data.join("library/last.json")), read(&data.join("assets/roots.tsv")));
    assert!(last.contains("Saved") && roots.contains("Saved"), "{last} {roots}");

    let text = state(&mut rpc, &mut s)?;
    assert!(s.performance_info().unsaved, "a state leaves what is open unsaved");
    assert_eq!(tmp.folders(), 0, "the state's snapshot is gone once it is packed");

    s.load_performance(&other.to_string_lossy(), false)?;
    let last = read(&data.join("library/last.json"));
    assert!(last.contains("Other") && (pressure(&s)? - 0.25).abs() < 1e-6, "another one is open: {last}");
    let refused = s.session_status().refused_loads;
    let loaded = load_state(&mut rpc, &mut s, &text)?;
    assert!(loaded.member("result").is_some(), "{}", shown(&loaded));
    blocks(&mut s, BLOCK, 2)?;
    assert!((pressure(&s)? - 0.75).abs() < 1e-6, "the change is back: {}", pressure(&s)?);
    let info = s.performance_info();
    assert_eq!((info.id, info.name, info.unsaved), (first.id.clone(), first.name.clone(), false), "what was open is again, as saved");
    assert_eq!(s.session_status().refused_loads, refused, "the load was not refused");
    assert_eq!((read(&data.join("library/last.json")), read(&data.join("assets/roots.tsv"))), (last, roots), "nothing is remembered of the state");
    assert_eq!(tmp.folders(), 1, "the state's folder is kept while it is open");
    let reloaded = reply(&mut rpc, &mut s, "performance.reload", "{}")?;
    assert!(word(reloaded.member("error").ok_or("performance.reload refused")?, "message")?.contains("never been saved"), "{}", shown(&reloaded));
    assert!((pressure(&s)? - 0.75).abs() < 1e-6, "a reload opens no folder");

    // A second state load replaces the first's folder; a folder load removes it.
    let again = state(&mut rpc, &mut s)?;
    assert!(load_state(&mut rpc, &mut s, &again)?.member("result").is_some());
    assert_eq!(tmp.folders(), 1, "the earlier state's folder went");
    s.load_performance(&saved.to_string_lossy(), false)?;
    blocks(&mut s, BLOCK, 4)?; // a plugin's values are read again after its first blocks
    assert_eq!(tmp.folders(), 0, "the state's folder goes when another Performance opens");
    let last = read(&data.join("library/last.json"));
    assert!((pressure(&s)? - 0.5).abs() < 1e-6 && last.contains("Saved"), "{} {last}", pressure(&s)?);
    Ok(())
}

/// A Performance never saved round-trips too: no folder of its own before or after.
#[test]
fn a_state_of_a_performance_never_saved_round_trips() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("state-never-saved")?;
    let tmp = Temporary::new(&home)?;
    let [synth] = bundle(&home, [synth])?;
    place("", 0);
    let mut s = session(BLOCK)?;
    let mut rpc = JsonRpc::new();
    let id = instrument(&mut s, &synth)?;
    s.set_parameter(id, PRESSURE, 0.625)?;
    blocks(&mut s, BLOCK, 2)?;
    let text = state(&mut rpc, &mut s)?;
    s.new_performance(None)?;
    assert!(s.node_id("synth").is_none(), "a new, empty one is open");
    let loaded = load_state(&mut rpc, &mut s, &text)?;
    assert!(loaded.member("result").is_some(), "{}", shown(&loaded));
    blocks(&mut s, BLOCK, 2)?;
    assert!((pressure(&s)? - 0.625).abs() < 1e-6, "{}", pressure(&s)?);
    assert!(s.reload_performance().is_err(), "nothing to reload");
    assert!(!home.0.join("home/library/last.json").exists(), "nothing remembered");
    assert_eq!(tmp.folders(), 1);
    s.new_performance(None)?;
    assert_eq!(tmp.folders(), 0, "a new Performance lets the state's folder go");
    Ok(())
}

/// A state from outside is refused whole: not base64, another pack, a path out of its folder, too many files, cut short,
/// too long, or one that unpacks but does not open. Each is an error, counted as a refused load, and the playing
/// Performance plays on as it was, no folder left of it.
#[test]
fn hostile_states_are_refused_and_the_playing_performance_stays() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("state-hostile")?;
    let tmp = Temporary::new(&home)?;
    let [synth] = bundle(&home, [synth])?;
    place("", 0);
    let saved = home.path("home/Saved");
    let mut s = session(BLOCK)?;
    let mut rpc = JsonRpc::new();
    let id = instrument(&mut s, &synth)?;
    s.set_parameter(id, PRESSURE, 0.375)?;
    s.save_performance(&saved)?;
    s.load_performance(&saved, false)?;
    let playing = s.performance_info();
    let real = state(&mut rpc, &mut s)?;
    let doc = std::fs::read(Path::new(&saved).join("performance.json")).map_err(|e| e.to_string())?;
    let whole = pack(b"OSPF", 1, 1, &[(b"performance.json", &doc)]);
    assert!(load_state(&mut rpc, &mut s, &base64(&whole))?.member("result").is_some(), "the test's own pack opens");
    s.load_performance(&saved, false)?;
    let cut = whole.get(..whole.len() - 3).unwrap_or_default();
    let many = pack(b"OSPF", 1, MAX_STATE_FILES + 1, &[]);
    let absolute = home.path("escaped-absolutely");
    let outside = [tmp.0.join("escaped"), PathBuf::from(&absolute)];
    let cases: Vec<(&str, String, &str)> = vec![
        ("not base64", "not base64!!".into(), "not base64"),
        ("not padded", "Zm9vYg".into(), "multiple of four"),
        ("another pack", base64(&pack(b"OSPS", 1, 1, &[(b"performance.json", &doc)])), "no state header"),
        ("another version", base64(&pack(b"OSPF", 2, 1, &[(b"performance.json", &doc)])), "version 2"),
        ("a path up", base64(&pack(b"OSPF", 1, 2, &[(b"performance.json", &doc), (b"../escaped", b"x")])), "outside its folder"),
        ("an absolute path", base64(&pack(b"OSPF", 1, 2, &[(b"performance.json", &doc), (absolute.as_bytes(), b"x")])), "outside its folder"),
        ("an empty part", base64(&pack(b"OSPF", 1, 2, &[(b"performance.json", &doc), (b"nodes//x", b"x")])), "outside its folder"),
        ("too many files", base64(&many), "too many files"),
        ("cut short", base64(cut), "ends early"),
        ("a state cut short", real.get(..real.len() - 4).unwrap_or_default().to_owned(), "ends early"),
        ("no document", base64(&pack(b"OSPF", 1, 1, &[(b"nodes/x", b"x")])), ""),
        ("a broken document", base64(&pack(b"OSPF", 1, 1, &[(b"performance.json", b"{\"format\":")])), ""),
    ];
    for (what, text, says) in cases {
        let refused = s.session_status().refused_loads;
        let r = load_state(&mut rpc, &mut s, &text)?;
        assert_eq!(code(&r).as_deref(), Some("-32005"), "{what}: refused: {}", shown(&r));
        let message = word(r.member("error").ok_or("no error")?, "message")?;
        assert!(message.contains(says), "{what}: {message}");
        let status = s.session_status();
        assert_eq!((status.refused_loads, status.refusal), (refused + 1, message), "{what}: counted and told");
        let info = s.performance_info();
        assert_eq!(info.id, playing.id, "{what}: the playing Performance stays");
        assert!((pressure(&s)? - 0.375).abs() < 1e-6, "{what}: as it was");
        assert_eq!(tmp.folders(), 0, "{what}: no folder left of it");
        assert!(outside.iter().all(|file| !file.exists()), "{what}: nothing written outside");
    }
    // Longer than a state can be: refused before it is read (a request's line is far shorter, so the Session's own call).
    let refused = s.session_status().refused_loads;
    let e = s.load_performance_state(&"A".repeat(MAX_STATE_TEXT + 4), false).err().unwrap_or_default();
    assert!(e.contains("characters long") && s.session_status().refused_loads == refused + 1, "{e}");
    assert!(s.performance_info().id == playing.id && tmp.folders() == 0, "too long: the playing Performance stays");
    blocks(&mut s, BLOCK, 2)?;
    assert!(s.reload_performance().is_ok(), "the playing one's folder is still its root");
    Ok(())
}

/// A state too large for a message of the control socket goes through a file (RFC jack, draft: zynthian's snapshots):
/// `performance.state {file}` writes the pack into a new file, `performance.load {stateFile}` opens it as a state.
#[test]
fn a_state_through_a_file_round_trips() -> Res {
    let Some([synth]) = fixtures(["OSCAIRN_TEST_PLUGIN"]) else { return Ok(()) };
    let home = Home::new("state-file")?;
    let _tmp = Temporary::new(&home)?;
    let [synth] = bundle(&home, [synth])?;
    place("", 0);
    let data = home.0.join("home").canonicalize().map_err(|e| e.to_string())?;
    let mut s = session(BLOCK)?;
    let mut rpc = JsonRpc::new();
    let id = instrument(&mut s, &synth)?;
    s.set_parameter(id, PRESSURE, 0.75)?;
    blocks(&mut s, BLOCK, 2)?;
    let file = data.join("snapshot.ospf");
    let at = json::quote(&file.to_string_lossy());
    let r = reply(&mut rpc, &mut s, "performance.state", &format!(r#"{{"file":{at}}}"#))?;
    let bytes = match r.member("result").and_then(|v| v.member("bytes")) {
        Some(Value::Number(n)) => n.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    };
    assert!(bytes > 0.0 && r.member("result").and_then(|v| v.member("state")).is_none(), "{}", shown(&r));
    assert_eq!(std::fs::metadata(&file).map(|m| m.len() as f64).unwrap_or(0.0), bytes, "the file is the pack");
    assert_eq!(code(&reply(&mut rpc, &mut s, "performance.state", &format!(r#"{{"file":{at}}}"#))?).as_deref(), Some("-32005"), "a file there is not overwritten");

    s.set_parameter(id, PRESSURE, 0.25)?;
    blocks(&mut s, BLOCK, 2)?;
    let loaded = reply(&mut rpc, &mut s, "performance.load", &format!(r#"{{"stateFile":{at}}}"#))?;
    assert!(loaded.member("result").is_some(), "{}", shown(&loaded));
    blocks(&mut s, BLOCK, 2)?;
    assert!((pressure(&s)? - 0.75).abs() < 1e-6, "the state's value is back: {}", pressure(&s)?);

    let refused = s.session_status().refused_loads;
    let missing = json::quote(&data.join("none.ospf").to_string_lossy());
    assert_eq!(code(&reply(&mut rpc, &mut s, "performance.load", &format!(r#"{{"stateFile":{missing}}}"#))?).as_deref(), Some("-32005"));
    std::fs::write(data.join("bad.ospf"), b"OSPX").map_err(|e| e.to_string())?;
    let bad = json::quote(&data.join("bad.ospf").to_string_lossy());
    assert_eq!(code(&reply(&mut rpc, &mut s, "performance.load", &format!(r#"{{"stateFile":{bad}}}"#))?).as_deref(), Some("-32005"));
    assert_eq!(s.session_status().refused_loads, refused + 2, "both counted as refused loads");
    assert!((pressure(&s)? - 0.75).abs() < 1e-6, "and what plays stays");
    let both = reply(&mut rpc, &mut s, "performance.load", &format!(r#"{{"stateFile":{at},"state":"AAAA"}}"#))?;
    assert_eq!(code(&both).as_deref(), Some("-32602"), "one of the three: {}", shown(&both));
    Ok(())
}

/// performance.info says a control just added at once (zynthian found it false until another request recorded the edit).
#[test]
fn performance_info_says_an_edit_without_a_commit_at_once() -> Res {
    let home = Home::new("info-unsaved")?;
    let _tmp = Temporary::new(&home)?;
    let mut s = Session::new(48000.0, BLOCK as u32)?;
    let mut rpc = JsonRpc::new();
    let unsaved = |rpc: &mut JsonRpc, s: &mut Session| -> Res<bool> {
        let r = reply(rpc, s, "performance.info", "{}")?;
        Ok(matches!(r.member("result").and_then(|v| v.member("unsaved")), Some(Value::Bool(true))))
    };
    assert!(!unsaved(&mut rpc, &mut s)?, "nothing edited yet");
    let added = reply(&mut rpc, &mut s, "controls.add", r#"{"name":"Tone"}"#)?;
    assert!(added.member("result").is_some(), "{}", shown(&added));
    assert!(unsaved(&mut rpc, &mut s)?, "the control added is an edit at once");
    Ok(())
}

/// performance.load takes a directory or a state, one of the two; and an app neither takes a state out nor gives one.
#[test]
fn performance_load_takes_one_of_directory_and_state() -> Res {
    let home = Home::new("state-shapes")?;
    let _tmp = Temporary::new(&home)?;
    let mut s = Session::new(48000.0, BLOCK as u32)?;
    let mut rpc = JsonRpc::new();
    let text = state(&mut rpc, &mut s)?;
    assert!(!text.is_empty() && text.len().is_multiple_of(4), "{text}");
    for params in [format!(r#"{{"directory":"/tmp/x","state":{}}}"#, json::quote(&text)), "{}".into(), r#"{"fresh":true}"#.into(), r#"{"state":1}"#.into()] {
        let r = reply(&mut rpc, &mut s, "performance.load", &params)?;
        assert_eq!(code(&r).as_deref(), Some("-32602"), "{params}: {}", shown(&r));
    }
    let fresh = reply(&mut rpc, &mut s, "performance.load", &format!(r#"{{"state":{},"fresh":true}}"#, json::quote(&text)))?;
    assert!(fresh.member("result").is_some(), "fresh with a state: {}", shown(&fresh));
    assert!(code(&reply(&mut rpc, &mut s, "performance.state", r#"{"x":1}"#)?).is_some(), "performance.state takes nothing");
    let mut app = JsonRpc::new();
    app.restrict(u32::MAX);
    for (method, params) in [("performance.state", "{}".to_owned()), ("performance.load", format!(r#"{{"state":{}}}"#, json::quote(&text)))] {
        let r = reply(&mut app, &mut s, method, &params)?;
        assert_eq!(code(&r).as_deref(), Some("-32008"), "{method} from an app: {}", shown(&r));
    }
    Ok(())
}
