//! The slow-load socket regression in its own test process: environment mutation is then single-threaded.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
use oscairn_control::{json, LocalClient, LocalServer, Session};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const SECOND: Duration = Duration::from_secs(2);

fn connected_client(server: &mut LocalServer) -> LocalClient {
    let (server_end, client_end) = oscairn_control::local_transport::socket_pair().unwrap();
    assert!(server.adopt(server_end));
    let mut client = LocalClient::new();
    client.adopt(client_end).unwrap();
    client
}

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("oscairn-slow-load-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
    fn child(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn real_slow_load_serves_safe_requests() {
    let plugin = std::env::var("OSCAIRN_TEST_MEMORY").expect("OSCAIRN_TEST_MEMORY must name kick-clap-fixture-normal");
    let folder = Folder::new();
    let saved = folder.child("saved");
    let mut s = Session::new(48000.0, 64).unwrap();
    s.add("memory", &plugin, "org.kick.test.memory").unwrap();
    s.commit().unwrap();
    s.save_performance(&saved.to_string_lossy()).unwrap();
    struct ClearSlow;
    impl Drop for ClearSlow {
        fn drop(&mut self) {
            std::env::remove_var("KICK_FIXTURE_MEMORY_SLOW_MS");
        }
    }
    let _clear = ClearSlow;
    // Fixture.cpp:166-174: this is spent in CLAP activate, not in the test.
    std::env::set_var("KICK_FIXTURE_MEMORY_SLOW_MS", "400");
    let mut server = LocalServer::new();
    let (mut loader, mut watcher) = (connected_client(&mut server), connected_client(&mut server));
    let params = format!(r#"{{"directory":{}}}"#, json::quote(&saved.to_string_lossy()));
    let load_id = loader.send("performance.load", &params, Duration::from_secs(30)).unwrap();
    let load_done = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let loading_done = load_done.clone();
        let loading = scope.spawn(move || {
            let began = Instant::now();
            let reply = loader.wait(load_id, Duration::from_secs(30)).unwrap();
            loading_done.store(true, Ordering::Release);
            (reply, began.elapsed())
        });
        let watching_done = load_done.clone();
        let watching = scope.spawn(move || {
            // Past TAKEOVER; the fixture's activation is still running.
            std::thread::sleep(Duration::from_millis(50));
            let mut replies = Vec::new();
            for (method, params) in [("parts.meters", "{}"), ("session.status", "{}"), ("notes.panic", "{}")] {
                let reply = watcher.call(method, params, SECOND).unwrap();
                replies.push((reply, !watching_done.load(Ordering::Acquire)));
            }
            replies
        });
        while !loading.is_finished() {
            server.poll(&mut s, 0);
            std::thread::yield_now();
        }
        let replies = watching.join().unwrap();
        let (loaded, elapsed) = loading.join().unwrap();
        assert!(loaded.contains(r#""loaded":true"#), "{loaded}");
        assert!(elapsed >= Duration::from_millis(100), "the fixture did not take the slow activation path: {elapsed:?}");
        for (reply, during) in replies {
            assert!(during, "the watcher ran after the load, not during it");
            assert!(reply.contains(r#""result""#) && !reply.contains("-32009"), "during-load reply: {reply}");
        }
    });
}
