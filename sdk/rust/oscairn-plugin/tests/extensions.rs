// SPDX-License-Identifier: MIT
//! The extensions beyond parameters, ports and state, each through the table a host reads: item choice and instance
//! texts while a block runs, events out, beat and harmony, editor tabs, presets, port activation.
// Every unsafe call here: a table the header gives for its id, on a live plugin, with strings and out values of our own
// that live through the call.
#![allow(clippy::undocumented_unsafe_blocks)]
use oscairn_plugin::clap_sys::ext::audio_ports_activation::{clap_plugin_audio_ports_activation, CLAP_EXT_AUDIO_PORTS_ACTIVATION};
use oscairn_plugin::clap_sys::ext::params::{clap_plugin_params, CLAP_EXT_PARAMS};
use oscairn_plugin::clap_sys::ext::preset_load::{clap_plugin_preset_load, CLAP_EXT_PRESET_LOAD};
use oscairn_plugin::clap_sys::factory::preset_discovery::*;
use oscairn_plugin::clap_sys::process::CLAP_PROCESS_ERROR;
use oscairn_plugin::clap_sys::universal_plugin_id::clap_universal_plugin_id;
use oscairn_plugin::contexts::SoundContexts;
use oscairn_plugin::testing::{Harness, Send, Sent};
use oscairn_plugin::*;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const MODEL: u32 = 1;
const LEVEL: u32 = 2;
const WAVE: u32 = 3;
const HIDER: u32 = 4;
/// A Hider value whose block does not end until the test lets it.
const HOLD: f64 = 0.125;

/// The side the main thread reaches while a block runs.
#[derive(Default)]
struct Choice {
    item: Mutex<Option<Item>>,
}
impl MainThread for Choice {
    fn value_to_text(&self, id: u32, value: f64) -> Option<String> {
        let item = self.item.lock().unwrap();
        (id == MODEL && value >= 1.0).then(|| item.as_ref().map(|i| i.name.clone())).flatten()
    }
    fn text_to_value(&self, id: u32, text: &str) -> Option<f64> {
        (id == MODEL && self.item.lock().unwrap().as_ref().is_some_and(|i| i.name == text)).then_some(1.0)
    }
    fn set_item(&self, picker: &str, type_: &str, item: Option<&Item>, params: &Params) -> Result<(), String> {
        if picker != "model" || type_ != "test.model" {
            return Err("no such picker".into());
        }
        if item.is_some_and(|i| i.version > 1) {
            return Err("é".repeat(40)); // longer than a small host buffer, cut inside a character
        }
        params.set(MODEL, f64::from(item.is_some()));
        *self.item.lock().unwrap() = item.cloned();
        Ok(())
    }
    fn item(&self, picker: &str) -> Option<(String, String)> {
        self.item.lock().unwrap().as_ref().filter(|_| picker == "model").map(|i| (i.id.clone(), i.sha256.clone()))
    }
}

static IN_RENDER: AtomicBool = AtomicBool::new(false);
static HOLD_RENDER: AtomicBool = AtomicBool::new(false);

struct Everything {
    choice: Arc<Choice>,
    sysex: usize,
    log: Vec<(u32, Event)>,
    hide: bool,
}

impl Plugin for Everything {
    const DESCRIPTOR: Descriptor = Descriptor { id: c"test.everything", name: c"Everything", ..Descriptor::DEFAULT };
    const PARAMS: &'static [Param] = &[
        Param::new(MODEL, "Model", 0.0, 1.0, 0.0).stepped(),
        Param::new(LEVEL, "Level", 0.0, 1.0, 0.5).widget(sys::oscairn_widget::OSCAIRN_WIDGET_KNOB).tab(11),
        Param::new(WAVE, "Wave", -1.0, 1.0, 0.0).labels(&["Sine", "Saw", "Other"]).icons(&[
            sys::oscairn_icon::OSCAIRN_ICON_SINE,
            sys::oscairn_icon::OSCAIRN_ICON_SAW,
            0,
        ]),
        Param::new(HIDER, "Hider", 0.0, 1.0, 0.0),
    ];
    const AUDIO_INPUTS: &'static [AudioPort] = &[AudioPort::STEREO];
    const AUDIO_OUTPUTS: &'static [AudioPort] = &[AudioPort::STEREO];
    const NOTE_INPUTS: &'static [NotePort] = &[NotePort::CLAP_AND_MIDI];
    const NOTE_OUTPUTS: &'static [NotePort] = &[NotePort::CLAP_AND_MIDI];
    const ITEM_CHOICE: bool = true;
    const PRESET_LOAD: bool = true;
    const PORT_ACTIVATION: bool = true;
    const BEAT_EVENTS: bool = true;
    const HARMONY_EVENTS: bool = true;
    const LANES: &'static [Lane] = &[Lane { lane: 7, name: "Steps" }];
    const TABS: &'static [Tab] = &[Tab { id: 10, parent: 0, name: "Main" }, Tab { id: 11, parent: 10, name: "Level" }];

    fn new(_: Host) -> Self {
        Everything { choice: Arc::default(), sysex: 0, log: Vec::with_capacity(64), hide: false }
    }
    fn main_thread(&self) -> Option<Arc<dyn MainThread>> {
        Some(self.choice.clone())
    }
    fn begin_block(&mut self, _: &mut Block) {
        self.log.clear();
        self.sysex = 0;
    }
    fn sysex(&mut self, _: u16, data: &[u8], _: &mut Block) {
        self.sysex += data.len();
    }
    fn event(&mut self, e: &Event, block: &mut Block) {
        self.log.push((block.offset(), *e));
        match *e {
            // Echoes a note an octave up, two samples later, and drives the lane with its velocity.
            Event::NoteOn { note, velocity } => {
                assert!(block.param_target(7, TargetMode::Modulate, velocity, note, 0));
                assert!(!block.param_target(7, TargetMode::Set, f64::NAN, note, 0));
                assert!(block.send(&Event::NoteOn { note: Note { key: note.key + 12, ..note }, velocity }, 2));
            }
            Event::Param { id: HIDER, value, .. } => self.hide = value > 0.5,
            _ => {}
        }
    }
    fn render(&mut self, block: &mut Block) {
        if block.param(HIDER) == HOLD {
            IN_RENDER.store(true, SeqCst);
            while HOLD_RENDER.load(SeqCst) {
                std::thread::yield_now();
            }
        }
        let beat = self.log.iter().any(|l| matches!(l, (0, Event::Beat { beats: 5, tempo }) if *tempo == 90.0));
        let harmony = self.log.iter().any(|l| matches!(l, (3, Event::Harmony(h)) if h.key_root == 2 && h.held == [1, 2]));
        let tempo = block.transport().map_or(0.0, |t| t.tempo as f32);
        let marks = [f32::from(u8::from(beat)), f32::from(u8::from(harmony)), self.sysex as f32, f32::from(u8::from(block.output_active(0))), tempo];
        if let Some(out) = block.output(0, 0) {
            for (x, m) in out.iter_mut().zip(marks) {
                *x = m;
            }
        }
        if self.sysex > 0 && block.frames() > 0 {
            assert!(block.gesture(LEVEL, true, 0));
            assert!(block.send(&Event::Param { id: LEVEL, value: 2.0, note: Note::ANY }, 1));
            assert!(block.gesture(LEVEL, false, u32::MAX));
            assert!(block.send_sysex(0, &[0xf0, 1, 0xf7], 0));
            // What a plugin must not send is refused.
            assert!(!block.gesture(99, true, 0));
            assert!(!block.send(&Event::Param { id: 99, value: 0.0, note: Note::ANY }, 0));
            assert!(!block.send(&Event::Param { id: LEVEL, value: f64::NAN, note: Note::ANY }, 0));
            assert!(!block.send(&Event::Beat { beats: 0, tempo: 120.0 }, 0));
        }
    }
    fn param_hidden(&self, id: u32) -> Option<bool> {
        (id == LEVEL && self.hide).then_some(true)
    }
    fn seconds(id: u32, value: f64) -> Option<f64> {
        (id == LEVEL).then_some(1.0 / value)
    }
    fn algorithm(id: u32, value: u32) -> Option<Algorithm> {
        (id == WAVE).then(|| Algorithm { carriers: value as u8, ..Algorithm::default() })
    }
    fn load_preset(&mut self, location: PresetLocation, key: Option<&str>, params: &Params) -> Result<(), String> {
        assert_eq!(params.get(LEVEL), 0.5, "a preset starts from the defaults");
        match (location, key) {
            (PresetLocation::Plugin, Some("loud")) => params.set(LEVEL, 1.0),
            (PresetLocation::Plugin, None) => true,
            (PresetLocation::Plugin, Some("between")) => params.set_exact(WAVE, 0.4),
            _ => {
                params.set(LEVEL, 0.0);
                return Err("no such preset".into());
            }
        };
        Ok(())
    }
}

/// Says it has sounds and gives none: refused at init rather than offered broken.
struct NoSounds;
impl Plugin for NoSounds {
    const DESCRIPTOR: Descriptor = Descriptor { id: c"test.no-sounds", name: c"No sounds", ..Descriptor::DEFAULT };
    const SOUND_CONTEXTS: bool = true;
    fn new(_: Host) -> Self {
        NoSounds
    }
    fn render(&mut self, _: &mut Block) {}
    fn sound_contexts(&self) -> Option<Arc<dyn SoundContexts>> {
        None
    }
}

struct Factory;
impl Presets for Factory {
    const ID: &'static CStr = c"test.presets";
    const NAME: &'static CStr = c"Test presets";
    const VENDOR: &'static CStr = c"Oscairn";
    const PLUGIN_ID: &'static CStr = c"test.everything";
    fn declare(to: &mut Declarations) {
        to.inside("Factory");
        to.files("Patches", "/patches", "fxp", CLAP_PRESET_DISCOVERY_IS_USER_CONTENT);
    }
    fn list(location: PresetLocation, to: &mut Listing) {
        match location {
            PresetLocation::Plugin => {
                assert!(to.add("Loud", Some("loud")));
                assert!(!to.add("Refused", Some("refused")), "the host stops after one");
                assert!(!to.add("Never", None));
            }
            PresetLocation::File(path) => to.error(&format!("cannot read {path}")),
        }
    }
}

oscairn_plugin::entry!(Everything, NoSounds; presets = Factory);

fn harness() -> Harness {
    Harness::new(&clap_entry, c"test.everything", 48000.0, 64).unwrap()
}
fn stereo(n: usize) -> Vec<Vec<f32>> {
    vec![vec![0.0; n]; 2]
}
fn string(p: *const c_char) -> String {
    // SAFETY: the tests pass live NUL-terminated strings, or null.
    if p.is_null() {
        "(null)".into()
    } else {
        unsafe { CStr::from_ptr(p) }.to_str().unwrap().into()
    }
}
fn item(name: &str, version: u32) -> sys::oscairn_item {
    let mut i = sys::oscairn_item { version, ..Default::default() };
    for (to, from) in [(&mut i.name[..], name), (&mut i.id[..], "org.model"), (&mut i.sha256[..], &"a".repeat(64))] {
        for (t, b) in to.iter_mut().zip(from.bytes()) {
            *t = b as c_char;
        }
    }
    i
}

#[test]
fn an_item_is_chosen_and_named_while_a_block_runs() {
    let mut h = harness();
    // SAFETY: each table is the one its header gives for the id; strings and buffers are ours, live through each call.
    unsafe {
        let p = std::ptr::from_ref(h.plugin()) as usize;
        let x = *h.extension::<sys::oscairn_plugin_item_choice>(sys::OSCAIRN_EXT_ITEM_CHOICE).unwrap();
        let params = *h.extension::<clap_plugin_params>(CLAP_EXT_PARAMS.to_bytes_with_nul()).unwrap();
        let (set, get) = (x.set_item.unwrap(), x.get_item.unwrap());
        let mut message = [1 as c_char; 16];

        // The render waits for us: with the choice behind the plugin's lock this would never end.
        HOLD_RENDER.store(true, SeqCst);
        let main = std::thread::spawn(move || {
            let p = p as *const clap_sys::plugin::clap_plugin;
            while !IN_RENDER.load(SeqCst) {
                std::thread::yield_now();
            }
            let done = Arc::new(AtomicBool::new(false));
            let watch = done.clone();
            let guard = std::thread::spawn(move || {
                for _ in 0..500 {
                    if watch.load(SeqCst) {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                HOLD_RENDER.store(false, SeqCst); // let a failing test end
                false
            });
            let ok = set(p, c"model".as_ptr(), c"test.model".as_ptr(), &item("Leslie", 1), null_mut(), 0);
            let mut name = [0 as c_char; 32];
            params.value_to_text.unwrap()(p, MODEL, 1.0, name.as_mut_ptr(), 32);
            done.store(true, SeqCst);
            let in_time = guard.join().unwrap();
            HOLD_RENDER.store(false, SeqCst);
            (ok, string(name.as_ptr()), in_time)
        });
        h.process(&mut stereo(8), &mut stereo(8), &[Send::Param { time: 0, id: HIDER, value: HOLD }]);
        assert_eq!(main.join().unwrap(), (true, "Leslie".into(), true));
        assert!(h.marked_dirty(), "the host is told the state changed");

        let p = h.plugin();
        let mut value = 0.0;
        assert!(params.get_value.unwrap()(p, MODEL, &mut value) && value == 1.0, "set_item set the parameter");
        assert!(params.text_to_value.unwrap()(p, MODEL, c"Leslie".as_ptr(), &mut value) && value == 1.0);
        assert!(params.text_to_value.unwrap()(p, MODEL, c"0".as_ptr(), &mut value) && value == 0.0, "others fall back");
        let (mut id, mut sha) = ([0 as c_char; 65], [0 as c_char; 65]);
        assert!(get(p, c"model".as_ptr(), id.as_mut_ptr(), sha.as_mut_ptr()));
        assert_eq!((string(id.as_ptr()), string(sha.as_ptr())), ("org.model".into(), "a".repeat(64)));
        assert!(!get(p, c"other".as_ptr(), id.as_mut_ptr(), sha.as_mut_ptr()));
        assert!(!get(p, null(), id.as_mut_ptr(), sha.as_mut_ptr()));

        // A refusal changes nothing, and its reason is cut at a whole character.
        assert!(!set(p, c"model".as_ptr(), c"test.model".as_ptr(), &item("New", 2), message.as_mut_ptr(), 16));
        assert_eq!(string(message.as_ptr()), "é".repeat(7));
        assert!(!set(p, null(), c"test.model".as_ptr(), null(), null_mut(), 0));
        assert!(!h.marked_dirty());
        let p = h.plugin();
        assert!(get(p, c"model".as_ptr(), id.as_mut_ptr(), sha.as_mut_ptr()));
        assert!(set(p, c"model".as_ptr(), c"test.model".as_ptr(), null(), null_mut(), 0), "the built-in model");
        assert!(!get(p, c"model".as_ptr(), id.as_mut_ptr(), sha.as_mut_ptr()));
    }
}

#[test]
fn beat_harmony_and_sysex_arrive_and_events_go_out() {
    let mut h = harness();
    let mut out = stereo(8);
    let harmony = sys::oscairn_harmony { key_root: 2, held: [1, 2], ..Default::default() };
    h.process(
        &mut stereo(8),
        &mut out,
        &[Send::Beat { time: 0, beats: 5, tempo: 90.0 }, Send::Harmony { time: 3, harmony }, Send::Sysex { time: 3, data: &[0xf0, 0x7e, 0xf7] }],
    );
    assert_eq!(&out[0][3..], &[1.0, 1.0, 3.0, 1.0, 0.0], "beat at 0, harmony at its sample, sysex, port active, no transport");
    // Out of a run that starts at sample 3: the times are the block's, capped at its end, and a value is clamped.
    let level = Event::Param { id: LEVEL, value: 1.0, note: Note::ANY };
    assert_eq!(
        h.sent(),
        [
            Sent::Gesture { time: 3, id: LEVEL, begin: true },
            Sent::Event { time: 4, event: level },
            Sent::Gesture { time: 8, id: LEVEL, begin: false },
            Sent::Sysex { time: 3, size: 3 },
        ]
    );
    let saved = h.save().unwrap();

    h.process(&mut stereo(8), &mut out, &[Send::NoteOn { time: 5, id: 9, key: 60, velocity: 0.25 }]);
    let note = Note { id: 9, port: 0, channel: 0, key: 60 };
    assert_eq!(
        h.sent(),
        [
            Sent::Target { time: 5, lane: 7, mode: TargetMode::Modulate, value: 0.25, note },
            Sent::Event { time: 7, event: Event::NoteOn { note: Note { key: 72, ..note }, velocity: 0.25 } },
        ]
    );
    h.process(&mut stereo(8), &mut out, &[Send::Transport { time: 3, tempo: 90.0 }]);
    assert_eq!(out[0][7], 90.0, "the transport from its sample on");
    // The parameter the plugin changed itself is the one its state keeps.
    let mut again = harness();
    assert!(again.load(&saved));
    assert_eq!(again.save(), Some(saved));
}

#[test]
fn a_port_is_active_until_the_host_says_not() {
    let mut h = harness();
    // SAFETY: the table CLAP gives for the id.
    let set = unsafe { h.extension::<clap_plugin_audio_ports_activation>(CLAP_EXT_AUDIO_PORTS_ACTIVATION.to_bytes_with_nul()) }.unwrap().set_active.unwrap();
    let mut out = stereo(8);
    // SAFETY: the live plugin.
    assert!(
        unsafe { set(h.plugin(), false, 0, false, 32) }
            && !unsafe { set(h.plugin(), false, 1, false, 32) }
            && !unsafe { set(h.plugin(), true, u32::MAX, false, 32) }
    );
    h.process(&mut stereo(8), &mut out, &[]);
    assert_eq!(out[0][3], 0.0);
    // SAFETY: as above.
    assert!(unsafe { set(h.plugin(), false, 0, true, 32) });
    h.process(&mut stereo(8), &mut out, &[]);
    assert_eq!(out[0][3], 1.0);
}

#[test]
fn the_editor_reads_tabs_icons_seconds_and_algorithms() {
    let mut h = harness();
    h.process(&mut stereo(8), &mut stereo(8), &[]);
    // SAFETY: the table ui.h gives for the id; our out values.
    unsafe {
        let ui = *h.extension::<sys::oscairn_plugin_ui>(sys::OSCAIRN_EXT_UI).unwrap();
        let p = std::ptr::from_ref(h.plugin());
        assert_eq!(ui.tab_count.unwrap()(p), 2);
        let mut tab: sys::oscairn_ui_tab = std::mem::zeroed();
        assert!(ui.tab.unwrap()(p, 1, &mut tab) && !ui.tab.unwrap()(p, 2, &mut tab) && !ui.tab.unwrap()(p, 0, null_mut()));
        assert_eq!((tab.id, tab.parent, string(tab.name.as_ptr())), (11, 10, "Level".into()));
        let mut n = 0;
        assert!(ui.param_tab.unwrap()(p, LEVEL, &mut n) && n == 11 && !ui.param_tab.unwrap()(p, WAVE, &mut n));
        let mut icon = |value| ui.value_icon.unwrap()(p, WAVE, value, &mut n).then_some(n);
        assert_eq!([-1.0, 0.0, 1.0, 9.0, -9.0, f64::NAN].map(&mut icon), [Some(1), Some(3), None, None, None, None]);
        let mut s = 0.0;
        assert!(ui.seconds.unwrap()(p, LEVEL, 0.5, &mut s) && s == 2.0);
        assert!(!ui.seconds.unwrap()(p, LEVEL, 0.0, &mut s) && !ui.seconds.unwrap()(p, WAVE, 0.0, &mut s), "not finite, none");
        let mut a = Algorithm::default();
        assert!(ui.algorithm.unwrap()(p, WAVE, 6, &mut a) && a.carriers == 6 && !ui.algorithm.unwrap()(p, LEVEL, 6, &mut a));

        // A parameter hidden at run time gives up its hint with its flag.
        let mut hint: sys::oscairn_param_hint = std::mem::zeroed();
        assert!(ui.param_hint.unwrap()(p, LEVEL, &mut hint));
        h.process(&mut stereo(8), &mut stereo(8), &[Send::Param { time: 0, id: HIDER, value: 1.0 }]);
        assert!(!ui.param_hint.unwrap()(p, LEVEL, &mut hint));
        let lanes = *h.extension::<sys::oscairn_plugin_param_target_lanes>(sys::OSCAIRN_EXT_PARAM_TARGET_LANES).unwrap();
        let mut lane: sys::oscairn_param_target_lane_info = std::mem::zeroed();
        assert!(lanes.count.unwrap()(p) == 1 && lanes.get.unwrap()(p, 0, &mut lane) && !lanes.get.unwrap()(p, 1, &mut lane));
        assert_eq!((lane.lane, string(lane.name.as_ptr())), (7, "Steps".into()));
    }
}

#[test]
fn a_preset_replaces_the_parameters_or_leaves_them() {
    let mut h = harness();
    h.process(&mut stereo(8), &mut stereo(8), &[Send::Param { time: 0, id: LEVEL, value: 0.25 }]);
    // SAFETY: the tables CLAP gives for the ids; our strings.
    unsafe {
        let load = h.extension::<clap_plugin_preset_load>(CLAP_EXT_PRESET_LOAD.to_bytes_with_nul()).unwrap().from_location.unwrap();
        let params = *h.extension::<clap_plugin_params>(CLAP_EXT_PARAMS.to_bytes_with_nul()).unwrap();
        let p = h.plugin();
        let level = || {
            let mut v = 0.0;
            assert!(params.get_value.unwrap()(p, LEVEL, &mut v));
            v
        };
        let (inside, file) = (CLAP_PRESET_DISCOVERY_LOCATION_PLUGIN, CLAP_PRESET_DISCOVERY_LOCATION_FILE);
        assert!(!load(p, inside, null(), c"none".as_ptr()));
        assert!(!load(p, inside, c"/x".as_ptr(), c"loud".as_ptr()), "a path for one inside the plugin");
        assert!(!load(p, inside, null(), c"\xff".as_ptr()), "a key that is not text is not one missing");
        assert!(!load(p, file, null(), null()) && !load(p, 9, null(), c"loud".as_ptr()));
        assert_eq!(level(), 0.25);
        assert!(load(p, inside, null(), c"loud".as_ptr()));
        assert_eq!(level(), 1.0);
        // A value stored exactly, between two steps, comes back so after a refusal.
        assert!(load(p, inside, null(), c"between".as_ptr()) && !load(p, inside, null(), c"none".as_ptr()));
        let mut v = 0.0;
        assert!(params.get_value.unwrap()(p, WAVE, &mut v));
        assert_eq!(v, 0.4);
    }
}

static LOCATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LISTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BEGUN: AtomicU32 = AtomicU32::new(0);
unsafe extern "C" fn filetype(_: *const clap_preset_discovery_indexer, t: *const clap_preset_discovery_filetype) -> bool {
    LOCATIONS.lock().unwrap().push(string(unsafe { (*t).file_extension }));
    true
}
unsafe extern "C" fn location(_: *const clap_preset_discovery_indexer, l: *const clap_preset_discovery_location) -> bool {
    let l = unsafe { &*l };
    LOCATIONS.lock().unwrap().push(format!("{} {} {} {}", l.kind, string(l.name), string(l.location), l.flags));
    true
}
unsafe extern "C" fn no_extension(_: *const clap_preset_discovery_indexer, _: *const c_char) -> *const c_void {
    null()
}
unsafe extern "C" fn on_error(_: *const clap_preset_discovery_metadata_receiver, _: i32, m: *const c_char) {
    LISTED.lock().unwrap().push(string(m));
}
unsafe extern "C" fn begin(_: *const clap_preset_discovery_metadata_receiver, name: *const c_char, key: *const c_char) -> bool {
    LISTED.lock().unwrap().push(format!("{} {}", string(name), string(key)));
    BEGUN.fetch_add(1, SeqCst) == 0
}
unsafe extern "C" fn plugin_id(_: *const clap_preset_discovery_metadata_receiver, id: *const clap_universal_plugin_id) {
    LISTED.lock().unwrap().push(string(unsafe { (*id).id }));
}

#[test]
fn presets_are_declared_and_listed() {
    let indexer = clap_preset_discovery_indexer {
        clap_version: CLAP_VERSION,
        name: c"".as_ptr(),
        vendor: c"".as_ptr(),
        url: c"".as_ptr(),
        version: c"".as_ptr(),
        indexer_data: null_mut(),
        declare_filetype: Some(filetype),
        declare_location: Some(location),
        declare_soundpack: None,
        get_extension: Some(no_extension),
    };
    let receiver = clap_preset_discovery_metadata_receiver {
        receiver_data: null_mut(),
        on_error: Some(on_error),
        begin_preset: Some(begin),
        add_plugin_id: Some(plugin_id),
        set_soundpack_id: None,
        set_flags: None,
        add_creator: None,
        set_description: None,
        set_timestamps: None,
        add_feature: None,
        add_extra_info: None,
    };
    // SAFETY: the entry's factory called as CLAP orders it, with our indexer and receiver live throughout.
    unsafe {
        let get = clap_entry.get_factory.unwrap();
        assert!(get(c"unknown".as_ptr()).is_null() && get(null()).is_null());
        let f = get(CLAP_PRESET_DISCOVERY_FACTORY_ID.as_ptr()).cast::<clap_preset_discovery_factory>();
        assert_eq!((*f).count.unwrap()(f), 1);
        let d = (*f).get_descriptor.unwrap();
        assert!(string((*d(f, 0)).id) == "test.presets" && d(f, 1).is_null());
        let create = (*f).create.unwrap();
        assert!(create(f, &indexer, c"other".as_ptr()).is_null() && create(f, null(), c"test.presets".as_ptr()).is_null());
        let p = create(f, &indexer, c"test.presets".as_ptr());
        assert!((*p).init.unwrap()(p));
        assert_eq!(*LOCATIONS.lock().unwrap(), ["1 Factory (null) 1", "fxp", "0 Patches /patches 2"]);
        let list = (*p).get_metadata.unwrap();
        assert!(list(p, CLAP_PRESET_DISCOVERY_LOCATION_PLUGIN, null(), &receiver));
        assert!(list(p, CLAP_PRESET_DISCOVERY_LOCATION_FILE, c"/a.fxp".as_ptr(), &receiver));
        assert!(!list(p, CLAP_PRESET_DISCOVERY_LOCATION_FILE, null(), &receiver) && !list(p, 7, null(), &receiver));
        assert_eq!(*LISTED.lock().unwrap(), ["Loud loud", "test.everything", "Refused refused", "cannot read /a.fxp"]);
        (*p).destroy.unwrap()(p);
    }
}

#[test]
fn the_binarys_path_is_the_hosts() {
    drop(harness()); // gives none
    assert_eq!(plugin_path(), None);
    // SAFETY: the entry's init as CLAP has it, with our string.
    assert!(unsafe { clap_entry.init.unwrap()(c"/plugins/Test.clap".as_ptr()) });
    assert_eq!(plugin_path(), Some(std::path::Path::new("/plugins/Test.clap")));
}

#[test]
fn a_plugin_without_the_sounds_it_offers_is_refused() {
    assert!(Harness::new(&clap_entry, c"test.no-sounds", 48000.0, 64).is_err());
    assert_ne!(harness().process(&mut stereo(8), &mut stereo(8), &[]).0, CLAP_PROCESS_ERROR);
}
