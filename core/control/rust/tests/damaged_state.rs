//! A plugin's saved state missing, truncated or damaged in any of its files opens its part failed and silent, named in the
//! status and in one notice, the rest of the Performance as saved (#331). Never a panic, whatever the bytes: refused_state.cpp's
//! damaged files through the Rust Session, then every saved file cut short, with bits flipped and with random bytes.
use oscairn_control::session::{PartInput, Session};
use std::collections::BTreeMap;
use std::path::Path;

type Files = BTreeMap<String, Vec<u8>>;

fn files(root: &Path) -> Result<Files, String> {
    let (mut out, mut folders) = (Files::new(), vec![root.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        for e in std::fs::read_dir(&folder).map_err(|e| e.to_string())? {
            let path = e.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/"); // Windows' separators
                out.insert(name, std::fs::read(&path).map_err(|e| e.to_string())?);
            }
        }
    }
    Ok(out)
}
fn write(root: &Path, files: &Files) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(root);
    for (name, bytes) in files {
        let to = root.join(name);
        std::fs::create_dir_all(to.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
        std::fs::write(&to, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
fn a_damaged_state_fails_its_part_alone() -> Result<(), String> {
    // ctest's control-rust passes the fixture plugins; a bare cargo test has none to load.
    let env = |name: &str| std::env::var(name).ok().filter(|p| !p.is_empty());
    let (Some(synth), Some(fixture)) = (env("OSCAIRN_TEST_PLUGIN"), env("OSCAIRN_TEST_MEMORY")) else {
        eprintln!("OSCAIRN_TEST_PLUGIN and OSCAIRN_TEST_MEMORY not set: skipped");
        return Ok(());
    };
    let folder = std::env::temp_dir().join(format!("oscairn-damaged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    std::env::set_var("OSCAIRN_DATA_HOME", folder.join("data")); // never the user's own data folder
    let good = folder.join("good");
    // A saved path outside the plugin store is loaded only by a Session that added it.
    let session_with = || -> Result<Session, String> {
        let mut session = Session::new(48000.0, 128)?;
        for (part, path, id) in [("synth", &synth, ""), ("bare", &fixture, "org.kick.test.no-state")] {
            let node = session.add(part, path, id)?;
            let part = session.add_part(part, PartInput::default(), None)?;
            session.insert_into_part(part, 0, node, Default::default())?;
        }
        session.commit()?;
        Ok(session)
    };
    session_with()?.save_performance(&good.to_string_lossy())?;
    let saved = files(&good)?;
    let node = saved.keys().find_map(|k| k.strip_suffix("state/state.clap")).ok_or("the synth's state is saved")?.to_owned();
    let of = |f: &Files| -> Files { f.iter().filter(|(k, _)| k.starts_with("nodes/")).map(|(k, v)| (k.clone(), v.clone())).collect() };

    // Opens `damaged`; what its synth failed for (empty: it took the state), the rest checked.
    let damaged_at = folder.join("damaged");
    let kept_at = folder.join("kept");
    // `fresh`: into new instances, not those of the good one, open before.
    let open_as = |damaged: &Files, fresh: bool, what: &str| -> Result<String, String> {
        write(&damaged_at, damaged)?;
        let mut session = session_with()?;
        session.load_performance(&good.to_string_lossy(), false)?;
        assert!(session.session_status().failures.is_empty(), "{what}: the undamaged one opens");
        session.load_performance(&damaged_at.to_string_lossy(), fresh).map_err(|e| format!("{what}: refused: {e}"))?;
        let status = session.session_status();
        assert_eq!(session.graph().nodes().filter(|(n, _)| !session.leaving().contains(n)).count(), 2, "{what}: both nodes are in the Performance");
        assert!(status.failures.iter().all(|f| f.name == "synth"), "{what}: only the damaged part failed: {:?}", status.failures.iter().map(|f| (&f.name, &f.reason)).collect::<Vec<_>>());
        assert_eq!(status.failures.len(), status.notices.len(), "{what}: a failed part is said once: {:?}", status.notices);
        assert_eq!(status.refused_loads, 0, "{what}: no load refused");
        let (Some(failure), Some(notice)) = (status.failures.first(), status.notices.first()) else { return Ok(String::new()) };
        assert!(notice.starts_with("synth (org.oscairn.basic-synth) "), "{what}: named: {notice}");
        let _ = std::fs::remove_dir_all(&kept_at);
        session.save_performance(&kept_at.to_string_lossy())?;
        assert_eq!(of(&files(&kept_at)?), of(damaged), "{what}: a save keeps its state's bytes as they were");
        Ok(format!("{} | {notice}", failure.reason))
    };
    let open = |damaged: &Files, what: &str| -> Result<String, String> {
        let taken = open_as(damaged, false, &format!("{what}, taken over"))?;
        let fresh = open_as(damaged, true, &format!("{what}, fresh"))?;
        assert_eq!(taken, fresh, "{what}: the same said either way");
        Ok(fresh)
    };
    assert_eq!(open(&saved, "as saved")?, "", "the undamaged one plays");

    let with = |file: &str, bytes: Option<&[u8]>| {
        let mut f = saved.clone();
        match bytes {
            Some(b) => f.insert(format!("{node}{file}"), b.to_vec()),
            None => f.remove(&format!("{node}{file}")),
        };
        f
    };
    for (file, bytes, said) in [
        ("state/state.clap", None, "is missing"),
        ("snapshot", None, "is missing"),
        ("state/state.clap", Some(&b""[..]), "refused its saved state"),
        ("state/state.clap", Some(b"\xff\x00not a state"), "refused its saved state"),
        ("state/plugin.id", Some(b"org\0kick\xff"), "is damaged"),
        ("state/plugin.id", Some(&[b'x'; 65537]), "is damaged"),
        ("snapshot", Some(b""), "is damaged"),
        ("snapshot", Some(b"sta"), "is damaged"),
        ("snapshot", Some(b"state 1\nstate 1\n"), "is damaged"),
        ("snapshot", Some(b"parameters 1\n7 nan\n4294967296 1e999\n"), "is damaged"),
    ] {
        let what = format!("{file} {:?}", bytes.map(|b| String::from_utf8_lossy(b).chars().take(40).collect::<String>()));
        let why = open(&with(file, bytes), &what)?;
        assert!(why.split(" | ").nth(1).is_some_and(|notice| notice.contains(said)), "{what}: the notice says it {said}: {why}");
    }
    // The node's whole folder gone.
    let gone: Files = saved.iter().filter(|(k, _)| !k.starts_with(&node)).map(|(k, v)| (k.clone(), v.clone())).collect();
    assert!(open(&gone, "the node's folder gone")?.contains("is missing"));

    // A saved state that cannot be read (root reads it all the same): it opens, and a save that would lose it is refused.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = damaged_at.join(&node).join("state/state.clap");
        let set = |mode: u32| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string());
        write(&damaged_at, &saved)?;
        let mut session = session_with()?;
        set(0)?;
        let locked = std::fs::read(&file).is_err();
        let opened = session.load_performance(&damaged_at.to_string_lossy(), true);
        set(0o644)?;
        opened?;
        if locked {
            assert_eq!(session.session_status().failures.len(), 1, "the part whose state cannot be read failed");
            let refused = session.save_performance(&folder.join("lost").to_string_lossy()).err().unwrap_or_default();
            assert!(refused.contains("could not be read"), "a save says why it is refused: {refused}");
        }
    }

    // Any bytes at all in any of its files (xorshift, the same each run).
    let mut seed = 0x331u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    let mut failed = 0;
    for file in ["snapshot", "state/plugin.id", "state/state.clap"] {
        let whole = saved.get(&format!("{node}{file}")).ok_or("a saved file")?.clone();
        for round in 0..45 {
            let mut bytes = whole.clone();
            match round % 3 {
                0 => bytes.truncate(random() % whole.len()),
                1 => (0..=random() % 4).for_each(|_| {
                    let at = random() % whole.len();
                    bytes.iter_mut().skip(at).take(1).for_each(|b| *b ^= 1 << (random() % 8));
                }),
                _ => bytes = (0..random() % 200).map(|_| random() as u8).collect(),
            }
            failed += usize::from(!open(&with(file, Some(&bytes)), &format!("{file} round {round}"))?.is_empty());
        }
    }
    assert!(failed > 75, "most of them fail the part: {failed} of 135");
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}
