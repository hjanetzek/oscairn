// SPDX-License-Identifier: AGPL-3.0-or-later
//! Integration tests for RFC 0049 stage 4 section 6 slice 4:
//! library.save, library.load, packages.installed, packages.removal, packages.preinstalled.

use oscairn_control::json::{self, Value};
use oscairn_control::{JsonRpc, Session};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());
static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
    prev: Option<std::ffi::OsString>,
}

impl TempHome {
    fn new(label: &str) -> Result<Self, String> {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("oscairn-pkgread-{label}-{}-{n}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        let prev = std::env::var_os("OSCAIRN_DATA_HOME");
        std::env::set_var("OSCAIRN_DATA_HOME", &path);
        Ok(Self { path, prev })
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("OSCAIRN_DATA_HOME", v),
            None => std::env::remove_var("OSCAIRN_DATA_HOME"),
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn call(rpc: &mut JsonRpc, session: &mut Session, method: &str, params: &str) -> Result<Value, String> {
    let req = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    let reply = rpc.dispatch(session, req.as_bytes()).ok_or("no reply")?;
    json::parse(reply.as_bytes()).ok_or_else(|| format!("invalid reply JSON: {reply}"))
}

fn as_str(v: Option<&Value>) -> Result<&str, String> {
    match v {
        Some(Value::String(s)) => Ok(s),
        other => Err(format!("expected string, got {other:?}")),
    }
}

fn as_u64(v: Option<&Value>) -> Result<u64, String> {
    match v {
        Some(Value::Number(s)) => s.parse::<u64>().map_err(|e| e.to_string()),
        other => Err(format!("expected number, got {other:?}")),
    }
}

fn as_bool(v: Option<&Value>) -> Result<bool, String> {
    match v {
        Some(Value::Bool(b)) => Ok(*b),
        other => Err(format!("expected bool, got {other:?}")),
    }
}

fn as_array(v: Option<&Value>) -> Result<&[Value], String> {
    match v {
        Some(Value::Array(a)) => Ok(a),
        other => Err(format!("expected array, got {other:?}")),
    }
}

fn write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, content).map_err(|e| e.to_string())
}

#[test]
fn library_save_and_load_round_trip() -> Result<(), String> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let home = TempHome::new("lib-rt")?;
    let mut session = Session::new(48000.0, 256)?;
    let mut rpc = JsonRpc::new();

    // Missing performance fails with -32005 and exact message.
    let miss = call(&mut rpc, &mut session, "library.load", r#"{"id":"missing"}"#)?;
    assert_eq!(miss.member("error").and_then(|e| e.member("code")), Some(&Value::Number("-32005".into())));
    assert_eq!(as_str(miss.member("error").and_then(|e| e.member("message")))?, "Performance: no such Performance in the library");

    // Save first Performance, then overwrite with same ID, then Save As New.
    let saved1 = call(&mut rpc, &mut session, "library.save", r#"{"name":"Warm Pad"}"#)?;
    let id1 = as_str(saved1.member("result").and_then(|r| r.member("id")))?.to_owned();
    assert_eq!(id1.len(), 16);

    let saved1_again = call(&mut rpc, &mut session, "library.save", r#"{"name":"Warm Pad v2"}"#)?;
    let id1_again = as_str(saved1_again.member("result").and_then(|r| r.member("id")))?;
    assert_eq!(id1, id1_again, "saving over an open library Performance keeps its ID");

    let saved2 = call(&mut rpc, &mut session, "library.save", r#"{"name":"Lead","new":true}"#)?;
    let id2 = as_str(saved2.member("result").and_then(|r| r.member("id")))?.to_owned();
    assert_ne!(id1, id2, "new: true creates a distinct Performance ID");

    // Load the first Performance back (with fresh: true).
    let loaded = call(&mut rpc, &mut session, "library.load", &format!(r#"{{"id":"{id1}","fresh":true}}"#))?;
    assert!(as_bool(loaded.member("result").and_then(|r| r.member("loaded")))?);
    let info = call(&mut rpc, &mut session, "performance.info", "{}")?;
    assert_eq!(as_str(info.member("result").and_then(|r| r.member("id")))?, id1);
    assert_eq!(as_str(info.member("result").and_then(|r| r.member("name")))?, "Warm Pad v2");
    assert!(!as_bool(info.member("result").and_then(|r| r.member("unsaved")))?);

    // Move the second Performance into a locked library: loading and saving must fork to a new ID.
    let locked_dir = home.path.join("Libraries/pack-a");
    fs::create_dir_all(locked_dir.join("Performances")).map_err(|e| e.to_string())?;
    write_file(&locked_dir.join("library.json"), br#"{"format":"oscairn.library","version":1,"id":"pack-a","name":"Pack A"}"#)?;
    let perf2_dir = fs::read_dir(home.path.join("Performances"))
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("Lead")))
        .ok_or("Lead performance folder not found")?;
    let perf2_name = perf2_dir.file_name().ok_or("no filename")?.to_owned();
    fs::rename(&perf2_dir, locked_dir.join("Performances").join(perf2_name)).map_err(|e| e.to_string())?;

    let _ = call(&mut rpc, &mut session, "library.load", &format!(r#"{{"id":"{id2}"}}"#))?;
    let forked = call(&mut rpc, &mut session, "library.save", r#"{"name":"Lead Copy"}"#)?;
    let id3 = as_str(forked.member("result").and_then(|r| r.member("id")))?;
    assert_ne!(id2, id3, "saving a Performance from a locked library creates a new copy");
    Ok(())
}

#[test]
fn packages_preinstalled_default() -> Result<(), String> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _home = TempHome::new("preinstall")?;
    let mut session = Session::new(48000.0, 256)?;
    let mut rpc = JsonRpc::new();

    let res = call(&mut rpc, &mut session, "packages.preinstalled", "{}")?;
    let r = res.member("result").ok_or("missing result")?;
    assert_eq!(as_str(r.member("state"))?, "none");
    assert!(!as_str(r.member("release"))?.is_empty());
    assert_eq!(as_str(r.member("error"))?, "");
    assert_eq!(as_u64(r.member("job"))?, 0);
    assert!(as_array(r.member("packages"))?.is_empty());
    Ok(())
}

#[test]
fn packages_installed_and_removal_dependents() -> Result<(), String> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let home = TempHome::new("inst-rem")?;
    let mut session = Session::new(48000.0, 256)?;
    let mut rpc = JsonRpc::new();

    // Asset library "samples" (dependency=1) with 10 bytes on disk.
    write_file(&home.path.join("AssetLibraries/samples/1.0.0/kick.wav"), b"0123456789")?;
    write_file(&home.path.join("AssetLibraries/samples/.terms"), b"CC0\t1\n")?;
    write_file(&home.path.join("assets/libraries.tsv"), b"samples\tfp\t/tmp/samples\tCore Samples\n")?;

    // Unrecorded asset library "loose-assets" (not in packages.json).
    write_file(&home.path.join("AssetLibraries/loose-assets/2.0/a.bin"), b"abc")?;

    // Locked library "lib-a" with 20 bytes on disk (including a performance using "samples").
    write_file(&home.path.join("Libraries/lib-a/library.json"), br#"{"format":"oscairn.library","version":1,"id":"lib-a","name":"Lib A"}"#)?;
    write_file(
        &home.path.join("Libraries/lib-a/Performances/P.operf/performance.json"),
        br#"{"format":"oscairn.performance","version":14,"info":{"id":"aaaaaaaaaaaaaaaa","name":"P","description":"","tags":[],"color":"","revision":"bbbbbbbbbbbbbbbb","parent":"","hash":"","origin":null},"dependencies":{"items":[]},"nodes":[{"key":"n1","name":"s","plugin":{"format":"clap","id":"org.x.s","version":"1.0"},"assets":[{"library":"samples","path":"kick.wav","sha256":"0000"}]}]}"#,
    )?;

    // User's own performances referencing "samples" (6 of them -> examples capped at 5).
    for i in 0..6 {
        let id = format!("000000000000000{i}");
        let body = format!(
            r#"{{"format":"oscairn.performance","version":14,"info":{{"id":"{id}","name":"Own {i}","description":"","tags":[],"color":"","revision":"111111111111111{i}","parent":"","hash":"","origin":null}},"dependencies":{{"items":[]}},"nodes":[{{"key":"n1","name":"s","plugin":{{"format":"clap","id":"org.x.s","version":"1.0"}},"assets":[{{"library":"samples","path":"kick.wav","sha256":"0000"}}]}}]}}"#
        );
        write_file(&home.path.join(format!("Performances/Own{i}.operf/performance.json")), body.as_bytes())?;
    }

    // Format 4 package "pkg-top" needing "samples" and containing library "lib-a" and app "org.x.app".
    write_file(
        &home.path.join("Apps/org.x.app@1.0/installed.json"),
        br#"{"listing":"abc","name":"App","installed":1,"key":"k","permissions":[]}"#,
    )?;
    // Incomplete app folder and .removing folder to verify settleApps sweeps them.
    fs::create_dir_all(home.path.join("Apps/org.x.partial@0.1")).map_err(|e| e.to_string())?;
    fs::create_dir_all(home.path.join("Apps/.org.x.old@0.1.removing")).map_err(|e| e.to_string())?;

    let packages_json = r#"{
        "format": "oscairn.packages",
        "version": 2,
        "packages": [
            {"id":"samples","version":"1.0.0","kind":"asset","repository":"https://example.com","plugins":[],"sha256":"deadbeef","signers":["abcd"],"otherBuild":false,"needs":[],"name":""},
            {"id":"pkg-top","version":"2.0.0","kind":"package","repository":"https://example.com","plugins":[],"needs":[{"id":"samples","version":"1.0.0"}],"name":"Top Pack","parts":[{"kind":"library","role":"required","id":"lib-a","version":"1.0","name":"Lib A","platform":"","items":1,"installed":100,"listing":"l1"},{"kind":"app","role":"required","id":"org.x.app","version":"1.0","name":"App","platform":"macos-arm64","items":0,"installed":200,"listing":"l2"}]}
        ]
    }"#;
    write_file(&home.path.join("packages.json"), packages_json.as_bytes())?;

    let inst = call(&mut rpc, &mut session, "packages.installed", "{}")?;
    let list = as_array(inst.member("result").and_then(|r| r.member("packages")))?;
    // lib-a is a part of pkg-top so it must NOT be duplicated as an unrecorded library; loose-assets IS listed.
    assert_eq!(list.len(), 3, "expected samples, pkg-top, loose-assets; got {list:?}");

    let samples = list.iter().find(|p| p.member("id") == Some(&Value::String("samples".into()))).ok_or("missing samples")?;
    assert!(as_bool(samples.member("dependency"))?);
    assert_eq!(as_str(samples.member("name"))?, "Core Samples");
    assert_eq!(samples.member("parts"), None, "non-package entries omit parts");

    let top = list.iter().find(|p| p.member("id") == Some(&Value::String("pkg-top".into()))).ok_or("missing pkg-top")?;
    let parts = as_array(top.member("parts"))?;
    assert_eq!(parts.len(), 2);

    // settleApps must have swept the incomplete and .removing folders, keeping the installed app.
    assert!(!home.path.join("Apps/org.x.partial@0.1").exists());
    assert!(!home.path.join("Apps/.org.x.old@0.1.removing").exists());
    assert!(home.path.join("Apps/org.x.app@1.0/installed.json").exists());

    // packages.removal on "samples" reports pkg-top (needs + 1 library item) and own (6 items, 5 examples).
    let rem = call(&mut rpc, &mut session, "packages.removal", r#"{"id":"samples"}"#)?;
    let rr = rem.member("result").ok_or("missing result")?;
    assert_eq!(as_u64(rr.member("package").and_then(|p| p.member("bytes")))?, 10);
    let deps = as_array(rr.member("dependents"))?;
    let top_dep = deps.iter().find(|d| d.member("id") == Some(&Value::String("pkg-top".into()))).ok_or("missing pkg-top dependent")?;
    assert_eq!(as_u64(top_dep.member("items"))?, 1);
    assert_eq!(top_dep.member("examples"), None);
    let own_dep = deps.iter().find(|d| d.member("kind") == Some(&Value::String("own".into()))).ok_or("missing own dependent")?;
    assert_eq!(as_u64(own_dep.member("items"))?, 6);
    assert_eq!(as_array(own_dep.member("examples"))?.len(), 5);

    // Removing the user's own performances makes "samples" an unused dependency when removing "pkg-top".
    fs::remove_dir_all(home.path.join("Performances")).map_err(|e| e.to_string())?;
    let rem_top = call(&mut rpc, &mut session, "packages.removal", r#"{"id":"pkg-top","version":"2.0.0"}"#)?;
    let rt = rem_top.member("result").ok_or("missing result")?;
    let unused = as_array(rt.member("unused"))?;
    assert_eq!(unused.len(), 1);
    assert_eq!(as_str(unused.first().and_then(|u| u.member("id")))?, "samples");
    assert_eq!(as_u64(unused.first().and_then(|u| u.member("bytes")))?, 10);
    Ok(())
}

#[test]
fn hostile_inputs_and_grants() -> Result<(), String> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let home = TempHome::new("hostile")?;
    let mut session = Session::new(48000.0, 256)?;
    let mut rpc = JsonRpc::new();

    // Corrupt packages.json must NOT cause settleApps to delete incomplete app folders, and must not fail.
    write_file(&home.path.join("packages.json"), b"{not valid json")?;
    fs::create_dir_all(home.path.join("Apps/org.x.keep@0.1")).map_err(|e| e.to_string())?;
    let inst = call(&mut rpc, &mut session, "packages.installed", "{}")?;
    assert!(inst.member("result").is_some());
    assert!(home.path.join("Apps/org.x.keep@0.1").exists(), "corrupt packages.json must not sweep Apps");

    // Path traversal / hidden names in AssetLibraries are ignored.
    write_file(&home.path.join("AssetLibraries/.hidden/1.0/x"), b"1")?;
    let inst2 = call(&mut rpc, &mut session, "packages.installed", "{}")?;
    assert!(as_array(inst2.member("result").and_then(|r| r.member("packages")))?.is_empty());

    // Symlink inside Apps is never followed or causes target deletion.
    #[cfg(unix)]
    {
        write_file(&home.path.join("packages.json"), br#"{"format":"oscairn.packages","version":2,"packages":[]}"#)?;
        let outside = home.path.join("outside-secret");
        write_file(&outside.join("keep.txt"), b"safe")?;
        std::os::unix::fs::symlink(&outside, home.path.join("Apps/org.x.link@1.0")).map_err(|e| e.to_string())?;
        let _ = call(&mut rpc, &mut session, "packages.installed", "{}")?;
        assert!(outside.join("keep.txt").exists(), "settleApps must not follow symlinks");
    }

    // Parameter validation errors return -32602.
    for (method, params) in [
        ("packages.preinstalled", r#"{"x":1}"#),
        ("packages.installed", r#"{"x":1}"#),
        ("packages.removal", r#"{}"#),
        ("packages.removal", r#"{"id":1}"#),
        ("packages.removal", r#"{"id":"a","version":2}"#),
        ("library.load", r#"{}"#),
        ("library.load", r#"{"id":"a","fresh":1}"#),
        ("library.save", r#"{"name":1}"#),
        ("library.save", r#"{"new":1}"#),
    ] {
        let res = call(&mut rpc, &mut session, method, params)?;
        assert_eq!(res.member("error").and_then(|e| e.member("code")), Some(&Value::Number("-32602".into())), "{method} {params}");
    }

    // App-connection permissions: PLAY (1) gets -32008 for all 5 RPCs.
    rpc.restrict(1);
    for (method, params) in [
        ("library.save", "{}"),
        ("library.load", r#"{"id":"x"}"#),
        ("packages.installed", "{}"),
        ("packages.removal", r#"{"id":"x"}"#),
        ("packages.preinstalled", "{}"),
    ] {
        let res = call(&mut rpc, &mut session, method, params)?;
        assert_eq!(res.member("error").and_then(|e| e.member("code")), Some(&Value::Number("-32008".into())), "{method} without grant");
    }
    Ok(())
}
