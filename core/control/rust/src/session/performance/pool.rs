// SPDX-License-Identifier: AGPL-3.0-or-later
//! Node snapshot save and load helpers over `Host` (direct instances and `PreparedInstrument` pools, #721).

use oscairn_clap_host::Failure;
use oscairn_engine_core::graph::Host;

/// The node's state into `directory`: a pool's layout for a pooled plugin, its own snapshot otherwise.
pub(super) fn save(h: &Host, directory: &str) -> Result<(), Failure> {
    h.save_snapshot(directory)
}

/// The node's state from `directory`, as save writes it; a pool's read as PreparedInstrument::loadSnapshot reads it,
/// refused as it refuses it.
pub(super) fn load(h: &Host, directory: &str) -> Result<(), Failure> {
    h.load_snapshot(directory)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{load, save};
    use oscairn_clap_host::Instance;
    use oscairn_engine_core::graph::Host;
    use oscairn_engine_core::pool::Reader;

    // Damaged pool snapshots are refused as PreparedInstrument::loadSnapshot refuses them, while valid pools with
    // sounds prepared beside the default (and selected on channels) load, expose their sound contexts, and round-trip.
    // OSCAIRN_TEST_INSTRUMENT: a plain instrument (the sample fixture, which ctest's control-rust gives where built).
    #[test]
    fn damaged_and_unheld_pools_are_refused() -> Result<(), String> {
        let Some(path) = std::env::var("OSCAIRN_TEST_INSTRUMENT").ok().filter(|p| !p.is_empty()) else {
            eprintln!("OSCAIRN_TEST_INSTRUMENT not set: skipped");
            return Ok(());
        };
        let instance = Instance::load(&path, "", 48000.0, 256, false, 0).map_err(|f| f.message)?;
        let h = Host::wrap(instance, 48000.0, 256);
        assert!(h.is_pooled(), "a plain instrument");
        assert_eq!(h.sound_context_capacity(), 8);
        assert_eq!(h.sound_context_mode(), "instances");
        let root = std::env::temp_dir().join(format!("oscairn-pool-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let saved = root.join("saved");
        save(&h, &saved.to_string_lossy()).map_err(|f| f.message)?;
        let text = std::fs::read_to_string(saved.join("snapshot")).map_err(|e| e.to_string())?;
        assert_eq!(text, format!("pool 1\n1 \"Default\"\n{}{}\n", "0\n".repeat(7), "0 ".repeat(16)));
        load(&h, &saved.to_string_lossy()).map_err(|f| f.message)?;
        let selection = |s: &str| format!("pool 1\n1 \"Default\"\n{}{s}\n", "0\n".repeat(7));
        let damaged = [
            ("trailing", format!("{text}x"), "Trailing pool data"),
            ("short", selection(&"0 ".repeat(15)), "Invalid pool selection"),
            ("past the slots", selection(&format!("{}9", "0 ".repeat(15))), "Invalid pool selection"),
            ("an empty slot", selection(&format!("{}1", "0 ".repeat(15))), "Invalid pool selection"),
            ("no default", format!("pool 1\n0\n1 \"Other\"\n{}{}\n", "0\n".repeat(6), "1 ".repeat(16)), "Missing default pool sound"),
        ];
        for (what, snapshot, refusal) in damaged {
            let at = root.join(what);
            std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
            for slot in ["0", "1"] {
                let _ = std::process::Command::new("cp").arg("-R").arg(saved.join("0")).arg(at.join(slot)).status();
            }
            std::fs::write(at.join("snapshot"), &snapshot).map_err(|e| e.to_string())?;
            let refused = load(&h, &at.to_string_lossy()).err().map(|f| f.message);
            assert_eq!(refused.as_deref(), Some(refusal), "{what}: {snapshot:?}");
        }
        // Valid multi-sound pool snapshots load and save back with their sounds and per-channel selection.
        let second = format!("pool 1\n1 \"Default\"\n1 \"Other\"\n{}{}\n", "0\n".repeat(6), "0 ".repeat(16));
        let selected_beside = format!("pool 1\n1 \"Default\"\n1 \"Other\"\n{}{}1 \n", "0\n".repeat(6), "0 ".repeat(15));
        for (what, snapshot) in [("a sound beside", second), ("selected beside", selected_beside)] {
            let at = root.join(what);
            std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
            for slot in ["0", "1"] {
                let _ = std::process::Command::new("cp").arg("-R").arg(saved.join("0")).arg(at.join(slot)).status();
            }
            std::fs::write(at.join("snapshot"), &snapshot).map_err(|e| e.to_string())?;
            load(&h, &at.to_string_lossy()).map_err(|f| format!("{what}: {}", f.message))?;
            let contexts = h.sound_contexts();
            assert_eq!(contexts.len(), 2, "{what}");
            let resaved = root.join(format!("{what}-resaved"));
            save(&h, &resaved.to_string_lossy()).map_err(|f| f.message)?;
            let resaved_text = std::fs::read_to_string(resaved.join("snapshot")).map_err(|e| e.to_string())?;
            assert_eq!(resaved_text, snapshot, "{what}");
        }
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    // The istream reads the pool's snapshot as loadSnapshot does: numbers glued to what follows, a minus wrapped, a
    // quoted name's escapes, an unquoted name as a word, and an unterminated quote read as nothing.
    #[test]
    fn reads_as_an_istream() {
        let mut r = Reader { text: b"\x0bpool 1\n1\"De\\\"f ault\"x -1 +7 4294967296 Plain\n\"open", at: 0 };
        assert_eq!(r.word().unwrap(), b"pool");
        assert_eq!((r.unsigned(), r.unsigned()), (Some(1), Some(1)));
        assert_eq!(r.quoted().unwrap(), b"De\"f ault");
        assert_eq!(r.unsigned(), None); // "x"
        r.at += 1;
        assert_eq!((r.unsigned(), r.unsigned(), r.unsigned()), (Some(u32::MAX), Some(7), None));
        assert_eq!(r.quoted().unwrap(), b"Plain");
        assert_eq!(r.quoted(), None);
    }
}
