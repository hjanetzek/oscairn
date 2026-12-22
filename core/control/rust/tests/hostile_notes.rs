// SPDX-License-Identifier: AGPL-3.0-or-later
//! hostile_notes.cpp on the Rust Session: a note effect that sends what a careless arpeggiator can
//! (hostile_notes_fixture.cpp: floods past what the host takes, addresses of -1 and past their range, offs and chokes for
//! notes never sent, times one past the block) in front of instruments in parts: a CLAP-dialect one, a MIDI-dialect one
//! and a Basic Synth sharing its instance with another. The audio thread renders with keys played into each block while
//! the control thread changes the parts, panics, sets an absurd tempo and opens saved Performances of them. In the
//! engine, with a worker for each plugin, and in three plugin hosts. OSCAIRN_STRESS=N runs N times as long.
//! Its own test binary: the environment and the placement policy are the process's.
use oscairn_control::session::{ChainPlace, PartInput, Session};
use oscairn_control::JsonRpc;
use oscairn_engine_core::Event;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const FRAMES: u32 = 128;

/// Seeded, so a run's choices repeat (xorshift64).
struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) % n
    }
}

struct Plugins {
    hostile: String,
    fixture: String,
    basic: String,
}

/// A part of the hostile effect, then `instrument`.
fn part(s: &mut Session, p: &Plugins, name: &str, instrument: u32) -> Result<u32, String> {
    let arp = s.add(&format!("{name} arp"), &p.hostile, "org.oscairn.test.hostile-notes")?;
    let part = s.add_part(name, PartInput::default(), None)?;
    s.insert_into_part(part, 0, arp, ChainPlace::default())?;
    s.insert_into_part(part, 1, instrument, ChainPlace::default())?;
    s.commit()?;
    Ok(part)
}

/// A part whose Basic Synth shares the instance of the "basic" part's.
fn shared_part(s: &mut Session, p: &Plugins) -> Result<u32, String> {
    let basic = s.node_id("basic").ok_or("no basic")?;
    let share = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"instruments.share","params":{{"name":"basic two","source":{basic}}}}}"#);
    let reply = JsonRpc::new().dispatch(s, share.as_bytes()).unwrap_or_default();
    let shared = s.node_id("basic two").ok_or(reply)?;
    part(s, p, "shared", shared)
}

fn flood(p: &Plugins, saved: &Path, mode: &str) -> Result<(), String> {
    let saved = saved.to_string_lossy();
    let mut s = Session::new(48000.0, FRAMES)?;
    // Plugins load only from installed builds: the test's, as bundled ones.
    let folders: BTreeSet<PathBuf> = [&p.hostile, &p.fixture, &p.basic].iter().filter_map(|x| Path::new(x).parent().map(PathBuf::from)).collect();
    s.set_bundled_plugins(folders.into_iter().collect());
    let synth = s.add("clap synth", &p.fixture, "org.kick.test.synth")?;
    part(&mut s, p, "clap", synth)?;
    let synth = s.add("midi synth", &p.fixture, "org.kick.test.midi")?;
    part(&mut s, p, "midi", synth)?;
    let basic = s.add("basic", &p.basic, "")?;
    part(&mut s, p, "basic", basic)?;
    s.save_performance(&saved)?;
    shared_part(&mut s, p)?;

    let mut audio = s.take_audio().ok_or("no audio half")?;
    let stop = AtomicBool::new(false);
    let rounds = 40 * std::env::var("OSCAIRN_STRESS").ok().and_then(|n| n.parse::<u32>().ok()).unwrap_or(1).max(1);
    let (rendered, opened) = std::thread::scope(|scope| {
        let rendering = scope.spawn(|| {
            let (mut left, mut right) = ([0f32; FRAMES as usize], [0f32; FRAMES as usize]);
            let (mut random, mut held, mut events, mut rendered) = (Random(3), [false; 128], Vec::new(), 0u64);
            while !stop.load(Relaxed) {
                events.clear();
                for _ in 0..random.below(3) {
                    let key = random.below(128);
                    if let Some(on) = held.get_mut(key as usize) {
                        *on = !*on;
                        events.push(Event::note(*on, key as i16, 100.0 / 127.0, random.below(u64::from(FRAMES)) as u32, 0, 0));
                    }
                }
                events.sort_by_key(Event::time);
                audio.process_with(&[], &[left.as_mut_ptr(), right.as_mut_ptr()], FRAMES, &events, &[], &[]);
                rendered += 1;
                std::thread::sleep(Duration::from_micros(500));
            }
            rendered
        });
        let control = (|| -> Result<u32, String> {
            let (mut random, mut extra, mut opened) = (Random(5), None, 0);
            for i in 0..rounds {
                match random.below(6) {
                    0 => match extra.take() {
                        Some(id) => {
                            s.remove_part(id)?;
                            s.commit()?;
                        }
                        None => {
                            let synth = s.add(&format!("extra synth {i}"), &p.fixture, "org.kick.test.synth")?;
                            extra = Some(part(&mut s, p, &format!("extra {i}"), synth)?);
                        }
                    },
                    1 => s.all_notes_off(),
                    2 => {
                        s.set_tempo(if random.below(2) == 1 { 999.0 } else { 20.0 })?;
                        s.set_playing(random.below(2) == 1);
                    }
                    3 => {
                        s.load_performance(&saved, false)?;
                        // shortcut: made again, not saved with the rest as the C++ does: the Rust load opens no shared instance until #795.
                        shared_part(&mut s, p)?;
                        extra = None;
                        opened += 1;
                    }
                    _ => {}
                }
                let end = Instant::now() + Duration::from_millis(random.below(60));
                loop {
                    s.service()?;
                    std::thread::sleep(Duration::from_millis(2));
                    if Instant::now() >= end {
                        break;
                    }
                }
            }
            Ok(opened)
        })();
        stop.store(true, Relaxed); // before any error returns: the scope waits for the audio thread
        let rendered = rendering.join().map_err(|_| "the audio thread panicked".to_owned())?;
        control.map(|opened| (rendered, opened))
    })
    .map_err(|e| format!("{mode}: {e}"))?;
    s.service()?;
    let status = s.session_status();
    println!("{mode}: {rounds} rounds, {opened} Performances opened, {rendered} blocks, {} events dropped", status.graph_event_drops);
    assert!(rendered > 0, "{mode}: the audio thread rendered");
    assert!(opened > 0, "{mode}: Performances opened under the flood");
    assert!(status.graph_event_drops > 0, "{mode}: the flood reached the graph: more than an instrument's block holds, dropped and counted");
    let instances = s.engine_timing(false).instances;
    assert!(instances.iter().all(|i| (i.worker == "engine") == (mode == "engine")), "{mode}: the plugins play where they were placed: {instances:?}");
    Ok(())
}

#[test]
fn hostile_note_effect_in_front_of_instruments() -> Result<(), String> {
    let var = |name: &str| std::env::var(name).ok().filter(|p| !p.is_empty());
    let (Some(hostile), Some(fixture), Some(basic)) = (var("OSCAIRN_TEST_HOSTILE_NOTES"), var("OSCAIRN_TEST_MEMORY"), var("OSCAIRN_TEST_PLUGIN")) else {
        eprintln!("OSCAIRN_TEST_HOSTILE_NOTES, OSCAIRN_TEST_MEMORY or OSCAIRN_TEST_PLUGIN not set: skipped");
        return Ok(());
    };
    let plugins = Plugins { hostile, fixture, basic };
    let home = std::env::temp_dir().join(format!("oscairn-hostile-notes-{}", std::process::id()));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::env::set_var("OSCAIRN_DATA_HOME", home.join("data")); // never the user's own data folder
    std::env::set_var("OSCAIRN_WORKER_BUDGET_US", "50000"); // as the C++ test's workers and hosts runs
    let worker = var("OSCAIRN_VERSIONS_WORKER");
    let modes: &[(&str, u32)] = if worker.is_some() { &[("engine", 0), ("workers", 0), ("hosts", 3)] } else { &[("engine", 0)] };
    for &(mode, hosts) in modes {
        let mut policy = oscairn_engine_core::placement_policy();
        policy.worker = if mode == "engine" { String::new() } else { worker.clone().unwrap_or_default() };
        policy.hosts = hosts;
        oscairn_engine_core::set_placement_policy(policy);
        flood(&plugins, &home.join(mode), mode)?;
    }
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}
