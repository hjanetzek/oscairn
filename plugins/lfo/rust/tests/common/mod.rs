// SPDX-License-Identifier: AGPL-3.0-or-later
//! A small host for the LFO crate's tests that answers the Oscairn event registry and records the
//! oscairn_event_param_target_t events the plugin sends. The SDK's testing Harness has no event registry,
//! so it cannot observe the LFO's output.
use oscairn_plugin::clap_sys::entry::clap_plugin_entry;
use oscairn_plugin::clap_sys::events::{
    clap_event_header, clap_event_midi, clap_event_note, clap_event_param_value,
    clap_event_transport, clap_input_events, clap_output_events, CLAP_CORE_EVENT_SPACE_ID,
    CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON, CLAP_EVENT_PARAM_VALUE,
};
use oscairn_plugin::clap_sys::ext::event_registry::{
    clap_host_event_registry, CLAP_EXT_EVENT_REGISTRY,
};
use oscairn_plugin::clap_sys::factory::plugin_factory::{
    clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID,
};
use oscairn_plugin::clap_sys::host::clap_host;
use oscairn_plugin::clap_sys::plugin::clap_plugin;
use oscairn_plugin::clap_sys::process::{clap_process, CLAP_PROCESS_CONTINUE};
use oscairn_plugin::sys;
use std::cell::RefCell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};

pub const SPACE: u16 = 7;
pub const ID: &CStr = c"org.oscairn.lfo";

#[repr(C)]
#[derive(Clone, Copy)]
pub union RawEvent {
    header: clap_event_header,
    note: clap_event_note,
    param: clap_event_param_value,
    midi: clap_event_midi,
}

fn header(time: u32, type_: u16, size: usize) -> clap_event_header {
    clap_event_header {
        size: size as u32,
        time,
        space_id: CLAP_CORE_EVENT_SPACE_ID,
        type_,
        flags: 0,
    }
}

pub fn param(time: u32, id: u32, value: f64) -> RawEvent {
    RawEvent {
        param: clap_event_param_value {
            header: header(
                time,
                CLAP_EVENT_PARAM_VALUE,
                std::mem::size_of::<clap_event_param_value>(),
            ),
            param_id: id,
            cookie: null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            value,
        },
    }
}

pub fn note_on(time: u32, id: i32, key: i16, velocity: f64) -> RawEvent {
    RawEvent {
        note: clap_event_note {
            header: header(
                time,
                CLAP_EVENT_NOTE_ON,
                std::mem::size_of::<clap_event_note>(),
            ),
            note_id: id,
            port_index: 0,
            channel: 0,
            key,
            velocity,
        },
    }
}

pub fn note_off(time: u32, id: i32, key: i16) -> RawEvent {
    RawEvent {
        note: clap_event_note {
            header: header(
                time,
                CLAP_EVENT_NOTE_OFF,
                std::mem::size_of::<clap_event_note>(),
            ),
            note_id: id,
            port_index: 0,
            channel: 0,
            key,
            velocity: 0.0,
        },
    }
}

pub fn midi(time: u32, data: [u8; 3]) -> RawEvent {
    RawEvent {
        midi: clap_event_midi {
            header: header(
                time,
                CLAP_EVENT_MIDI,
                std::mem::size_of::<clap_event_midi>(),
            ),
            port_index: 0,
            data,
        },
    }
}

struct InputList {
    events: Vec<RawEvent>,
}

unsafe extern "C" fn input_size(list: *const clap_input_events) -> u32 {
    // SAFETY: our list, its ctx our InputList.
    unsafe { (*(*list).ctx.cast::<InputList>()).events.len() as u32 }
}

unsafe extern "C" fn input_get(list: *const clap_input_events, i: u32) -> *const clap_event_header {
    // SAFETY: our list, its ctx our InputList; every RawEvent starts with its clap_event_header.
    let list = unsafe { &*(*list).ctx.cast::<InputList>() };
    list.events
        .get(i as usize)
        .map_or(null(), |e| (e as *const RawEvent).cast())
}

#[derive(Clone, Copy, Debug)]
pub struct Sent {
    pub time: u32,
    pub space_id: u16,
    pub type_: u16,
    pub lane: u32,
    pub mode: u32,
    pub note_id: i32,
    pub port_index: i16,
    pub channel: i16,
    pub key: i16,
    pub value: f64,
}

struct OutputList {
    events: RefCell<Vec<Sent>>,
}

unsafe extern "C" fn output_push(
    list: *const clap_output_events,
    h: *const clap_event_header,
) -> bool {
    if h.is_null() {
        return false;
    }
    // SAFETY: the host's output list and the plugin's event header for this call.
    let h = unsafe { &*h };
    if h.type_ != sys::OSCAIRN_EVENT_PARAM_TARGET as u16
        || h.space_id != SPACE
        || (h.size as usize) < std::mem::size_of::<sys::oscairn_event_param_target_t>()
    {
        return false;
    }
    // SAFETY: h heads a full oscairn_event_param_target_t in the registered space.
    let e = unsafe {
        std::ptr::read_unaligned(
            h as *const clap_event_header as *const sys::oscairn_event_param_target_t,
        )
    };
    let sent = Sent {
        time: e.header.time,
        space_id: e.header.space_id,
        type_: e.header.type_,
        lane: e.lane,
        mode: e.mode,
        note_id: e.note_id,
        port_index: e.port_index,
        channel: e.channel,
        key: e.key,
        value: e.value,
    };
    // SAFETY: our list, its ctx our OutputList.
    unsafe {
        (*(*list).ctx.cast::<OutputList>())
            .events
            .borrow_mut()
            .push(sent)
    };
    true
}

unsafe extern "C" fn host_extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    // SAFETY: the plugin's NUL-terminated extension id.
    if unsafe { CStr::from_ptr(id) } == CLAP_EXT_EVENT_REGISTRY {
        return std::ptr::from_ref(&HOST_REGISTRY).cast();
    }
    null()
}

unsafe extern "C" fn registry_query(
    _: *const clap_host,
    space_name: *const c_char,
    space_id: *mut u16,
) -> bool {
    if space_name.is_null() || space_id.is_null() {
        return false;
    }
    // SAFETY: the plugin's NUL-terminated space name and our out pointer.
    unsafe {
        if CStr::from_ptr(space_name).to_bytes() == b"oscairn.param-target" {
            *space_id = SPACE;
            true
        } else {
            false
        }
    }
}

static HOST_REGISTRY: clap_host_event_registry = clap_host_event_registry {
    query: Some(registry_query),
};

unsafe extern "C" fn host_request(_: *const clap_host) {}
unsafe extern "C" fn host_callback(_: *const clap_host) {}

/// A live LFO instance with a host that answers the param-target event space and records its output events.
pub struct OutputHost {
    plugin: *const clap_plugin,
    _host: Box<clap_host>,
    input: Box<InputList>,
    output: Box<OutputList>,
    frames: u32,
}

impl OutputHost {
    pub fn new(entry: &'static clap_plugin_entry, rate: f64, max_frames: u32) -> OutputHost {
        let host = Box::new(clap_host {
            clap_version: oscairn_plugin::CLAP_VERSION,
            host_data: null_mut(),
            name: c"lfo test host".as_ptr(),
            vendor: c"".as_ptr(),
            url: c"".as_ptr(),
            version: c"0".as_ptr(),
            get_extension: Some(host_extension),
            request_restart: Some(host_request),
            request_process: Some(host_request),
            request_callback: Some(host_callback),
        });
        // SAFETY: the plugin's entry and factory, called as CLAP orders them, on this (the main) thread.
        let plugin = unsafe {
            assert!((entry.init.expect("init"))(c"".as_ptr()));
            let factory =
                (entry.get_factory.expect("get_factory"))(CLAP_PLUGIN_FACTORY_ID.as_ptr())
                    .cast::<clap_plugin_factory>();
            let factory = factory.as_ref().expect("factory");
            let plugin =
                (factory.create_plugin.expect("create_plugin"))(factory, &*host, ID.as_ptr());
            assert!(!plugin.is_null());
            let p = &*plugin;
            assert!((p.init.expect("plugin init"))(plugin));
            assert!((p.activate.expect("activate"))(plugin, rate, 1, max_frames));
            assert!((p.start_processing.expect("start_processing"))(plugin));
            plugin
        };
        OutputHost {
            plugin,
            _host: host,
            input: Box::new(InputList {
                events: Vec::with_capacity(4096),
            }),
            output: Box::new(OutputList {
                events: RefCell::new(Vec::with_capacity(4096)),
            }),
            frames: max_frames,
        }
    }

    /// Processes one block of `frames` (at most the activation maximum) and returns how many events the plugin sent.
    pub fn process(
        &mut self,
        frames: u32,
        events: &[RawEvent],
        transport: Option<&clap_event_transport>,
    ) -> usize {
        assert!(frames <= self.frames);
        self.input.events.clear();
        self.input.events.extend_from_slice(events);
        self.output.events.borrow_mut().clear();
        let input = clap_input_events {
            ctx: std::ptr::from_mut(&mut *self.input).cast(),
            size: Some(input_size),
            get: Some(input_get),
        };
        let output = clap_output_events {
            ctx: std::ptr::from_mut(&mut *self.output).cast(),
            try_push: Some(output_push),
        };
        let process = clap_process {
            steady_time: 0,
            frames_count: frames,
            transport: transport.map_or(null(), |t| t as *const _),
            audio_inputs: null(),
            audio_outputs: null_mut(),
            audio_inputs_count: 0,
            audio_outputs_count: 0,
            in_events: &input,
            out_events: &output,
        };
        // SAFETY: the live plugin, our process structure and event lists for this call.
        let status = unsafe {
            (self
                .plugin
                .as_ref()
                .expect("plugin")
                .process
                .expect("process"))(self.plugin, &process)
        };
        assert_eq!(status, CLAP_PROCESS_CONTINUE);
        self.output.events.borrow().len()
    }

    /// The events from the last processed block.
    pub fn last_events(&self) -> Vec<Sent> {
        self.output.events.borrow().clone()
    }
}

impl Drop for OutputHost {
    fn drop(&mut self) {
        // SAFETY: the live plugin this host created, destroyed once on the main thread.
        unsafe {
            if let Some(destroy) = (*self.plugin).destroy {
                destroy(self.plugin);
            }
        }
    }
}

pub fn transport(playing: bool, tempo: f64, beats: i64) -> clap_event_transport {
    let mut flags = 0u32;
    if playing {
        flags |= oscairn_plugin::clap_sys::events::CLAP_TRANSPORT_IS_PLAYING;
    }
    flags |= oscairn_plugin::clap_sys::events::CLAP_TRANSPORT_HAS_BEATS_TIMELINE;
    flags |= oscairn_plugin::clap_sys::events::CLAP_TRANSPORT_HAS_TEMPO;
    clap_event_transport {
        header: clap_event_header {
            size: std::mem::size_of::<clap_event_transport>() as u32,
            time: 0,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: oscairn_plugin::clap_sys::events::CLAP_EVENT_TRANSPORT,
            flags: 0,
        },
        flags,
        song_pos_beats: beats,
        song_pos_seconds: 0,
        tempo,
        tempo_inc: 0.0,
        loop_start_beats: 0,
        loop_end_beats: 0,
        loop_start_seconds: 0,
        loop_end_seconds: 0,
        bar_start: 0,
        bar_number: 0,
        tsig_num: 4,
        tsig_denom: 4,
    }
}
