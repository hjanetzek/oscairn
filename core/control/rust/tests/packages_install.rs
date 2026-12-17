// SPDX-License-Identifier: AGPL-3.0-or-later
//! Integration tests for RFC 0049 stage 4 section 6 slice 7a:
//! library.install, packages.list, packages.job, and shared format 4 install invariants
//! (5-field SkipPart held_listings, #745 verified_held_builds spoof refusal, #753 Layouts/
//! preservation, #717 app.signer.status in installed.json, #719 structured refusal reason).

use oscairn_control::json::{self, Value};
use oscairn_control::session::{AppConsent, InstallError};
use oscairn_control::{JsonRpc, Session};
use oscairn_package::manifest::{Kind, Manifest};
use oscairn_package::read::{Package as Package4, PartState};
use oscairn_package::rules::{platform, plugin_folder_name};
use oscairn_package::signing::{app_message, build_message, Key};
use oscairn_package::write::bundle_digest;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static ENV_LOCK: Mutex<()> = Mutex::new(());
static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
    prev: Option<std::ffi::OsString>,
}

impl TempHome {
    fn new(label: &str) -> Result<Self, String> {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("oscairn-pkginst-{label}-{}-{n}", std::process::id()));
        if path.exists() {
            let _ = fs::remove_dir_all(&path);
        }
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        let prev = std::env::var_os("OSCAIRN_DATA_HOME");
        std::env::set_var("OSCAIRN_DATA_HOME", &path);
        Ok(Self { path, prev })
    }
}

#[cfg(unix)]
fn make_writable_recursive(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = fs::symlink_metadata(root) {
        if !m.file_type().is_symlink() {
            let mut p = m.permissions();
            p.set_mode(p.mode() | 0o200);
            let _ = fs::set_permissions(root, p);
            if m.is_dir() {
                if let Ok(entries) = fs::read_dir(root) {
                    for e in entries.flatten() {
                        make_writable_recursive(&e.path());
                    }
                }
            }
        }
    }
}

#[cfg(not(unix))]
fn make_writable_recursive(_root: &Path) {}

impl Drop for TempHome {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("OSCAIRN_DATA_HOME", v),
            None => std::env::remove_var("OSCAIRN_DATA_HOME"),
        }
        make_writable_recursive(&self.path);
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

fn as_array(v: Option<&Value>) -> Result<&[Value], String> {
    match v {
        Some(Value::Array(a)) => Ok(a),
        other => Err(format!("expected array, got {other:?}")),
    }
}

fn err_code(v: &Value) -> Result<&str, String> {
    match v.member("error").and_then(|e| e.member("code")) {
        Some(Value::Number(s)) => Ok(s),
        other => Err(format!("expected error code, got {other:?} in {v:?}")),
    }
}

fn err_msg(v: &Value) -> Result<&str, String> {
    as_str(v.member("error").and_then(|e| e.member("message")))
}

fn err_reason(v: &Value) -> Result<&str, String> {
    as_str(v.member("error").and_then(|e| e.member("data")).and_then(|d| d.member("reason")))
}

fn write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, content).map_err(|e| e.to_string())
}

fn poll_job(rpc: &mut JsonRpc, session: &mut Session, job_id: u64) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let res = call(rpc, session, "packages.job", &format!(r#"{{"job":{job_id}}}"#))?;
        let r = res.member("result").ok_or_else(|| format!("expected result, got {res:?}"))?;
        let state = as_str(r.member("state"))?;
        if state != "running" {
            return Ok(r.clone());
        }
        if Instant::now() >= deadline {
            return Err(format!("package job {job_id} timed out"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn make_signed_pack(home: &Path, plugin_key: &Key, app_key: &Key, pkg_key: &Key) -> Result<(PathBuf, Vec<u8>), String> {
    let plat = platform();
    let src_build = home.join("src-build");
    write_file(&src_build.join("demo.clap"), b"fake-clap-binary")?;
    write_file(&src_build.join("Layouts/main.json"), br#"{"format":"oscairn.layout","version":1}"#)?;

    let src_app = home.join("src-app");
    write_file(
        &src_app.join("app.json"),
        &format!(
            r#"{{"format":"oscairn.app","version":1,"id":"com.example.demo","appVersion":"1.0.0","name":"Demo","entry":"index.html","permissions":["play"],"builds":{{{plat}:"bin/demo"}}}}"#,
            plat = json::quote(&plat),
        )
        .into_bytes(),
    )?;
    write_file(&src_app.join("index.html"), b"<h1>demo</h1>")?;
    write_file(&src_app.join("bin/demo"), b"#!/bin/sh\nexit 0\n")?;

    let src_lib = home.join("src-lib");
    write_file(
        &src_lib.join("Sounds/Lead/sound.json"),
        br#"{"format":"oscairn.sound","version":1,"info":{"id":"s1","name":"Lead"}}"#,
    )?;

    let b_digest = bundle_digest(&src_build.join("demo.clap")).map_err(|e| e.to_string())?;
    let b_sig = plugin_key.sign(&build_message("clap", "org.example.synth", "1.0.0", &plat, &b_digest));
    let a_digest = bundle_digest(&src_app).map_err(|e| e.to_string())?;
    let a_sig = app_key.sign(&app_message("com.example.demo", "1.0.0", &plat, &a_digest));

    let z1 = "1".repeat(64);
    let z2 = "2".repeat(64);
    let z3 = "3".repeat(64);
    let manifest_json = format!(
        concat!(
            r#"{{"format":"oscairn.package","version":4,"id":"org.example.pack","name":"Demo Pack","release":"1.0.0","license":"MIT","#,
            r#""dependencies":{{"packages":[]}},"#,
            r#""plugins":[{{"format":"clap","id":"org.example.synth","version":"1.0.0","name":"Demo Synth"}}],"#,
            r#""parts":["#,
            r#"{{"kind":"build","role":"required","platform":"{plat}","listing":{{"sha256":"{z1}","size":1}},"installed":1,"builds":[{{"format":"clap","id":"org.example.synth","version":"1.0.0","path":"demo.clap","sha256":"{b_digest}","signatures":[{{"key":"{pk}","signature":"{ps}"}}]}}]}},"#,
            r#"{{"kind":"app","role":"required","id":"com.example.demo","version":"1.0.0","name":"Demo App","platform":"{plat}","listing":{{"sha256":"{z2}","size":1}},"installed":1,"sha256":"{a_digest}","signatures":[{{"key":"{ak}","signature":"{asig}"}}]}},"#,
            r#"{{"kind":"library","role":"required","id":"org.example.pack","version":"1.0.0","name":"Demo Pack","listing":{{"sha256":"{z3}","size":1}},"installed":1,"items":[{{"kind":"sound","id":"s1","name":"Lead","path":"Sounds/Lead"}}]}}"#,
            r#"]}}"#,
        ),
        plat = plat,
        z1 = z1,
        z2 = z2,
        z3 = z3,
        b_digest = b_digest,
        pk = b_sig.key,
        ps = b_sig.signature,
        a_digest = a_digest,
        ak = a_sig.key,
        asig = a_sig.signature,
    );
    let manifest = Manifest::parse(manifest_json.as_bytes()).map_err(|e| e.to_string())?;
    let olib = home.join("demo-pack.olib");
    let written = oscairn_package::write::write(&olib, &manifest, &[src_build, src_app, src_lib], Some(pkg_key)).map_err(|e| e.to_string())?;
    Ok((olib, written))
}

#[test]
fn library_install_signed_format4_layouts_and_app_grants() -> Result<(), String> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let home = TempHome::new("roundtrip")?;
    let mut session = Session::new(48000.0, 256)?;
    let mut rpc = JsonRpc::new();
    let plat = platform();

    let plugin_key = Key::from_seed(&[1u8; 32]);
    let app_key = Key::from_seed(&[2u8; 32]);
    let pkg_key = Key::from_seed(&[3u8; 32]);
    let (olib, _) = make_signed_pack(&home.path, &plugin_key, &app_key, &pkg_key)?;
    let olib_q = json::quote(&olib.to_string_lossy());

    // 1. Neither key is trusted: refused with structured reason "unknown-source" (#719).
    let r1 = call(&mut rpc, &mut session, "library.install", &format!(r#"{{"file":{olib_q},"asLibrary":true}}"#))?;
    assert_eq!(err_code(&r1)?, "-32005");
    assert_eq!(err_reason(&r1)?, "unknown-source");

    // 2. Trust plugin and app keys, omit grant: refused with structured reason "permissions" (#719).
    let _ = call(
        &mut rpc,
        &mut session,
        "trust.set",
        &format!(r#"{{"key":"{}","name":"Plugin Pub","scope":["plugins"],"revoked":false}}"#, plugin_key.public_key()),
    )?;
    let _ = call(
        &mut rpc,
        &mut session,
        "trust.set",
        &format!(r#"{{"key":"{}","name":"App Pub","scope":["apps"],"revoked":false}}"#, app_key.public_key()),
    )?;
    let r2 = call(&mut rpc, &mut session, "library.install", &format!(r#"{{"file":{olib_q},"asLibrary":true}}"#))?;
    assert_eq!(err_code(&r2)?, "-32005");
    assert_eq!(err_reason(&r2)?, "permissions");

    // 3. Grant with wrong key or missing permission is still refused with "permissions".
    let r3 = call(
        &mut rpc,
        &mut session,
        "library.install",
        &format!(r#"{{"file":{olib_q},"asLibrary":true,"grant":{{"com.example.demo":{{"version":"1.0.0","key":"","permissions":["play"]}}}}}}"#),
    )?;
    assert_eq!(err_code(&r3)?, "-32005");
    assert_eq!(err_reason(&r3)?, "permissions");

    // 4. Valid grant succeeds.
    let r4 = call(
        &mut rpc,
        &mut session,
        "library.install",
        &format!(
            r#"{{"file":{olib_q},"asLibrary":true,"grant":{{"com.example.demo":{{"version":"1.0.0","key":"{}","permissions":["play"]}}}}}}"#,
            app_key.public_key()
        ),
    )?;
    let ok = r4.member("result").ok_or_else(|| format!("expected result, got {r4:?}"))?;
    assert_eq!(as_u64(ok.member("added"))?, 1);
    assert_eq!(as_u64(ok.member("skipped"))?, 0);

    // #753: sibling Layouts/ directory preserved beside stored plugin build.
    let store_plat = home
        .path
        .join("Plugins/clap")
        .join(plugin_folder_name("org.example.synth", "1.0.0"))
        .join(&plat);
    assert!(store_plat.join("demo.clap").is_file());
    assert!(store_plat.join("demo.clap.sig").is_file());
    assert!(store_plat.join("Layouts/main.json").is_file(), "#753: Layouts/ must be preserved");

    // #717: app installed.json records signer status "trusted" and read-only folder.
    let app_dir = home.path.join("Apps/com.example.demo@1.0.0");
    let inst_bytes = fs::read(app_dir.join("installed.json")).map_err(|e| e.to_string())?;
    let inst_doc = json::parse(&inst_bytes).ok_or("invalid installed.json")?;
    assert_eq!(as_str(inst_doc.member("status"))?, "trusted", "#717: status in installed.json");
    assert_eq!(as_str(inst_doc.member("key"))?, app_key.public_key());
    assert_eq!(as_array(inst_doc.member("permissions"))?.len(), 1);
    assert!(home.path.join("AppData/com.example.demo").is_dir());
    assert!(home.path.join("AppOwners/com.example.demo").is_file());

    // #717: packages.installed surfaces app part status.
    let listed = call(&mut rpc, &mut session, "packages.installed", "{}")?;
    let pkgs = as_array(listed.member("result").and_then(|r| r.member("packages")))?;
    assert_eq!(pkgs.len(), 1);
    let parts = as_array(pkgs.first().and_then(|p| p.member("parts")))?;
    let app_part = parts
        .iter()
        .find(|p| p.member("kind") == Some(&Value::String("app".to_owned())))
        .ok_or("missing app part")?;
    assert_eq!(as_str(app_part.member("status"))?, "trusted");

    // 5-field SkipPart identity in held_listings().
    let held = session.held_listings()?;
    assert_eq!(held.len(), 3);
    assert!(held.iter().any(|h| h.kind == Kind::Build && h.platform == plat && !h.listing.is_empty()));
    assert!(held.iter().any(|h| h.kind == Kind::App && h.id == "com.example.demo" && h.version == "1.0.0" && h.platform == plat));
    assert!(held.iter().any(|h| h.kind == Kind::Library && h.id == "org.example.pack" && h.version == "1.0.0"));

    // #745: spoofed manifest build claim on a skipped (Absent) build part is refused.
    let build_listing = held
        .iter()
        .find(|h| h.kind == Kind::Build)
        .map(|h| h.listing.clone())
        .ok_or("no build listing")?;
    let z = "2".repeat(64);
    let spoof_json = format!(
        concat!(
            r#"{{"format":"oscairn.package","version":4,"id":"org.example.spoof","name":"Spoof","release":"1.0.0","license":"MIT","#,
            r#""dependencies":{{"packages":[]}},"#,
            r#""plugins":[{{"format":"clap","id":"org.example.synth","version":"1.0.0","name":"Demo Synth"}},{{"format":"clap","id":"org.example.fake","version":"9.9.9","name":"Fake"}}],"#,
            r#""parts":["#,
            r#"{{"kind":"build","role":"required","platform":"{plat}","listing":{{"sha256":"{build_listing}","size":1}},"installed":1,"builds":["#,
            r#"{{"format":"clap","id":"org.example.synth","version":"1.0.0","path":"demo.clap","sha256":"{z}","signatures":[]}},"#,
            r#"{{"format":"clap","id":"org.example.fake","version":"9.9.9","path":"demo.clap","sha256":"{z}","signatures":[]}}"#,
            r#"]}}]}}"#,
        ),
        plat = plat,
        build_listing = build_listing,
        z = z,
    );
    let spoof_manifest = Manifest::parse(spoof_json.as_bytes()).map_err(|e| e.to_string())?;
    let spoof_pkg = Package4 {
        manifest: spoof_manifest,
        manifest_sha256: "3".repeat(64),
        signature: None,
        parts: vec![PartState::Absent],
    };
    let spoof_res = session.install_parts(&spoof_pkg, true, &[], &[], true, true, false, None, &BTreeMap::new());
    assert_eq!(
        spoof_res,
        Err(InstallError::Failed("refused: a build part does not match the build installed here".to_owned()))
    );

    // Matching (non-spoofed) skipped build part passes check_only!
    let legit_json = format!(
        concat!(
            r#"{{"format":"oscairn.package","version":4,"id":"org.example.legit","name":"Legit","release":"1.0.0","license":"MIT","#,
            r#""dependencies":{{"packages":[]}},"#,
            r#""plugins":[{{"format":"clap","id":"org.example.synth","version":"1.0.0","name":"Demo Synth"}}],"#,
            r#""parts":["#,
            r#"{{"kind":"build","role":"required","platform":"{plat}","listing":{{"sha256":"{build_listing}","size":1}},"installed":1,"builds":["#,
            r#"{{"format":"clap","id":"org.example.synth","version":"1.0.0","path":"demo.clap","sha256":"{z}","signatures":[]}}"#,
            r#"]}}]}}"#,
        ),
        plat = plat,
        build_listing = build_listing,
        z = z,
    );
    let legit_manifest = Manifest::parse(legit_json.as_bytes()).map_err(|e| e.to_string())?;
    let legit_pkg = Package4 {
        manifest: legit_manifest,
        manifest_sha256: "4".repeat(64),
        signature: None,
        parts: vec![PartState::Absent],
    };
    let legit_res = session.install_parts(&legit_pkg, true, &[], &[], true, true, false, None, &BTreeMap::<String, AppConsent>::new());
    assert!(legit_res.is_ok(), "expected matching held build part to pass, got {legit_res:?}");

    // Ensure session clears consent after install_archive.
    let uninstall = call(&mut rpc, &mut session, "packages.uninstall", r#"{"id":"org.example.pack","withData":true}"#)?;
    assert!(uninstall.member("result").is_some(), "uninstall failed: {uninstall:?}");
    let after_reinstall = call(&mut rpc, &mut session, "library.install", &format!(r#"{{"file":{olib_q},"asLibrary":true}}"#))?;
    assert_eq!(err_reason(&after_reinstall)?, "permissions", "consent must not leak across calls");
    Ok(())
}

#[test]
fn packages_list_and_job_lifecycle() -> Result<(), String> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let home = TempHome::new("pkg-list")?;
    let mut session = Session::new(48000.0, 256)?;
    let mut rpc = JsonRpc::new();

    // Unknown job -> -32602.
    let miss = call(&mut rpc, &mut session, "packages.job", r#"{"job":42}"#)?;
    assert_eq!(err_code(&miss)?, "-32602");
    assert_eq!(err_msg(&miss)?, "no package job 42");

    // Empty source -> starts job 1, fails with C++ message.
    let start1 = call(&mut rpc, &mut session, "packages.list", r#"{"source":""}"#)?;
    let job1 = as_u64(start1.member("result").and_then(|r| r.member("job")))?;
    assert_eq!(job1, 1);
    let done1 = poll_job(&mut rpc, &mut session, job1)?;
    assert_eq!(as_str(done1.member("state"))?, "failed");
    assert_eq!(as_str(done1.member("error"))?, "a repository is a folder holding repository.json, or its https:// address");
    assert_eq!(as_str(done1.member("reason"))?, "");

    // Missing folder -> starts job 2, fails with "not a repository: no repository.json in ...".
    let missing_dir = home.path.join("no-such-repo");
    let start2 = call(&mut rpc, &mut session, "packages.list", &format!(r#"{{"source":{}}}"#, json::quote(&missing_dir.to_string_lossy())))?;
    let job2 = as_u64(start2.member("result").and_then(|r| r.member("job")))?;
    assert_eq!(job2, 2);
    let done2 = poll_job(&mut rpc, &mut session, job2)?;
    assert_eq!(as_str(done2.member("state"))?, "failed");
    assert!(as_str(done2.member("error"))?.starts_with("not a repository: no repository.json in "));

    // Previous job ID 1 is now gone.
    let old = call(&mut rpc, &mut session, "packages.job", r#"{"job":1}"#)?;
    assert_eq!(err_code(&old)?, "-32602");
    assert_eq!(err_msg(&old)?, "no package job 1");
    Ok(())
}
