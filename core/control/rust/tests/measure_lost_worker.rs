// SPDX-License-Identifier: AGPL-3.0-or-later
//! measure_lost_worker.cpp on the Rust Session: a worker that stops answering while the budget measures its plugins.
//! Session::service() goes on; the worker is its supervisor's to fail and restart. The worker is stopped (SIGSTOP), so a
//! request to it times out every time, not by chance.
//! Its own test binary: the environment, the placement policy and the count of worker requests are the process's.
#![cfg(unix)]
use oscairn_control::session::{Budget, ChainPlace, NoteZone, PartInput, Session, SessionAudio};
use oscairn_engine_core::worker_requests;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FRAMES: u32 = 128;
static ALONE: Mutex<()> = Mutex::new(()); // worker_requests and the workers are the process's

fn render(s: &mut Session, audio: &mut SessionAudio, blocks: u32) -> Result<(), String> {
    let (mut left, mut right) = ([0f32; FRAMES as usize], [0f32; FRAMES as usize]);
    for _ in 0..blocks {
        s.service()?;
        audio.process(&[left.as_mut_ptr(), right.as_mut_ptr()], FRAMES);
    }
    Ok(())
}

/// This process's plugin workers.
fn workers() -> Result<Vec<String>, String> {
    let me = std::process::id().to_string();
    let found = Command::new("pgrep").args(["-P", &me, "-f", "oscairn-plugin-worker"]).output().map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&found.stdout).split_whitespace().map(str::to_owned).collect())
}
/// Lets the workers go on however the test ends.
struct Stopped(Vec<String>);
impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg("-CONT").args(&self.0).output(); // the supervisor may have ended them
    }
}

/// Two Basic Synth parts, each a sound of its own, on one shared instance in a worker, with a budget, so the measurements
/// run at each service. None without the plugin and the worker.
// OSCAIRN_SHARING puts the parts on one instance, whose worker measuring asks for its sounds.
// shortcut: made here, not opened from a saved Performance as the C++ does: the Rust load forms no shared instances until #795.
fn measured() -> Result<Option<(Session, SessionAudio)>, String> {
    let var = |name: &str| std::env::var(name).ok().filter(|p| !p.is_empty());
    let (Some(synth), Some(worker)) = (var("OSCAIRN_TEST_PLUGIN"), var("OSCAIRN_VERSIONS_WORKER")) else {
        eprintln!("OSCAIRN_TEST_PLUGIN or OSCAIRN_VERSIONS_WORKER not set: skipped");
        return Ok(None);
    };
    let home = std::env::temp_dir().join(format!("oscairn-measure-lost-worker-{}", std::process::id()));
    std::env::set_var("OSCAIRN_DATA_HOME", home); // a budget's measurements, not the user's; made when they are saved
    std::env::set_var("OSCAIRN_WORKER_BUDGET_US", "50000");
    std::env::set_var("OSCAIRN_SHARING", "memory");
    // A request unanswered fails in a second; the plugins' own service requests wait, so measuring is the first to ask.
    std::env::set_var("OSCAIRN_WORKER_REPLY_SECONDS", "1");
    std::env::set_var("OSCAIRN_WORKER_SERVICE_MS", "1000");
    let mut policy = oscairn_engine_core::placement_policy();
    (policy.worker, policy.hosts) = (worker, 0);
    oscairn_engine_core::set_placement_policy(policy);
    let mut s = Session::new(48000.0, FRAMES)?;
    let mut audio = s.take_audio().ok_or("no audio half")?;
    for i in 0..2u8 {
        let n = s.add(&format!("synth {i}"), &synth, "")?;
        let keys = PartInput { zones: vec![NoteZone { low_key: 64 * i, high_key: 64 * i + 63, ..NoteZone::default() }], ..PartInput::default() };
        let part = s.add_part(&format!("Part {i}"), keys, None)?;
        s.insert_into_part(part, 0, n, ChainPlace::default())?;
        s.commit()?;
        let sound = s.prepare_sound(n, &format!("Saw {i}"), &[(4, f64::from(i))], "", "", "", "", "").map_err(|f| f.message)?;
        assert!(s.select_sound(n, sound, -1).map_err(|f| f.message)?, "select a sound");
    }
    s.set_budget(Budget { cpu: 0.5, ..Budget::default() })?;
    render(&mut s, &mut audio, 40)?;
    assert_eq!(s.engine_timing(false).instances.len(), 1, "the two parts share one instance");
    Ok(Some((s, audio)))
}

#[test]
fn service_goes_on_past_a_worker_that_stopped_answering() -> Result<(), String> {
    let _alone = ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((mut s, _audio)) = measured()? else { return Ok(()) };
    let pids = workers()?;
    assert!(!pids.is_empty(), "the Performance plays in a worker");
    let stop = Command::new("kill").arg("-STOP").args(&pids).status().map_err(|e| e.to_string())?;
    assert!(stop.success(), "the workers stopped");
    let stopped = Stopped(pids);
    let asked = worker_requests();
    let began = Instant::now();
    for i in 0..201 {
        // One of them measures its memory, asking the worker.
        s.service().map_err(|e| format!("service {i} past a worker that stopped answering: {e}"))?;
    }
    assert!(worker_requests() > asked, "measuring asked the stopped worker");
    // One reply timeout, then the worker is failed: not one for each tick or part.
    assert!(began.elapsed() < Duration::from_secs(15), "201 ticks took {:?}", began.elapsed());
    drop(stopped);
    Ok(())
}

// At rest, measuring asks the shared instance's worker only with its memory (every 200 ticks), not every tick for each part:
// the control thread asks workers no more than their service does (RFC 0045). A second of ticks every 5 ms.
#[test]
#[ignore = "the Rust measure() and SoundContext::service ask the worker for its sounds every tick, for every part (#808)"]
fn measuring_at_rest_asks_the_worker_seldom() -> Result<(), String> {
    let _alone = ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((mut s, _audio)) = measured()? else { return Ok(()) };
    let asked = worker_requests();
    for _ in 0..200 {
        s.service()?;
        std::thread::sleep(Duration::from_millis(5));
    }
    let quiet = worker_requests() - asked;
    assert!(quiet <= 20, "measuring asks a shared instance's worker far less than every tick: {quiet} requests in 200 ticks");
    Ok(())
}
