// SPDX-License-Identifier: AGPL-3.0-or-later
//! Integration tests for RFC 0049 Stage 4 Section 6 slice 1 (`trust.*`, `keys.*`, `setlists.*`).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use oscairn_control::json::Value;
use oscairn_control::{JsonRpc, Session};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    _guard: MutexGuard<'static, ()>,
    path: PathBuf,
    prev: Option<std::ffi::OsString>,
}

impl TempHome {
    fn new(tag: &str) -> Self {
        let guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = std::env::temp_dir().join(format!("oscairn-s6-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let prev = std::env::var_os("OSCAIRN_DATA_HOME");
        std::env::set_var("OSCAIRN_DATA_HOME", &path);
        Self { _guard: guard, path, prev }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("OSCAIRN_DATA_HOME", v),
            None => std::env::remove_var("OSCAIRN_DATA_HOME"),
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn call(rpc: &mut JsonRpc, session: &mut Session, method: &str, params: &str) -> Value {
    let req = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    let raw = rpc.dispatch(session, req.as_bytes()).unwrap();
    oscairn_control::json::parse(raw.as_bytes()).unwrap()
}

fn err_code_msg(v: &Value) -> (i64, String) {
    let e = v.member("error").unwrap();
    let code = match e.member("code").unwrap() {
        Value::Number(n) => n.parse::<i64>().unwrap(),
        other => panic!("expected error code, got {other:?}"),
    };
    let msg = match e.member("message").unwrap() {
        Value::String(s) => s.clone(),
        other => panic!("expected error message, got {other:?}"),
    };
    (code, msg)
}

fn str_of(v: &Value) -> &str {
    match v {
        Value::String(s) => s.as_str(),
        other => panic!("expected string, got {other:?}"),
    }
}

fn arr_of(v: &Value) -> &[Value] {
    match v {
        Value::Array(a) => a.as_slice(),
        other => panic!("expected array, got {other:?}"),
    }
}

const VENDOR_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OFFICIAL_PUB_KEY: &str = "db87e97dba5b24564c782f473c543681bd87c0818bc2e41f37d1f100f3360d69";
const OFFICIAL_PUB_ID: &str = "b284be6bea2fadb1";
const OFFICIAL_REPO_KEY: &str = "6a7eceba0a34104fea44e99e8c904fc53f410b4ad7ee615bbb51bf6876630841";

#[test]
fn trust_store_lifecycle_and_validation() {
    let home = TempHome::new("trust");
    let mut session = Session::new(48000.0, 512).unwrap();
    let mut rpc = JsonRpc::new();

    // Fresh store: built-in publisher + official repo root, no trust.json written.
    let res = call(&mut rpc, &mut session, "trust.list", "{}");
    let keys = arr_of(res.member("result").unwrap().member("keys").unwrap());
    assert_eq!(keys.len(), 2);
    assert_eq!(str_of(keys[0].member("id").unwrap()), OFFICIAL_PUB_ID);
    assert_eq!(str_of(keys[0].member("key").unwrap()), OFFICIAL_PUB_KEY);
    assert_eq!(str_of(keys[1].member("key").unwrap()), OFFICIAL_REPO_KEY);
    assert!(!home.path.join("trust.json").exists());

    // Add + update vendor key (scope sorted & deduplicated, revoked default false then true).
    let set = call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"Vendor","scope":["plugins","apps","plugins"]}}"#));
    assert_eq!(set.member("result").unwrap().member("accepted").unwrap(), &Value::Bool(true));
    let set2 = call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"Vendor Inc","scope":["plugins","apps"],"revoked":true}}"#));
    assert_eq!(set2.member("result").unwrap().member("accepted").unwrap(), &Value::Bool(true));

    let res = call(&mut rpc, &mut session, "trust.list", "{}");
    let keys = arr_of(res.member("result").unwrap().member("keys").unwrap());
    assert_eq!(keys.len(), 3);
    let vendor_id = str_of(keys[0].member("id").unwrap()).to_owned();
    assert_eq!(vendor_id, oscairn_control::files::signing::key_id(VENDOR_KEY));
    assert_eq!(str_of(keys[0].member("name").unwrap()), "Vendor Inc");
    assert_eq!(keys[0].member("revoked").unwrap(), &Value::Bool(true));
    let scope: Vec<&str> = arr_of(keys[0].member("scope").unwrap()).iter().map(str_of).collect();
    assert_eq!(scope, vec!["apps", "plugins"]);

    // Remove vendor key, then removing again fails with -32005.
    let rm = call(&mut rpc, &mut session, "trust.remove", &format!(r#"{{"id":"{vendor_id}"}}"#));
    assert_eq!(rm.member("result").unwrap().member("accepted").unwrap(), &Value::Bool(true));
    let (code, msg) = err_code_msg(&call(&mut rpc, &mut session, "trust.remove", &format!(r#"{{"id":"{vendor_id}"}}"#)));
    assert_eq!(code, -32005);
    assert_eq!(msg, format!("Trust: no trusted key {vendor_id}"));

    // Removing the built-in publisher keeps it in trust.json with empty scope and preserves its name.
    call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{OFFICIAL_PUB_KEY}","name":"Custom Oscairn","scope":["plugins"]}}"#));
    call(&mut rpc, &mut session, "trust.remove", &format!(r#"{{"id":"{OFFICIAL_PUB_ID}"}}"#));
    let res = call(&mut rpc, &mut session, "trust.list", "{}");
    let keys = arr_of(res.member("result").unwrap().member("keys").unwrap());
    assert_eq!(keys.len(), 2);
    assert_eq!(str_of(keys[0].member("id").unwrap()), OFFICIAL_PUB_ID);
    assert_eq!(str_of(keys[0].member("name").unwrap()), "Custom Oscairn");
    assert!(arr_of(keys[0].member("scope").unwrap()).is_empty());

    // Hostile inputs.
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "trust.set", r#"{"key":"ab","name":"x","scope":[]}"#)).0, -32602);
    assert_eq!(
        err_code_msg(&call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{}","name":"x","scope":[]}}"#, "A".repeat(64)))).0,
        -32602
    );
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"","scope":[]}}"#))).0, -32602);
    assert_eq!(
        err_code_msg(&call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"{}","scope":[]}}"#, "a".repeat(257)))).0,
        -32602
    );
    assert_eq!(
        err_code_msg(&call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"x","scope":["everything"]}}"#))).0,
        -32602
    );
    assert_eq!(
        err_code_msg(&call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"x","scope":["apps","apps","apps","apps","apps"]}}"#)))
            .0,
        -32602
    );
    assert_eq!(
        err_code_msg(&call(&mut rpc, &mut session, "trust.set", &format!(r#"{{"key":"{VENDOR_KEY}","name":"x","scope":[],"revoked":1}}"#))).0,
        -32602
    );

    // Damaged trust.json.
    std::fs::write(home.path.join("trust.json"), b"not json").unwrap();
    let (code, msg) = err_code_msg(&call(&mut rpc, &mut session, "trust.list", "{}"));
    assert_eq!(code, -32005);
    assert_eq!(msg, "Trust: trust.json is damaged");

    std::fs::write(home.path.join("trust.json"), b"{\"format\":\"wrong\",\"keys\":[]}").unwrap();
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "trust.list", "{}")).1, "Trust: trust.json is damaged");
}

#[test]
fn signing_keys_lifecycle_and_validation() {
    let home = TempHome::new("keys");
    let mut session = Session::new(48000.0, 512).unwrap();
    let mut rpc = JsonRpc::new();

    assert!(arr_of(call(&mut rpc, &mut session, "keys.list", "{}").member("result").unwrap().member("keys").unwrap()).is_empty());

    let made_b = call(&mut rpc, &mut session, "keys.make", r#"{"name":"beta"}"#);
    let b_res = made_b.member("result").unwrap();
    assert_eq!(str_of(b_res.member("name").unwrap()), "beta");
    let b_key = str_of(b_res.member("key").unwrap()).to_owned();
    let b_id = str_of(b_res.member("id").unwrap()).to_owned();
    assert_eq!(b_key.len(), 64);
    assert_eq!(b_id, oscairn_control::files::signing::key_id(&b_key));
    assert!(b_res.member("secret").is_none());

    let made_a = call(&mut rpc, &mut session, "keys.make", r#"{"name":"alpha_1-2.3"}"#);
    assert_eq!(str_of(made_a.member("result").unwrap().member("name").unwrap()), "alpha_1-2.3");

    // Duplicate rejected with -32602.
    let (code, msg) = err_code_msg(&call(&mut rpc, &mut session, "keys.make", r#"{"name":"beta"}"#));
    assert_eq!(code, -32602);
    assert_eq!(msg, "there is a key named beta already");

    // Sorted by name, ignores non-.key, hidden, malformed, and world-readable files.
    let keys_dir = home.path.join("Keys");
    std::fs::write(keys_dir.join("notes.txt"), b"hi").unwrap();
    std::fs::write(keys_dir.join(".hidden.key"), b"oscairn-key-1\n").unwrap();
    std::fs::write(keys_dir.join("bad.key"), b"garbage").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(keys_dir.join("bad.key"), std::fs::Permissions::from_mode(0o600)).unwrap();
        let mode = std::fs::metadata(keys_dir.join("beta.key")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = std::fs::metadata(&keys_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        // Copy beta.key with group-read bit: must be skipped by keys.list.
        std::fs::copy(keys_dir.join("beta.key"), keys_dir.join("leaky.key")).unwrap();
        std::fs::set_permissions(keys_dir.join("leaky.key"), std::fs::Permissions::from_mode(0o640)).unwrap();
    }

    let list = call(&mut rpc, &mut session, "keys.list", "{}");
    let names: Vec<&str> = arr_of(list.member("result").unwrap().member("keys").unwrap()).iter().map(|k| str_of(k.member("name").unwrap())).collect();
    assert_eq!(names, vec!["alpha_1-2.3", "beta"]);

    // Hostile names.
    for bad in ["", ".dot", "../escape", "a/b", "has space", &"k".repeat(65)] {
        let (code, _) = err_code_msg(&call(&mut rpc, &mut session, "keys.make", &format!(r#"{{"name":"{bad}"}}"#)));
        assert_eq!(code, -32602, "expected -32602 for {bad:?}");
    }
    let ok64 = "k".repeat(64);
    assert!(call(&mut rpc, &mut session, "keys.make", &format!(r#"{{"name":"{ok64}"}}"#)).member("result").is_some());
}

fn sample_setlist(id: &str, name: &str, page_name: &str) -> String {
    format!(
        r##"{{"format":"oscairn.setlist","version":2,"info":{{"id":"{id}","name":"{name}","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null}},"display":{{"mode":"grid","columns":4,"rows":3}},"pages":[{{"name":"{page_name}","slots":[{{"id":"perf1","name":"Intro","color":"#112233","label":"A"}},null,{{"id":"","name":"Placeholder","color":"","label":""}}]}}]}}"##
    )
}

#[test]
fn setlists_round_trip_and_validation() {
    let home = TempHome::new("setlists");
    let mut session = Session::new(48000.0, 512).unwrap();
    let mut rpc = JsonRpc::new();

    // Missing setlist.
    let (code, msg) = err_code_msg(&call(&mut rpc, &mut session, "setlists.get", r#"{"id":"missing"}"#));
    assert_eq!(code, -32005);
    assert_eq!(msg, "Performance: no such setlist in the library");

    // Save new setlist.
    let saved = call(&mut rpc, &mut session, "setlists.save", &format!(r#"{{"setlist":{}}}"#, sample_setlist("", "Friday", "Set 1")));
    let id = str_of(saved.member("result").unwrap().member("id").unwrap()).to_owned();
    assert_eq!(id.len(), 16);
    assert!(Path::new(&home.path).join("Setlists/Friday.osetlist/setlist.json").is_file());

    // Get it back.
    let got = call(&mut rpc, &mut session, "setlists.get", &format!(r#"{{"id":"{id}"}}"#));
    let doc = got.member("result").unwrap().member("setlist").unwrap();
    let rev1 = str_of(doc.member("info").unwrap().member("revision").unwrap()).to_owned();
    assert_eq!(str_of(doc.member("info").unwrap().member("id").unwrap()), id);
    assert_eq!(str_of(doc.member("info").unwrap().member("name").unwrap()), "Friday");
    assert!(!str_of(doc.member("info").unwrap().member("hash").unwrap()).is_empty());

    // Update existing setlist: keeps id, chains parent to rev1.
    let saved2 = call(&mut rpc, &mut session, "setlists.save", &format!(r#"{{"setlist":{}}}"#, sample_setlist(&id, "Friday", "First set")));
    assert_eq!(str_of(saved2.member("result").unwrap().member("id").unwrap()), id);
    let got2 = call(&mut rpc, &mut session, "setlists.get", &format!(r#"{{"id":"{id}"}}"#));
    let doc2 = got2.member("result").unwrap().member("setlist").unwrap();
    assert_eq!(str_of(doc2.member("info").unwrap().member("parent").unwrap()), rev1);
    assert_eq!(str_of(arr_of(doc2.member("pages").unwrap())[0].member("name").unwrap()), "First set");

    // Validation errors.
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "setlists.save", "{}")), (-32602, "Missing setlist".to_owned()));
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "setlists.save", r#"{"setlist":null}"#)).0, -32602);
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "setlists.save", r#"{"setlist":{}}"#)).0, -32602);
    assert_eq!(
        err_code_msg(&call(
            &mut rpc,
            &mut session,
            "setlists.save",
            r#"{"setlist":{"format":"oscairn.setlist","version":2,"info":{"id":"","name":"Bad","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null},"display":{"mode":"bogus","columns":4,"rows":3},"pages":[{"name":"P","slots":[]}]}}"#
        ))
        .0,
        -32602
    );
    assert_eq!(
        err_code_msg(&call(
            &mut rpc,
            &mut session,
            "setlists.save",
            r#"{"setlist":{"format":"oscairn.setlist","version":2,"info":{"id":"","name":"Bad","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null},"display":{"mode":"list","columns":4,"rows":3},"pages":[]}}"#
        ))
        .0,
        -32602
    );
    // Slot with neither id nor name is rejected.
    assert_eq!(
        err_code_msg(&call(
            &mut rpc,
            &mut session,
            "setlists.save",
            r#"{"setlist":{"format":"oscairn.setlist","version":2,"info":{"id":"","name":"Bad","description":"","tags":[],"color":"","revision":"","parent":"","hash":"","origin":null},"display":{"mode":"list","columns":4,"rows":3},"pages":[{"name":"P","slots":[{"id":"","name":"","color":"","label":""}]}]}}"#
        ))
        .0,
        -32602
    );
}

#[test]
fn permissions_enforced_for_apps() {
    let _home = TempHome::new("perms");
    let mut session = Session::new(48000.0, 512).unwrap();
    let mut rpc = JsonRpc::new();
    rpc.restrict(0);

    for (method, params, perm) in [
        ("trust.list", "{}", "system"),
        ("trust.set", r#"{"key":"00","name":"x","scope":[]}"#, "system"),
        ("trust.remove", r#"{"id":"x"}"#, "system"),
        ("keys.list", "{}", "system"),
        ("keys.make", r#"{"name":"x"}"#, "system"),
        ("setlists.get", r#"{"id":"x"}"#, "library"),
        ("setlists.save", r#"{"setlist":{}}"#, "library"),
    ] {
        let (code, msg) = err_code_msg(&call(&mut rpc, &mut session, method, params));
        assert_eq!(code, -32008, "{method}");
        assert_eq!(msg, format!("{method} needs the {perm} permission"));
    }

    // Grant library (4): setlists open, trust/keys still refused.
    rpc.restrict(4);
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "setlists.get", r#"{"id":"x"}"#)).0, -32005);
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "trust.list", "{}")).0, -32008);
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "keys.list", "{}")).0, -32008);

    // Grant system (8): trust/keys open, setlists still refused.
    rpc.restrict(8);
    assert!(call(&mut rpc, &mut session, "trust.list", "{}").member("result").is_some());
    assert!(call(&mut rpc, &mut session, "keys.list", "{}").member("result").is_some());
    assert_eq!(err_code_msg(&call(&mut rpc, &mut session, "setlists.get", r#"{"id":"x"}"#)).0, -32008);
}
