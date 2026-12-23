// SPDX-License-Identifier: AGPL-3.0-or-later
//! LV2 plugins in the Rust Session while a second thread plays (#807): parameters, states, properties and a save from the
//! control thread reach a plugin whose blocks are being rendered; no block plays half a state, and the audio thread
//! allocates nothing. What needs no second thread is in transcripts/lv2/lv2_plugins.txt, compared with the C++ Session.
#![cfg(feature = "lv2")]
mod common;
use common::*;
use oscairn_control::session::{ChainPlace, PartInput, GRAPH_INPUT, GRAPH_OUTPUT};
use oscairn_control::Session;
use oscairn_engine_core::lv2::{Lv2Plugin, PropertyValue};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// Counts what a thread allocates and frees while COUNTING is set.
struct Counting;
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
thread_local!(static COUNTING: Cell<bool> = const { Cell::new(false) });
fn count() {
    if COUNTING.with(Cell::get) {
        ALLOCATIONS.fetch_add(1, SeqCst);
    }
}
#[allow(unsafe_code)] // an allocator is unsafe to write; the crate denies it elsewhere
// SAFETY: System's allocator, unchanged; only counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's layout, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count();
        // SAFETY: memory System.alloc gave, with its layout.
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// What the audio thread last played, and what it met.
#[derive(Default)]
struct Heard {
    level: AtomicU32, // the last block's last sample, as bits
    blocks: AtomicU64,
    refused: AtomicU64,   // process answered false
    unexpected: AtomicU32, // a sample at none of `allowed`'s levels, as bits; 0: none
    stop: AtomicBool,
}
impl Heard {
    fn level(&self) -> f32 {
        f32::from_bits(self.level.load(SeqCst))
    }
    /// Ticks the control thread until `done`, for ten seconds at most.
    fn until(&self, s: &mut Session, what: &str, mut done: impl FnMut(&Session, f32) -> bool) -> Res {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            s.service()?;
            if done(s, self.level()) {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("{what}: not in ten seconds, last heard {}", self.level()));
            }
            std::thread::yield_now();
        }
    }
}
/// Stops the audio thread however `play`'s work ends.
struct Stop<'a>(&'a AtomicBool);
impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, SeqCst);
    }
}
/// `work` on this thread while another plays the Session block after block. Every sample is silence or one of `allowed`
/// (empty: anything), no block is refused, and none allocates.
fn play(rig: &mut Rig, allowed: &[f32], work: impl FnOnce(&mut Session, &Heard) -> Res) -> Res {
    let (heard, before) = (Heard::default(), ALLOCATIONS.load(SeqCst));
    let Rig { audio, s } = rig;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (mut l, mut r) = ([0f32; FRAMES], [0f32; FRAMES]);
            while !heard.stop.load(SeqCst) {
                COUNTING.with(|c| c.set(true));
                let ok = audio.process(&[l.as_mut_ptr(), r.as_mut_ptr()], FRAMES as u32);
                COUNTING.with(|c| c.set(false));
                heard.refused.fetch_add(u64::from(!ok), SeqCst);
                if !allowed.is_empty() {
                    if let Some(odd) = l.iter().find(|v| **v != 0.0 && !allowed.contains(v)) {
                        heard.unexpected.store(odd.to_bits(), SeqCst);
                    }
                }
                heard.level.store(l.last().copied().unwrap_or_default().to_bits(), SeqCst);
                heard.blocks.fetch_add(1, SeqCst);
            }
        });
        let _stop = Stop(&heard.stop);
        heard.until(s, "the first block", |_, _| heard.blocks.load(SeqCst) > 0)?;
        work(s, &heard)
    })?;
    assert_eq!(heard.refused.load(SeqCst), 0, "every block is played");
    assert_eq!(f32::from_bits(heard.unexpected.load(SeqCst)), 0.0, "every sample is one state's, of {allowed:?}");
    assert_eq!(ALLOCATIONS.load(SeqCst), before, "the audio thread allocates and frees nothing");
    Ok(())
}
fn lv2(s: &Session, node: u32) -> Res<&Lv2Plugin> {
    s.lv2(node).ok_or_else(|| "no LV2 plugin".into())
}
/// A Session with one plugin of the bundle between its notes and its output.
fn alone(bundle: &str, id: &str) -> Res<(Rig, u32)> {
    let mut s = session(FRAMES)?;
    let n = s.add("lv2", bundle, id)?;
    s.connect_notes(GRAPH_INPUT, n)?;
    s.connect_audio(n, GRAPH_OUTPUT)?;
    s.commit()?;
    Ok((s, n))
}

#[test]
fn parameters_and_states_reach_a_plugin_that_plays() -> Res {
    let Some([bundle]) = fixtures(["OSCAIRN_TEST_LV2"]) else { return Ok(()) };
    let home = Home::new("lv2-states")?;
    place("", 0);
    let (mut rig, n) = alone(&bundle, "urn:oscairn:test:state")?;

    // A held note sounds at the gain times the state's value (1): each set is heard, the last one stays.
    play(&mut rig, &[], |s, heard| {
        s.note(true, 60, 1.0, 0)?;
        for i in 0..1000 {
            let gain = f64::from(i % 100 + 1) / 128.0;
            heard.until(s, "a set is taken", |s, _| lv2(s, n).is_ok_and(|h| h.set_parameter(0, gain)))?;
            if i % 100 == 99 {
                heard.until(s, "the gain set last", |s, level| f64::from(level) == gain && s.parameter(n, 0) == Ok(gain))?;
            }
        }
        // Saved at once, the set still in the queue or not: the state has it.
        for i in 1..=50 {
            let (gain, saved) = (f64::from(i) / 64.0, home.path(&format!("saved-{i}")));
            assert!(lv2(s, n)?.set_parameter(0, gain), "set {i}");
            lv2(s, n)?.save_snapshot(&saved).map_err(|f| f.message)?;
            let other = Lv2Plugin::load(&bundle, "urn:oscairn:test:state", 48000.0, FRAMES as u32, false).map_err(|f| f.message)?;
            other.load_snapshot(&saved).map_err(|f| f.message)?;
            assert_eq!(other.parameter_value(0), gain, "the state saved after set {i}");
        }
        Ok(())
    })?;

    // Two states, each a gain and a value of its own: gain 0.75 times 2 from the preset, 0.25 times 1.75 from the file one.
    // The file is a sound asset: the state names it in the data folder's store, and a load reads it from there.
    rig.use_own_assets();
    let (loud, quiet) = (home.path("loud"), home.path("quiet"));
    let host = lv2(&rig.s, n)?;
    host.load_preset("urn:oscairn:test:preset").and_then(|()| host.save_snapshot(&loud)).map_err(|f| f.message)?;
    host.load_preset("urn:oscairn:test:file-preset").map_err(|f| f.message)?;
    assert!(host.set_parameter(0, 0.25), "the quiet state's gain");
    host.save_snapshot(&quiet).map_err(|f| f.message)?;
    assert_eq!(host.asset_dependencies().map_err(|f| f.message)?.len(), 1, "the file is an asset of the store");
    blocks(&mut rig, FRAMES, 2)?; // the state's load lets the held note go
    play(&mut rig, &[1.5, 0.4375], |s, heard| {
        for i in 0..500 {
            let (state, level) = if i % 2 == 0 { (&loud, 1.5) } else { (&quiet, 0.4375) };
            lv2(s, n)?.load_snapshot(state).map_err(|f| f.message)?;
            heard.until(s, "the state's load ends the notes", |_, now| now == 0.0)?;
            s.note(true, 60, 1.0, 0)?;
            heard.until(s, "the state loaded sounds", |_, now| now == level)?;
        }
        Ok(())
    })?;
    assert_eq!(lv2(&rig.s, n)?.statistics().process_errors, 0);
    Ok(())
}

#[test]
fn properties_and_worker_requests_cross_between_the_threads() -> Res {
    let Some([bundle]) = fixtures(["OSCAIRN_TEST_LV2"]) else { return Ok(()) };
    let _home = Home::new("lv2-properties")?;
    place("", 0);
    let (mut rig, n) = alone(&bundle, "urn:oscairn:test:patch")?;
    play(&mut rig, &[], |s, heard| {
        for i in 0..500 {
            let v = i as f32 / 8.0;
            assert!(s.set_property(n, "urn:oscairn:test:value", &PropertyValue::Float(v)), "property {i} is sent");
            let said = |s: &Session| lv2(s, n).ok().and_then(|h| h.property_value("urn:oscairn:test:value"));
            heard.until(s, "the plugin confirms the property", |s, _| matches!(said(s), Some(PropertyValue::Float(x)) if x == v))?;
        }
        Ok(())
    })?;
    assert_eq!(lv2(&rig.s, n)?.statistics().process_errors, 0);

    // A note makes the plugin ask its worker thread for 2, which the response multiplies the gain (0.5) by.
    let (mut rig, n) = alone(&bundle, "urn:oscairn:test:worker")?;
    play(&mut rig, &[0.5, 1.0], |s, heard| {
        s.note(true, 60, 1.0, 0)?;
        heard.until(s, "the worker's answer sounds", |_, level| level == 1.0)
    })?;
    assert_eq!(lv2(&rig.s, n)?.statistics().process_errors, 0);
    Ok(())
}

#[test]
fn a_performance_saved_while_it_plays_opens_again() -> Res {
    let Some([bundle]) = fixtures(["OSCAIRN_TEST_LV2"]) else { return Ok(()) };
    let home = Home::new("lv2-performance")?;
    place("", 0);
    let [bundle] = common::bundle(&home, [bundle])?;
    let saved = home.path("saved");
    let mut rig = session(FRAMES)?;
    let keys = rig.add("keys", &bundle, "urn:oscairn:test:instrument")?;
    let wide = rig.add("wide", &bundle, "urn:oscairn:test:stereo")?;
    let part = rig.add_part("Keys", PartInput::default(), None)?;
    rig.insert_into_part(part, 0, keys, ChainPlace::default())?;
    rig.insert_into_part(part, 1, wide, ChainPlace::default())?;
    rig.commit()?;
    let mut level = 0.0;
    play(&mut rig, &[], |s, heard| {
        s.set_parameter(keys, 0, 1.25)?;
        s.note(true, 60, 1.0, 0)?;
        heard.until(s, "the part sounds", |s, now| now != 0.0 && lv2(s, keys).is_ok_and(|h| h.parameter_value(0) == 1.25))?;
        // The same level for 50 blocks: a part's ramps are over.
        let mut since = heard.blocks.load(SeqCst);
        heard.until(s, "a steady level", |_, now| {
            if now != level {
                (level, since) = (now, heard.blocks.load(SeqCst));
            }
            heard.blocks.load(SeqCst) > since + 50
        })?;
        s.save_performance(&saved)
    })?;
    assert!(level > 0.0, "the instrument is heard through the effect");

    let mut rig = session(FRAMES)?;
    play(&mut rig, &[], |s, heard| {
        s.load_performance(&saved, false)?;
        let (keys, wide) = (node(s, "keys")?, node(s, "wide")?);
        assert_eq!((lv2(s, keys)?.descriptor(|d| d.id.clone()).to_bytes(), lv2(s, wide)?.offline()), (&b"urn:oscairn:test:instrument"[..], false));
        assert_eq!(s.parameter(keys, 0)?, 1.25, "the gain saved");
        s.note(true, 60, 1.0, 0)?;
        heard.until(s, "the Performance opened sounds as it was saved", |_, now| now == level)
    })?;
    assert_eq!(failures(&rig.s), "");
    Ok(())
}
