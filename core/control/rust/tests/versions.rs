// SPDX-License-Identifier: AGPL-3.0-or-later
//! Integration tests for RFC 0049 Stage 4 Section 6 (`versions.*` RPCs).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use oscairn_control::files::versions::{write_journal, Journal, JournalItem, MovesLock, PluginVersion};
use oscairn_control::json::{self, Value};
use oscairn_control::{JsonRpc, Session};
use oscairn_package::rules::{platform, plugin_folder_name};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    _guard: MutexGuard<'static, ()>,
    path: PathBuf,
    prev: Option<std::ffi::OsString>,
}

impl TempHome {
    fn new(tag: &str) -> Self {
        let guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = std::env::temp_dir().join(format!("oscairn-s6-versions-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let prev = std::env::var_os("OSCAIRN_DATA_HOME");
        std::env::set_var("OSCAIRN_DATA_HOME", &path);
        Self { _guard: guard, path, prev }
    }

    fn fake_worker(&self) -> String {
        let w = self.path.join("fake-worker");
        std::fs::write(&w, b"").unwrap();
        w.to_string_lossy().into_owned()
    }

    fn install_dummy_plugin(&self, format: &str, id: &str, version: &str) -> PathBuf {
        let dir = self.path.join("Plugins").join(format).join(plugin_folder_name(id, version)).join(platform());
        std::fs::create_dir_all(&dir).unwrap();
        let ext = if format == "lv2" { "lv2" } else { "clap" };
        let bundle = dir.join(format!("dummy.{ext}"));
        std::fs::write(&bundle, format!("dummy-{id}-{version}")).unwrap();
        bundle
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

fn call(session: &mut Session, rpc: &mut JsonRpc, method: &str, params: &str) -> Value {
    let req = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    let reply = rpc.dispatch(session, req.as_bytes()).expect("request must produce a response");
    json::parse(reply.as_bytes()).expect("response must be valid JSON")
}

fn result(v: &Value) -> &Value {
    v.member("result").unwrap_or_else(|| panic!("expected result, got error: {v:?}"))
}

fn error(v: &Value) -> (i64, String) {
    let e = v.member("error").unwrap_or_else(|| panic!("expected error, got result: {v:?}"));
    let code = match e.member("code") {
        Some(Value::Number(n)) => n.parse::<i64>().unwrap(),
        other => panic!("unexpected code: {other:?}"),
    };
    let msg = match e.member("message") {
        Some(Value::String(s)) => s.clone(),
        other => panic!("unexpected message: {other:?}"),
    };
    (code, msg)
}

fn str_of(v: Option<&Value>) -> &str {
    match v {
        Some(Value::String(s)) => s.as_str(),
        other => panic!("expected string, got {other:?}"),
    }
}

fn bool_of(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        other => panic!("expected bool, got {other:?}"),
    }
}

fn u64_of(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::Number(n)) => n.parse::<u64>().unwrap(),
        other => panic!("expected number, got {other:?}"),
    }
}

fn poll_until_done(session: &mut Session, rpc: &mut JsonRpc, job: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let resp = call(session, rpc, "versions.job", &format!(r#"{{"job":{job}}}"#));
        let r = result(&resp);
        if str_of(r.member("state")) != "running" {
            return r.clone();
        }
        assert!(Instant::now() < deadline, "job {job} timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn write_perf(folder: &Path, id: &str, name: &str, revision: &str, version: &str, shared_follower: bool) {
    std::fs::create_dir_all(folder).unwrap();
    let extra = if shared_follower { r#","sound":"s1","engine":"other""# } else { "" };
    let doc = format!(
        r#"{{"format":"oscairn.performance","version":14,"info":{{"id":"{id}","name":"{name}","description":"","tags":[],"color":"","revision":"{revision}","parent":"","hash":"","origin":null}},"dependencies":{{"items":[]}},"nodes":[{{"key":"n1","name":"Synth","plugin":{{"format":"clap","id":"org.test.synth","version":"{version}"}}{extra}}}],"lock":{{"plugins":[{{"format":"clap","id":"org.test.synth","version":"{version}","platform":"{}","sha256":"old"}}]}}}}"#,
        platform()
    );
    std::fs::write(folder.join("performance.json"), doc).unwrap();
}

#[test]
fn plan_move_undo_forget_round_trip() {
    let home = TempHome::new("roundtrip");
    home.install_dummy_plugin("clap", "org.test.synth", "1.0");
    home.install_dummy_plugin("clap", "org.test.synth", "2.0");

    let perf_dir = home.path.join("Performances").join("Lead.oscairn");
    write_perf(&perf_dir, "perf000000000001", "Lead", "rev1", "1.0", true);

    let mut session = Session::new(48_000.0, 512).unwrap();
    session.set_version_worker(home.fake_worker());
    let mut rpc = JsonRpc::new();

    // Plan finds the item (noClaim because there is no signed claim).
    let plan_resp = call(
        &mut session,
        &mut rpc,
        "versions.plan",
        r#"{"plugin":{"format":"clap","id":"org.test.synth","version":"1.0"},"to":"2.0","scope":{"all":true}}"#,
    );
    let plan_id = u64_of(result(&plan_resp).member("job"));
    let plan = poll_until_done(&mut session, &mut rpc, plan_id);
    assert_eq!(str_of(plan.member("state")), "done");
    assert_eq!(u64_of(plan.member("total")), 1);
    assert_eq!(u64_of(plan.member("checked")), 1);
    let Value::Array(items) = plan.member("items").unwrap() else { panic!("items array") };
    assert_eq!(items.len(), 1);
    assert_eq!(str_of(items[0].member("status")), "noClaim");

    // Moving without `withoutClaim: true` is refused.
    let refused = call(
        &mut session,
        &mut rpc,
        "versions.move",
        r#"{"plugin":{"format":"clap","id":"org.test.synth","version":"1.0"},"to":"2.0","items":["perf000000000001"]}"#,
    );
    let (code, msg) = error(&refused);
    assert_eq!(code, -32602);
    assert!(msg.contains("without the claim"), "{msg}");

    // Moving two items without a claim is also refused.
    let refused_two = call(
        &mut session,
        &mut rpc,
        "versions.move",
        r#"{"plugin":{"format":"clap","id":"org.test.synth","version":"1.0"},"to":"2.0","items":["perf000000000001","missing"],"withoutClaim":true}"#,
    );
    assert_eq!(error(&refused_two).0, -32602);

    // Move one item with `withoutClaim: true`.
    let move_resp = call(
        &mut session,
        &mut rpc,
        "versions.move",
        r#"{"plugin":{"format":"clap","id":"org.test.synth","version":"1.0"},"to":"2.0","items":["perf000000000001"],"withoutClaim":true}"#,
    );
    let move_job_id = u64_of(result(&move_resp).member("job"));
    let moved = poll_until_done(&mut session, &mut rpc, move_job_id);
    assert_eq!(str_of(moved.member("state")), "done", "{moved:?}");
    let move_id = str_of(moved.member("move")).to_owned();
    assert!(!move_id.is_empty());

    // Rewritten document points to 2.0 and has a new revision.
    let doc_after = std::fs::read_to_string(perf_dir.join("performance.json")).unwrap();
    assert!(doc_after.contains(r#""version":"2.0""#), "{doc_after}");
    assert!(!doc_after.contains(r#""sha256":"old""#), "{doc_after}");

    // versions.moves lists the kept move as undoable.
    let list = call(&mut session, &mut rpc, "versions.moves", "{}");
    let Value::Array(moves) = result(&list).member("moves").unwrap() else { panic!("moves array") };
    assert_eq!(moves.len(), 1);
    assert_eq!(str_of(moves[0].member("move")), move_id);
    assert!(bool_of(moves[0].member("undoable")));

    // Undo restores the 1.0 document and removes the kept move.
    let undo = call(&mut session, &mut rpc, "versions.undo", &format!(r#"{{"move":"{move_id}"}}"#));
    let Value::Array(undone) = result(&undo).member("items").unwrap() else { panic!("items") };
    assert_eq!(undone.len(), 1);
    assert_eq!(str_of(undone[0].member("id")), "perf000000000001");
    assert!(!bool_of(undone[0].member("savedSince")));

    let doc_restored = std::fs::read_to_string(perf_dir.join("performance.json")).unwrap();
    assert!(doc_restored.contains(r#""version":"1.0""#), "{doc_restored}");
    assert!(!home.path.join("Moves").join(&move_id).exists());

    // Move again, then forget it.
    let move2 = call(
        &mut session,
        &mut rpc,
        "versions.move",
        r#"{"plugin":{"format":"clap","id":"org.test.synth","version":"1.0"},"to":"2.0","items":["perf000000000001"],"withoutClaim":true}"#,
    );
    let moved2 = poll_until_done(&mut session, &mut rpc, u64_of(result(&move2).member("job")));
    let move2_id = str_of(moved2.member("move")).to_owned();
    let forget = call(&mut session, &mut rpc, "versions.forget", &format!(r#"{{"move":"{move2_id}"}}"#));
    assert!(bool_of(result(&forget).member("accepted")));
    assert!(!home.path.join("Moves").join(&move2_id).exists());
}

#[test]
fn moves_sorted_newest_first_and_saved_since() {
    let home = TempHome::new("sort-saved-since");
    let perf_dir = home.path.join("Performances").join("Pad.oscairn");
    write_perf(&perf_dir, "perf000000000002", "Pad", "rev_current", "2.0", true);

    for (id, date, rev) in [
        ("2026-01-01-aaaaaaaa", "2026-01-01T00:00:00Z", "rev_old"),
        ("2026-03-01-cccccccc", "2026-03-01T00:00:00Z", "rev_stale"),
        ("2026-02-01-bbbbbbbb", "2026-02-01T00:00:00Z", "rev_current"),
    ] {
        std::fs::create_dir_all(home.path.join("Moves").join(id).join("perf000000000002")).unwrap();
        write_journal(&Journal {
            move_id: id.into(),
            date: date.into(),
            state: "done".into(),
            plugin: PluginVersion { format: "clap".into(), id: "org.test.synth".into(), version: "1.0".into() },
            to: "2.0".into(),
            items: vec![JournalItem {
                id: "perf000000000002".into(),
                kind: "performance".into(),
                revision: rev.into(),
                path: "Performances/Pad.oscairn".into(),
            }],
            undoing: Vec::new(),
        })
        .unwrap();
    }

    let mut session = Session::new(48_000.0, 512).unwrap();
    let mut rpc = JsonRpc::new();
    let list = call(&mut session, &mut rpc, "versions.moves", "{}");
    let Value::Array(moves) = result(&list).member("moves").unwrap() else { panic!("moves") };
    assert_eq!(moves.len(), 3);
    assert_eq!(str_of(moves[0].member("move")), "2026-03-01-cccccccc");
    assert!(!bool_of(moves[0].member("undoable")));
    assert_eq!(str_of(moves[1].member("move")), "2026-02-01-bbbbbbbb");
    assert!(bool_of(moves[1].member("undoable")));
    assert_eq!(str_of(moves[2].member("move")), "2026-01-01-aaaaaaaa");
    assert!(!bool_of(moves[2].member("undoable")));

    // Undoing a stale move reports savedSince: true and keeps the folder untouched.
    let undo = call(&mut session, &mut rpc, "versions.undo", r#"{"move":"2026-03-01-cccccccc"}"#);
    let Value::Array(items) = result(&undo).member("items").unwrap() else { panic!("items") };
    assert_eq!(items.len(), 1);
    assert!(bool_of(items[0].member("savedSince")));
}

#[test]
fn hostile_journals_and_recovery_and_unknown_items() {
    let home = TempHome::new("hostile");
    // Unsettled journal with bad path traversal -> undo/forget report -32005.
    let bad_dir = home.path.join("Moves").join("bad-move");
    std::fs::create_dir_all(&bad_dir).unwrap();
    std::fs::write(
        bad_dir.join("move.json"),
        r#"{"plugin":{"format":"clap","id":"x","version":"1"},"to":"2","date":"2026-01-01T00:00:00Z","state":"done","items":[{"id":"i1","kind":"performance","revision":"r1","path":"../escape"}],"undoing":[]}"#,
    )
    .unwrap();

    // Unsettled "preparing" move with a staged .new copy and no library folder is recovered on Session::new.
    let rec_dir = home.path.join("Moves").join("rec-move");
    std::fs::create_dir_all(rec_dir.join("perf_rec.new")).unwrap();
    std::fs::write(rec_dir.join("perf_rec.new").join("performance.json"), "{}").unwrap();
    std::fs::create_dir_all(home.path.join("Performances")).unwrap();
    write_journal(&Journal {
        move_id: "rec-move".into(),
        date: "2026-01-01T00:00:00Z".into(),
        state: "swapping".into(),
        plugin: PluginVersion { format: "clap".into(), id: "x".into(), version: "1".into() },
        to: "2".into(),
        items: vec![JournalItem {
            id: "perf_rec".into(),
            kind: "performance".into(),
            revision: "r2".into(),
            path: "Performances/Rec.oscairn".into(),
        }],
        undoing: Vec::new(),
    })
    .unwrap();

    let mut session = Session::new(48_000.0, 512).unwrap();
    assert!(home.path.join("Performances/Rec.oscairn/performance.json").exists());

    let mut rpc = JsonRpc::new();
    let (code, msg) = error(&call(&mut session, &mut rpc, "versions.undo", r#"{"move":"bad-move"}"#));
    assert_eq!(code, -32005);
    assert!(msg.contains("cannot keep"), "{msg}");
    let (code2, _) = error(&call(&mut session, &mut rpc, "versions.forget", r#"{"move":"bad-move"}"#));
    assert_eq!(code2, -32005);

    // Path traversal move IDs are -32602 "no move ...".
    for hostile in ["", ".", "..", "../bad-move", "a/b", ".hidden"] {
        let (c, m) = error(&call(&mut session, &mut rpc, "versions.undo", &format!(r#"{{"move":"{hostile}"}}"#)));
        assert_eq!(c, -32602, "hostile={hostile}");
        assert_eq!(m, format!("no move {hostile}"));
    }

    // Missing worker returns -32005.
    session.set_version_worker("");
    if option_env!("OSCAIRN_VERSIONS_WORKER").is_none_or(|s| s.is_empty() || !Path::new(s).is_file()) {
        let (c, m) = error(&call(
            &mut session,
            &mut rpc,
            "versions.plan",
            r#"{"plugin":{"format":"clap","id":"x","version":"1"},"to":"2","scope":{"all":true}}"#,
        ));
        assert_eq!(c, -32005);
        assert!(m.contains("no plugin worker program"), "{m}");
    }

    // Unknown item in plan is returned as refused "not in the library".
    home.install_dummy_plugin("clap", "x", "2");
    session.set_version_worker(home.fake_worker());
    let plan = call(
        &mut session,
        &mut rpc,
        "versions.plan",
        r#"{"plugin":{"format":"clap","id":"x","version":"1"},"to":"2","scope":{"items":["ghost"]}}"#,
    );
    let done = poll_until_done(&mut session, &mut rpc, u64_of(result(&plan).member("job")));
    let Value::Array(items) = done.member("items").unwrap() else { panic!("items") };
    assert_eq!(items.len(), 1);
    assert_eq!(str_of(items[0].member("id")), "ghost");
    assert_eq!(str_of(items[0].member("status")), "refused");
    assert_eq!(str_of(items[0].member("reason")), "not in the library");

    // MovesLock sanity check.
    let lock = MovesLock::new().unwrap();
    assert!(lock.held());
}
