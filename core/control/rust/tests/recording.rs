// SPDX-License-Identifier: AGPL-3.0-or-later
//! Integration tests for RFC 0049 step 4.7 (capture buffer, take discovery, rename/delete,
//! storage, export job lifecycle, `record.start`/`record.stop`/`record.play`, and the `record`
//! subscription topic).

use oscairn_control::{JsonRpc, Session};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

fn call(rpc: &mut JsonRpc, session: &mut Session, method: &str, params: &str) -> String {
    let req = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{params}}}"#);
    rpc.dispatch(session, req.as_bytes()).unwrap_or_default()
}

fn write_take(dir: &Path, state: &str, files: &[(&str, &[u8])]) {
    assert!(fs::create_dir_all(dir).is_ok());
    let mut entries = Vec::new();
    for (name, body) in files {
        assert!(fs::write(dir.join(name), body).is_ok());
        entries.push(format!(r#"{{"file":"{name}"}}"#));
    }
    let json = format!(
        r#"{{"format":"oscairn.take","state":"{state}","error":"","sampleRate":48000,"start":1024,"frames":4800,"droppedNotes":2,"files":[{}],"overruns":[[10,20]]}}"#,
        entries.join(",")
    );
    assert!(fs::write(dir.join("take.json"), json).is_ok());
}

#[test]
#[allow(clippy::panic)]
fn recording_slice_one_end_to_end() {
    let root = std::env::temp_dir().join(format!("oscairn-rust-recording-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = root.join("data");
    let export_into = root.join("usb");
    assert!(fs::create_dir_all(&data).is_ok());
    assert!(fs::create_dir_all(&export_into).is_ok());
    std::env::set_var("OSCAIRN_DATA_HOME", &data);

    // Pre-populate recordings on disk: one closed, one unclosed (normalized to failed / not closed),
    // one bogus directory without a valid format, and one stamped + one numbered take.
    let recs = data.join("recordings");
    write_take(&recs.join("2026-12-17 08-00-00 First"), "done", &[("Main.wav", &[1, 2, 3, 4])]);
    write_take(&recs.join("Take 0007 Second"), "recording", &[("Main.wav", &[5, 6])]);
    assert!(fs::create_dir_all(recs.join("not-a-take")).is_ok());
    assert!(fs::write(recs.join("not-a-take/take.json"), r#"{"format":"other"}"#).is_ok());

    let Ok(mut session) = Session::new(48_000.0, 256) else {
        panic!("session init failed");
    };
    let mut rpc = JsonRpc::new();

    // Capture buffer defaults & persistence (matches C++ session.cpp:56-59: absent file -> 0).
    let got = call(&mut rpc, &mut session, "capture.buffer", "{}");
    assert!(got.contains(r#""seconds":0,"default":30,"max":120"#), "{got}");
    assert!(got.contains(r#"{"seconds":0,"memory":0}"#), "{got}");
    // 10s @ 48kHz, stereo, max_frames=256: 2 * (480000 + 256) * 4 + 65536 * 16 = 3842048 + 1048576 = 4890624
    assert!(got.contains(r#"{"seconds":10,"memory":4890624}"#), "{got}");
    assert!(got.contains(r#""10":4890624"#), "{got}");

    let set = call(&mut rpc, &mut session, "capture.buffer", r#"{"seconds":60}"#);
    assert!(set.contains(r#""accepted":true,"seconds":60"#), "{set}");
    assert_eq!(fs::read_to_string(data.join("capture-buffer")).ok().as_deref(), Some("60\n"));

    // Persisted value survives a fresh Session.
    let Ok(mut session2) = Session::new(48_000.0, 256) else {
        panic!("session2 init failed");
    };
    let mut rpc2 = JsonRpc::new();
    let got2 = call(&mut rpc2, &mut session2, "capture.buffer", "{}");
    assert!(got2.contains(r#""seconds":60,"default":30,"max":120"#), "{got2}");

    // Policy clamps choices and error message.
    let pol = call(&mut rpc, &mut session, "capture.policy", r#"{"default":15,"max":30}"#);
    assert!(pol.contains(r#""accepted":true"#), "{pol}");
    let past = call(&mut rpc, &mut session, "capture.buffer", r#"{"seconds":60}"#);
    assert!(past.contains(r#""code":-32602"#), "{past}");
    assert!(past.contains("up to 30 on this device"), "{past}");
    assert!(past.contains(r#""reason":"invalid""#), "{past}");

    // record.takes discovers valid takes sorted by folder name, normalizing unclosed state.
    let takes = call(&mut rpc, &mut session, "record.takes", "{}");
    let first_pos = takes.find("2026-12-17 08-00-00 First");
    let second_pos = takes.find("Take 0007 Second");
    assert!(first_pos.is_some() && second_pos.is_some() && first_pos < second_pos, "{takes}");
    assert!(!takes.contains("not-a-take"), "{takes}");
    assert!(takes.contains(r#""state":"failed""#), "{takes}");
    assert!(takes.contains(r#""error":"not closed""#), "{takes}");
    assert!(takes.contains(r#""bytes":4"#), "{takes}");
    assert!(takes.contains(r#""overruns":[{"start":10,"frames":20}]"#), "{takes}");

    // record.rename preserves timestamp and take-number prefixes and sanitizes FAT-disallowed chars.
    let first_id = session.record_takes().into_iter().find(|t| t.folder.ends_with("First")).map(|t| t.take);
    let second_id = session.record_takes().into_iter().find(|t| t.folder.ends_with("Second")).map(|t| t.take);
    let (Some(first_id), Some(second_id)) = (first_id, second_id) else {
        panic!("expected both discovered takes");
    };

    let bad_name = call(&mut rpc, &mut session, "record.rename", &format!(r#"{{"take":{first_id},"name":"  ..."}}"#));
    assert!(bad_name.contains(r#""code":-32602"#) && bad_name.contains("a take's name cannot be empty"), "{bad_name}");

    let ren1 = call(&mut rpc, &mut session, "record.rename", &format!(r#"{{"take":{first_id},"name":"  My/Idea:1. "}}"#));
    assert!(ren1.contains(r#""accepted":true"#), "{ren1}");
    assert!(recs.join("2026-12-17 08-00-00 My_Idea_1").is_dir());

    let ren2 = call(&mut rpc, &mut session, "record.rename", &format!(r#"{{"take":{second_id},"name":"Chorus"}}"#));
    assert!(ren2.contains(r#""accepted":true"#), "{ren2}");
    assert!(recs.join("Take 0007 Chorus").is_dir());

    // record.storage reports non-zero capacity.
    let storage = call(&mut rpc, &mut session, "record.storage", "{}");
    assert!(storage.contains(r#""free":"#) && storage.contains(r#""capacity":"#), "{storage}");
    assert!(!storage.contains(r#""capacity":0"#), "{storage}");

    // record.export copies atomically into destination and refuses duplicate destination or missing take.
    let bad_exp =
        call(&mut rpc, &mut session, "record.export", &format!(r#"{{"take":999,"folder":{}}}"#, oscairn_control::json::quote(&export_into.to_string_lossy())));
    assert!(bad_exp.contains(r#""code":-32602"#) && bad_exp.contains("no such take"), "{bad_exp}");

    let rel_exp = call(&mut rpc, &mut session, "record.export", &format!(r#"{{"take":{first_id},"folder":"relative"}}"#));
    assert!(rel_exp.contains(r#""code":-32602"#) && rel_exp.contains("folder is not a folder that is there"), "{rel_exp}");

    let exp = call(
        &mut rpc,
        &mut session,
        "record.export",
        &format!(r#"{{"take":{first_id},"folder":{}}}"#, oscairn_control::json::quote(&export_into.to_string_lossy())),
    );
    assert!(exp.contains(r#""job":1"#), "{exp}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut done = false;
    while Instant::now() < deadline {
        let status = call(&mut rpc, &mut session, "record.exportJob", r#"{"job":1}"#);
        if status.contains(r#""state":"done""#) {
            done = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(done, "export job did not finish in time");
    assert!(export_into.join("2026-12-17 08-00-00 My_Idea_1/Main.wav").is_file());

    // record.delete removes the take and refuses a second delete.
    let del = call(&mut rpc, &mut session, "record.delete", &format!(r#"{{"take":{second_id}}}"#));
    assert!(del.contains(r#""accepted":true"#), "{del}");
    assert!(!recs.join("Take 0007 Chorus").exists());
    let del_again = call(&mut rpc, &mut session, "record.delete", &format!(r#"{{"take":{second_id}}}"#));
    assert!(del_again.contains(r#""code":-32602"#) && del_again.contains("no such take"), "{del_again}");

    // Symlink escape in recordings/ is refused by record.delete.
    #[cfg(unix)]
    {
        let outside = root.join("outside-take");
        write_take(&outside, "done", &[]);
        let link = recs.join("2026-12-17 09-00-00 Escaped");
        assert!(std::os::unix::fs::symlink(&outside, &link).is_ok());
        let escaped_id = session.record_takes().into_iter().find(|t| t.folder.ends_with("Escaped")).map(|t| t.take);
        assert!(escaped_id.is_some());
        if let Some(id) = escaped_id {
            let refused = call(&mut rpc, &mut session, "record.delete", &format!(r#"{{"take":{id}}}"#));
            assert!(refused.contains(r#""code":-32602"#) && refused.contains("that take is not in the recordings folder"), "{refused}");
        }
        assert!(outside.is_dir(), "outside directory must remain untouched");
    }

    // Subscribing to `record` succeeds (and emits nothing when no take is live).
    let sub = call(&mut rpc, &mut session, "subscribe", r#"{"topics":["record"]}"#);
    assert!(sub.contains(r#""accepted":true"#), "{sub}");
    assert!(rpc.notifications(&mut session, 100_000_000).is_empty());

    // record.start validation and live recording lifecycle (slice 2).
    let bad_from = call(&mut rpc, &mut session, "record.start", r#"{"from":"yesterday"}"#);
    assert!(bad_from.contains(r#""code":-32602"#), "{bad_from}");
    let bad_until = call(&mut rpc, &mut session, "record.start", r#"{"until":{"seconds":0}}"#);
    assert!(bad_until.contains(r#""code":-32602"#) && bad_until.contains("more than 0"), "{bad_until}");
    let bad_ago = call(&mut rpc, &mut session, "record.start", r#"{"from":{"secondsAgo":5000}}"#);
    assert!(bad_ago.contains(r#""code":-32602"#) && bad_ago.contains("secondsAgo is 0 to 3600"), "{bad_ago}");

    // secondsAgo when capture buffer is off returns -32007 with reason "off".
    assert!(call(&mut rpc, &mut session, "record.retro", r#"{"seconds":0}"#).contains(r#""accepted":true"#));
    let off = call(&mut rpc, &mut session, "record.start", r#"{"from":{"secondsAgo":1}}"#);
    assert!(off.contains(r#""code":-32007"#) && off.contains(r#""reason":"off""#), "{off}");

    // record.play(0) is accepted when idle; unknown take is -32602.
    assert!(call(&mut rpc, &mut session, "record.play", r#"{"take":0}"#).contains(r#""accepted":true"#));
    let no_play = call(&mut rpc, &mut session, "record.play", r#"{"take":999}"#);
    assert!(no_play.contains(r#""code":-32602"#) && no_play.contains("no such take"), "{no_play}");

    // Start a live take, render blocks, refuse a second concurrent open take, then stop and wait.
    let Some(mut audio) = session.take_audio() else {
        panic!("expected SessionAudio");
    };
    let started = call(&mut rpc, &mut session, "record.start", r#"{"name":"Live"}"#);
    assert!(started.contains(r#""take":1"#), "{started}");
    let busy = call(&mut rpc, &mut session, "record.start", r#"{"name":"Second"}"#);
    assert!(busy.contains(r#""code":-32007"#) && busy.contains(r#""reason":"busy""#), "{busy}");

    for _ in 0..4 {
        let mut left = [0.0_f32; 256];
        let mut right = [0.0_f32; 256];
        assert!(audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], 256));
    }
    assert!(call(&mut rpc, &mut session, "record.stop", r#"{"take":1}"#).contains(r#""accepted":true"#));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut take_done = false;
    while Instant::now() < deadline {
        assert!(session.service().is_ok());
        if let Some(t) = session.record_takes().into_iter().find(|t| t.take == 1) {
            if t.state == "done" {
                assert_eq!(t.frames, 1024);
                assert!(t.files.iter().any(|f| f == "Main.wav"), "{:?}", t.files);
                assert!(t.files.iter().any(|f| f == "Notes.mid"), "{:?}", t.files);
                take_done = true;
                break;
            }
            assert_ne!(t.state, "failed", "take failed: {}", t.error);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(take_done, "live take did not finish in time");

    // Play back the finished take and verify playing flag, then stop.
    assert!(call(&mut rpc, &mut session, "record.play", r#"{"take":1}"#).contains(r#""accepted":true"#));
    let playing_takes = call(&mut rpc, &mut session, "record.takes", "{}");
    assert!(playing_takes.contains(r#""take":1"#) && playing_takes.contains(r#""playing":true"#), "{playing_takes}");
    assert!(call(&mut rpc, &mut session, "record.play", r#"{"take":0}"#).contains(r#""accepted":true"#));

    // Notes-only take cannot be played back.
    let notes_only = call(&mut rpc, &mut session, "record.start", r#"{"name":"Midi","taps":[{"kind":"notes"}]}"#);
    assert!(notes_only.contains(r#""take":2"#), "{notes_only}");
    let mut left = [0.0_f32; 256];
    let mut right = [0.0_f32; 256];
    assert!(audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], 256));
    assert!(call(&mut rpc, &mut session, "record.stop", r#"{"take":2}"#).contains(r#""accepted":true"#));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut notes_done = false;
    while Instant::now() < deadline {
        assert!(session.service().is_ok());
        if session.record_takes().into_iter().any(|t| t.take == 2 && t.state == "done") {
            notes_done = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(notes_done, "notes-only take did not finish in time");
    let no_audio = call(&mut rpc, &mut session, "record.play", r#"{"take":2}"#);
    assert!(no_audio.contains(r#""code":-32602"#) && no_audio.contains("that take has no audio to play"), "{no_audio}");

    std::env::remove_var("OSCAIRN_DATA_HOME");
    let _ = fs::remove_dir_all(&root);
}
