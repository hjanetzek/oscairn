// SPDX-License-Identifier: AGPL-3.0-or-later
//! RFC 0052 slice 2 through the Rust Session, as the C++ control-asset-items-plugin holds it: oscairn.assets draft 5's
//! list gives a plugin, in the engine's process and in a worker, every field of the items assets.items lists, in its
//! order and under its cap, and from process() nothing. The fixture's state asks for the list at its load and from its
//! next process() call, and its saved state says what it got. Its own test binary: the placement policy is the process's.
use oscairn_control::Session;
use std::path::{Path, PathBuf};

const TYPE: &str = "com.example.models.model";

/// What the fixture should have read: assets.items' answer, as the fixture writes it.
fn expected_items(s: &mut Session, max_version: u32) -> Result<String, String> {
    let r = s.asset_items(TYPE, max_version)?;
    let mut out = format!("{}\n", r.items.len());
    for i in &r.items {
        out += &format!("{TYPE}\t{}\t{}\t{}\t{}\t{}\t{}\n", i.id, i.name, i.hash, i.library, i.path, i.version);
    }
    Ok(out + "past 0\n")
}

fn expected(s: &mut Session, max_version: u32) -> Result<String, String> {
    Ok(expected_items(s, max_version)? + "process 0 0\n")
}

/// The fixture reads the C runtime's environment (getenv), which on Windows std::env (SetEnvironmentVariableW) does not reach.
fn set_fixture_env(name: &std::ffi::CStr, name_str: &str, value: Option<&str>) {
    #[cfg(windows)]
    #[allow(unsafe_code)] // the C runtime's _putenv_s; the crate denies unsafe elsewhere
    {
        extern "C" {
            fn _putenv_s(name: *const std::ffi::c_char, value: *const std::ffi::c_char) -> i32;
        }
        if let Ok(val) = std::ffi::CString::new(value.unwrap_or("")) {
            // SAFETY: both are NUL-terminated and outlive the call; no other thread reads the environment then.
            assert_eq!(unsafe { _putenv_s(name.as_ptr(), val.as_ptr()) }, 0);
        }
    }
    #[cfg(not(windows))]
    let _ = name;
    match value {
        Some(v) => std::env::set_var(name_str, v),
        None => std::env::remove_var(name_str),
    }
}

/// The fixture's listing during plugin->init(), on a freshly added plugin with no state->load().
fn listed_on_init(fixture: &str, dir: &Path, max_version: u32, worker: bool) -> Result<(), String> {
    const FRAMES: u32 = 64;
    let max_str = max_version.to_string();
    set_fixture_env(c"KICK_FIXTURE_LIST_ON_INIT", "KICK_FIXTURE_LIST_ON_INIT", Some(TYPE));
    set_fixture_env(c"KICK_FIXTURE_LIST_MAX_VERSION", "KICK_FIXTURE_LIST_MAX_VERSION", Some(&max_str));
    let result = (|| -> Result<(), String> {
        let mut s = Session::new(48000.0, FRAMES)?;
        s.set_bundled_plugins(Path::new(fixture).parent().map(Path::to_path_buf).into_iter().collect());
        s.add("lister", fixture, "org.kick.test.midi")?;
        s.commit()?;
        let instances = s.engine_timing(false).instances;
        assert!(
            !instances.is_empty() && instances.iter().all(|i| (i.worker == "engine") != worker),
            "the fixture plays {}: {:?}",
            if worker { "in a worker" } else { "in the engine" },
            instances.iter().map(|i| &i.worker).collect::<Vec<_>>()
        );
        let after = dir.join(format!("init-{max_version}-{worker}"));
        let node = s.node_id("lister").ok_or("no node lister")?;
        s.save_state(node, &after.to_string_lossy()).map_err(|f| f.message)?;
        let bytes = std::fs::read(after.join("state.clap")).map_err(|e| e.to_string())?;
        assert!(bytes.get(8) == Some(&0x04), "init() recorded its listing (maxVersion {max_version}, worker {worker})");
        let answer = bytes.get(9..).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
        assert_eq!(answer, expected_items(&mut s, max_version)?, "the fixture's init() list is assets.items' (maxVersion {max_version}, worker {worker})");
        Ok(())
    })();
    set_fixture_env(c"KICK_FIXTURE_LIST_ON_INIT", "KICK_FIXTURE_LIST_ON_INIT", None);
    set_fixture_env(c"KICK_FIXTURE_LIST_MAX_VERSION", "KICK_FIXTURE_LIST_MAX_VERSION", None);
    result
}

fn state_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            state_files(&path, out);
        } else if path.file_name().is_some_and(|n| n == "state.clap") {
            out.push(path);
        }
    }
}

/// The fixture's listing, in a Performance loaded with its state asking for it, after a few blocks.
fn listed(fixture: &str, dir: &Path, max_version: u32, worker: bool) -> Result<(), String> {
    const FRAMES: u32 = 64;
    let mut s = Session::new(48000.0, FRAMES)?;
    let mut audio = s.take_audio().ok_or("no audio half")?;
    s.set_bundled_plugins(Path::new(fixture).parent().map(Path::to_path_buf).into_iter().collect());
    s.add("lister", fixture, "org.kick.test.midi")?;
    s.commit()?;
    let saved = dir.join(format!("saved-{max_version}-{worker}"));
    s.save_performance(&saved.to_string_lossy())?;
    let mut state = 0.5f64.to_ne_bytes().to_vec();
    state.extend_from_slice(format!("\x03{TYPE}\0{max_version}").as_bytes());
    let mut files = Vec::new();
    state_files(&saved, &mut files);
    assert_eq!(files.len(), 1, "the saved Performance holds the fixture's state once");
    for f in &files {
        std::fs::write(f, &state).map_err(|e| e.to_string())?;
    }
    s.load_performance(&saved.to_string_lossy(), false)?;
    let instances = s.engine_timing(false).instances;
    assert!(
        !instances.is_empty() && instances.iter().all(|i| (i.worker == "engine") != worker),
        "the fixture plays {}: {:?}",
        if worker { "in a worker" } else { "in the engine" },
        instances.iter().map(|i| &i.worker).collect::<Vec<_>>()
    );
    let (mut l, mut r) = (vec![0f32; FRAMES as usize], vec![0f32; FRAMES as usize]);
    for _ in 0..8 {
        s.service()?;
        audio.process(&[l.as_mut_ptr(), r.as_mut_ptr()], FRAMES);
    }
    let after = dir.join(format!("after-{max_version}-{worker}"));
    let node = s.node_id("lister").ok_or("no node lister")?;
    s.save_state(node, &after.to_string_lossy()).map_err(|f| f.message)?;
    let bytes = std::fs::read(after.join("state.clap")).map_err(|e| e.to_string())?;
    // After the gain: "\x03", the type, NUL, the version asked, NUL, and the listing.
    let nuls: Vec<usize> = bytes.iter().enumerate().skip(9).filter(|(_, &b)| b == 0).map(|(i, _)| i).take(2).collect();
    let answer = nuls.get(1).and_then(|&at| bytes.get(at + 1..)).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    assert_eq!(answer, expected(&mut s, max_version)?, "the fixture's list is assets.items' (maxVersion {max_version}, worker {worker})");
    Ok(())
}

#[test]
fn the_list_call_reads_what_assets_items_lists() -> Result<(), String> {
    let var = |name: &str| std::env::var(name).ok().filter(|p| !p.is_empty());
    let (Some(fixture), Some(worker)) = (var("OSCAIRN_TEST_MEMORY"), var("OSCAIRN_VERSIONS_WORKER")) else {
        eprintln!("OSCAIRN_TEST_MEMORY or OSCAIRN_VERSIONS_WORKER not set: skipped");
        return Ok(());
    };
    let home = std::env::temp_dir().join(format!("oscairn-asset-items-plugin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::env::set_var("OSCAIRN_DATA_HOME", home.join("data"));
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    {
        let mut s = Session::new(48000.0, 64)?;
        for name in ["one.olib", "two.olib", "many.olib"] {
            s.install_archive(&fixtures.join(name).to_string_lossy(), true, &[], false, None).map_err(|e| format!("{e:?}"))?;
        }
        let (all, first) = (s.asset_items(TYPE, 0)?, s.asset_items(TYPE, 1)?);
        let v2 = |items: &[oscairn_control::files::library::LibraryItem]| items.iter().any(|i| i.version == 2);
        assert!(all.items.len() == 1024 && all.truncated && v2(&all.items) && !v2(&first.items), "the cap and the version filter are in play");
    }
    for in_worker in [false, true] {
        let mut s = Session::new(48000.0, 64)?;
        let mut policy = s.placement_policy();
        (policy.worker, policy.hosts) = (if in_worker { worker.clone() } else { String::new() }, 0);
        s.set_placement_policy(policy);
        drop(s);
        for max_version in [0, 1] {
            listed_on_init(&fixture, &home, max_version, in_worker)?;
            listed(&fixture, &home, max_version, in_worker)?;
        }
    }
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}
