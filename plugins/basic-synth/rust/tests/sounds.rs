// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Basic Synth's sounds as a host reaches them: prepared from values and factory presets, selected per channel,
//! read and saved alone, rung out and choked through the ring-out buffer, and kept across a state load.
// Every unsafe call here: a table the header gives for its id, on a live plugin, with strings, streams and out values
// of our own that live through the call.
#![allow(clippy::undocumented_unsafe_blocks)]
use oscairn_basic_synth::clap_entry;
use oscairn_plugin::clap_sys::audio_buffer::clap_audio_buffer;
use oscairn_plugin::clap_sys::events::{clap_event_header, clap_input_events};
use oscairn_plugin::clap_sys::ext::params::{clap_plugin_params, CLAP_EXT_PARAMS};
use oscairn_plugin::clap_sys::factory::preset_discovery::{clap_preset_discovery_factory, CLAP_PRESET_DISCOVERY_FACTORY_ID};
use oscairn_plugin::clap_sys::id::CLAP_INVALID_ID;
use oscairn_plugin::clap_sys::plugin::clap_plugin;
use oscairn_plugin::clap_sys::stream::clap_ostream;
use oscairn_plugin::sys;
use oscairn_plugin::testing::{Harness, Send, Sent};
use oscairn_plugin::{Event, SoundParameter};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};

const PLUGIN: u32 = 1; // CLAP_PRESET_DISCOVERY_LOCATION_PLUGIN

struct Table {
    p: *const clap_plugin,
    x: sys::oscairn_plugin_sound_contexts,
    y: sys::oscairn_plugin_sound_snapshots,
}
impl Table {
    fn new(h: &Harness) -> Table {
        unsafe {
            Table { p: h.plugin(), x: *h.extension(sys::OSCAIRN_EXT_SOUND_CONTEXTS).unwrap(), y: *h.extension(sys::OSCAIRN_EXT_SOUND_SNAPSHOTS).unwrap() }
        }
    }
    fn prepare(&self, name: &CStr, values: &[SoundParameter], text: Option<&CStr>) -> u32 {
        let text = text.map_or(null(), CStr::as_ptr);
        unsafe { self.x.prepare.unwrap()(self.p, name.as_ptr(), values.as_ptr(), values.len() as u32, text, null(), null_mut(), 0) }
    }
    fn preset(&self, name: &CStr, key: &CStr) -> u32 {
        unsafe { self.x.prepare_preset.unwrap()(self.p, name.as_ptr(), PLUGIN, null(), key.as_ptr(), null_mut(), 0) }
    }
    fn select(&self, id: u32, channel: i16) -> bool {
        unsafe { self.x.select.unwrap()(self.p, id, channel) }
    }
    fn discard(&self, id: u32) -> bool {
        unsafe { self.x.discard.unwrap()(self.p, id) }
    }
    fn values(&self, id: u32) -> Vec<f64> {
        let mut v = std::array::from_fn::<_, 16, _>(|_| SoundParameter { id: 0, value: 0.0 });
        let n = unsafe { self.y.sound_values.unwrap()(self.p, id, v.as_mut_ptr(), 16) } as usize;
        v[..n].iter().enumerate().map(|(i, p)| if p.id == i as u32 + 1 { p.value } else { f64::NAN }).collect()
    }
    fn save_sound(&self, id: u32) -> Option<String> {
        unsafe extern "C" fn write(s: *const clap_ostream, buffer: *const c_void, size: u64) -> i64 {
            unsafe { (*(*s).ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(buffer.cast::<u8>(), size as usize)) };
            size as i64
        }
        let mut bytes = Vec::new();
        let s = clap_ostream { ctx: (&raw mut bytes).cast(), write: Some(write) };
        unsafe { self.y.save_sound.unwrap()(self.p, id, &s) }.then(|| String::from_utf8(bytes).unwrap())
    }
}

fn harness() -> Harness {
    Harness::new(&clap_entry, c"org.oscairn.basic-synth", 48000.0, 64).unwrap()
}
fn param(h: &Harness, id: u32) -> f64 {
    let params = unsafe { h.extension::<clap_plugin_params>(CLAP_EXT_PARAMS.to_bytes_with_nul()) }.unwrap();
    let mut value = f64::NAN;
    assert!(unsafe { params.get_value.unwrap()(h.plugin(), id, &mut value) });
    value
}
unsafe extern "C" fn no_events(_: *const clap_input_events) -> u32 {
    0
}
unsafe extern "C" fn no_event(_: *const clap_input_events, _: u32) -> *const clap_event_header {
    null()
}
fn on(key: i16, channel: u8) -> Send {
    Send::Midi { time: 0, data: [0x90 | channel, key as u8, 100] }
}
fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |a, b| a.max(b.abs()))
}
/// One block: the main output's peak, and with `ring` the ring-out pairs' peaks.
fn run(h: &mut Harness, events: &[Send], ring: bool) -> (f32, f32, f32) {
    let mut buffers = [[0.0f32; 64]; 4];
    let mut channels = buffers.each_mut().map(|b| b.as_mut_ptr());
    let b = clap_audio_buffer { data32: channels.as_mut_ptr(), data64: null_mut(), channel_count: 4, latency: 0, constant_mask: 0 };
    if ring {
        unsafe { Table::new(h).y.ring_out.unwrap()(h.plugin(), &b) };
    }
    let mut out = vec![vec![0.0; 64]; 2];
    h.process(&mut [], &mut out, events);
    let pair = |c: usize| unsafe { peak(std::slice::from_raw_parts(channels[c], 64)) };
    (peak(&out[0]), pair(0), pair(2))
}

#[test]
fn sounds_are_prepared_from_values_and_presets_and_refused_with_reason() {
    let h = harness();
    let t = Table::new(&h);
    assert_eq!(unsafe { t.x.capacity.unwrap()(h.plugin()) }, 8);
    let quiet = t.prepare(c"Quiet", &[SoundParameter { id: 2, value: 0.25 }], None);
    assert_ne!(quiet, CLAP_INVALID_ID);
    let values = t.values(quiet);
    assert_eq!((values.len(), values[1], values[0], values[13]), (14, 0.25, 1.0, 0.12));
    for bad in [
        &[SoundParameter { id: 15, value: 0.0 }][..],
        &[SoundParameter { id: 1, value: 0.5 }, SoundParameter { id: 1, value: 0.5 }],
        &[SoundParameter { id: 4, value: 0.5 }],
        &[SoundParameter { id: 5, value: 51.0 }],
        &[SoundParameter { id: 1, value: f64::NAN }],
    ] {
        assert_eq!(t.prepare(c"Bad", bad, None), CLAP_INVALID_ID);
    }
    assert_eq!(t.prepare(c"Text", &[], Some(c"1 1")), CLAP_INVALID_ID, "no patch text");
    let warm = t.preset(c"Warm", c"warm");
    assert_eq!(t.values(warm)[..3], [0.15, 0.7, 0.5]);
    let vibrato = t.preset(c"Square vibrato", c"square-vibrato");
    assert_eq!((t.values(vibrato)[3], t.values(vibrato)[6]), (2.0, 70.0));
    assert_eq!(t.preset(c"None", c"none"), CLAP_INVALID_ID);
    // Seven slots beside the default one.
    let more: Vec<u32> = (0..5).map(|_| t.prepare(c"More", &[], None)).collect();
    assert!(more[..4].iter().all(|&id| id != CLAP_INVALID_ID) && more[4] == CLAP_INVALID_ID);
    // Its presets are listed through preset discovery.
    let factory = unsafe { clap_entry.get_factory.unwrap()(CLAP_PRESET_DISCOVERY_FACTORY_ID.as_ptr()) }.cast::<clap_preset_discovery_factory>();
    assert_eq!(unsafe { (*factory).count.unwrap()(factory) }, 1);
}

#[test]
fn a_selected_sound_plays_sets_the_parameters_and_its_values_are_read_while_unselected() {
    let mut h = harness();
    let t = Table::new(&h);
    let warm = t.preset(c"Warm", c"warm");
    let loud = t.prepare(c"Loud", &[SoundParameter { id: 8, value: 3.0 }], None);
    assert!(t.select(warm, -1) && t.select(loud, 2));
    assert!(t.values(warm).is_empty() && !t.discard(warm));
    // A flush is a boundary between blocks too: the selection takes effect without a block.
    let params = unsafe { h.extension::<clap_plugin_params>(CLAP_EXT_PARAMS.to_bytes_with_nul()) }.unwrap();
    let none = clap_input_events { ctx: null_mut(), size: Some(no_events), get: Some(no_event) };
    unsafe { params.flush.unwrap()(h.plugin(), &none, null()) };
    // Every channel playing it: the parameters are its values, and the host hears so.
    assert_eq!((param(&h, 1), param(&h, 2)), (0.15, 0.7));
    // In a block, the host hears the values.
    let bright = t.preset(c"Bright", c"bright");
    assert!(t.select(bright, -1) && t.select(loud, 2));
    run(&mut h, &[], false);
    assert_eq!(param(&h, 1), 0.9);
    assert!(h.sent().contains(&Sent::Event { time: 0, event: Event::Param { id: 1, value: 0.9, note: oscairn_plugin::Note::ANY } }));
    // Channel 2 plays Loud, the others Bright.
    assert!(run(&mut h, &[on(60, 2), on(60, 0)], false).0 > 0.0);
    assert!(t.select(0, -1));
    run(&mut h, &[Send::Midi { time: 0, data: [0x80, 60, 0] }, Send::Midi { time: 0, data: [0x82, 60, 0] }], false);
    for _ in 0..1000 {
        run(&mut h, &[], false);
    }
    assert!(t.discard(loud) && t.discard(warm) && t.discard(bright), "rung out and unselected");
}

#[test]
fn a_sound_is_saved_alone_on_main() {
    let h = harness();
    let t = Table::new(&h);
    let id = t.prepare(c"Bus \"3\"", &[SoundParameter { id: 8, value: 3.0 }, SoundParameter { id: 1, value: 0.5 }], None);
    let saved = t.save_sound(id).unwrap();
    assert_eq!(
        saved,
        "oscairn-synth-2\n1 \"Bus \\\"3\\\"\" 0.5 1 0.5 0 7 0 0 0 2 0 0.002 0.25 0.34999999999999998 0.12\n0\n0\n0\n0\n0\n0\n0\n0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 \n"
    );
    assert_eq!(t.save_sound(99), None);
    // Another instance takes it as a snapshot beside its own sounds.
    let other = harness();
    let o = Table::new(&other);
    let mut rest = saved.as_bytes();
    unsafe extern "C" fn read(s: *const oscairn_plugin::clap_sys::stream::clap_istream, to: *mut c_void, size: u64) -> i64 {
        let rest = unsafe { &mut *(*s).ctx.cast::<&[u8]>() };
        let n = rest.len().min(size as usize);
        unsafe { std::ptr::copy_nonoverlapping(rest.as_ptr(), to.cast(), n) };
        *rest = &rest[n..];
        n as i64
    }
    let s = oscairn_plugin::clap_sys::stream::clap_istream { ctx: (&raw mut rest).cast(), read: Some(read) };
    let mut ids = [0u32; 16];
    let mut message = [0 as c_char; 64];
    assert!(unsafe { o.y.prepare.unwrap()(other.plugin(), &s, ids.as_mut_ptr(), message.as_mut_ptr(), 64) });
    assert!(ids.iter().all(|&i| i == ids[0] && i != 0));
    assert_eq!(o.values(ids[0])[..1], [0.5]);
}

#[test]
fn a_retiring_sound_rings_out_then_is_choked_into_the_fading_pair() {
    let mut h = harness();
    let t = Table::new(&h);
    let other = t.prepare(c"Other", &[], None);
    assert!(run(&mut h, &[on(48, 0)], true).0 > 0.0);
    assert!(t.select(other, -1));
    // The held note's sound no channel plays any more goes to the first pair, not main.
    let (main, ring, fading) = run(&mut h, &[], true);
    assert!(main == 0.0 && ring > 0.0 && fading == 0.0, "{main} {ring} {fading}");
    // Without a ring-out buffer it plays on main.
    assert!(run(&mut h, &[], false).0 > 0.0);
    assert!(unsafe { t.y.choke_retiring.unwrap()(h.plugin()) });
    let (main, ring, fading) = run(&mut h, &[], true);
    assert!(main == 0.0 && ring == 0.0 && fading > 0.0, "{main} {ring} {fading}");
    // Choked over 3 ms: gone by the next blocks.
    for _ in 0..4 {
        run(&mut h, &[], true);
    }
    assert_eq!(run(&mut h, &[], true), (0.0, 0.0, 0.0));
}

#[test]
fn the_state_holds_every_sound_and_each_channel_s_choice() {
    let mut h = harness();
    let t = Table::new(&h);
    let warm = t.preset(c"Warm", c"warm");
    assert!(t.select(warm, 3));
    run(&mut h, &[], false);
    let saved = h.save().unwrap();
    let text = String::from_utf8(saved.clone()).unwrap();
    assert!(text.contains("\n1 \"Warm\" 0.14999999999999999 "), "{text}");
    assert!(text.ends_with("\n0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 \n"), "{text}");
    let mut other = harness();
    assert!(other.load(&saved));
    assert_eq!(other.save().unwrap(), saved);
    // Channel 3 plays Warm in the loaded instance too: its notes are darker than channel 0's.
    let a = run(&mut other, &[on(60, 0)], false).0;
    let mut fresh = harness();
    assert!(fresh.load(&saved));
    let b = run(&mut fresh, &[on(60, 3)], false).0;
    assert!(a != b, "{a} {b}");
}
