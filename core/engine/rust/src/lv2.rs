// SPDX-License-Identifier: AGPL-3.0-or-later
//! An LV2 bundle in a graph rendering offline: the Rust LV2 host (core/lv2-host/rust) called directly, as RustHost.cpp's
//! PluginHost calls it for the C++ graph. What LV2 has none of (sound contexts, a window, workers) is answered as for a
//! plugin with none, by an Instance that hosts nothing and holds the description.
//!
//! shortcut: offline only, with no sound asset store and no snapshots; needed when the Session is to play LV2.
use clap_sys::events::clap_event_transport;
use oscairn_clap_host::event::Event;
use oscairn_clap_host::{Descriptor, Failure, Instance, Parameter, Port, StandInPlugin, Statistics};
use oscairn_lv2_urids::clap as lv2;
use std::cell::UnsafeCell;
use std::ffi::CString;
use std::ops::Deref;

// The LV2 host declares CLAP's structures for itself; both are CLAP's C layout.
const _: () = {
    assert!(size_of::<Event>() == size_of::<lv2::Event>() && align_of::<Event>() == align_of::<lv2::Event>());
    assert!(size_of::<clap_event_transport>() == size_of::<lv2::clap_event_transport_t>());
    assert!(align_of::<clap_event_transport>() == align_of::<lv2::clap_event_transport_t>());
};

pub struct Lv2Plugin {
    host: UnsafeCell<Box<oscairn_lv2_urids::Host>>,
    face: Instance,
}
// SAFETY: an offline graph is rendered and edited by one thread at a time (load refuses any other), so no two calls into
// the host overlap, whichever thread makes them.
unsafe impl Send for Lv2Plugin {}
// SAFETY: as Send.
unsafe impl Sync for Lv2Plugin {}

impl Deref for Lv2Plugin {
    type Target = Instance;
    fn deref(&self) -> &Instance {
        &self.face
    }
}

/// LV2's text may hold anything; a C string ends at its first NUL.
fn text(s: &str) -> CString {
    CString::new(s.split('\0').next().unwrap_or_default()).unwrap_or_default()
}
fn ports(from: &[lv2::Port]) -> Vec<Port> {
    from.iter().map(|p| Port { id: p.id, name: text(&p.name), channels: p.channels, flags: p.flags }).collect()
}

impl Lv2Plugin {
    pub fn load(path: &str, id: &str, rate: f64, frames: u32, offline: bool) -> Result<Lv2Plugin, Failure> {
        oscairn_clap_host::note_plugin_load();
        if !offline {
            return Err(Failure::runtime("LV2 plugins play in a Rust graph only when it renders offline"));
        }
        let host = oscairn_lv2_urids::load_lv2_plugin(path, id, rate, frames, lv2::ProcessingMode::Offline, lv2::Lv2BufferLimits::default()).map_err(Failure::runtime)?;
        let d = host.descriptor();
        let face = Instance::stand_in(StandInPlugin {
            descriptor: Descriptor {
                path: text(&d.path),
                id: text(&d.id),
                name: text(&d.name),
                vendor: text(&d.vendor),
                version: text(&d.version),
                description: text(&d.description),
                features: d.features.iter().map(|f| text(f)).collect(),
                lanes: Vec::new(),
            },
            inputs: ports(host.input_ports()),
            outputs: ports(host.output_ports()),
            note_inputs: host.note_input_ports(),
            note_outputs: host.note_output_ports(),
            parameters: host.parameters().iter().map(parameter).collect(),
            reason: String::new(),
        });
        Ok(Lv2Plugin { host: UnsafeCell::new(host), face })
    }
    fn host(&self) -> &oscairn_lv2_urids::Host {
        // SAFETY: no other call into the host is running (above).
        unsafe { &*self.host.get() }
    }
    #[allow(clippy::mut_from_ref)]
    fn host_mut(&self) -> &mut oscairn_lv2_urids::Host {
        // SAFETY: as host; each borrow ends with the call it is made for.
        unsafe { &mut *self.host.get() }
    }

    pub fn offline(&self) -> bool {
        true
    }
    // PluginHost's answers where a host cannot tell.
    pub fn takes_sysex(&self) -> bool {
        true
    }
    pub fn emits_sysex(&self) -> bool {
        true
    }
    pub fn wants_events(&self) -> u32 {
        3
    }
    pub fn value_rescans(&self) -> u64 {
        u64::MAX // PluginHost::unreportedValues
    }
    pub fn asleep(&self) -> bool {
        false
    }
    pub fn reconfigure(&self, _rate: f64, _frames: u32) -> Result<(), Failure> {
        Err(Failure::runtime("Plugin cannot change its sample rate"))
    }
    pub fn save_snapshot(&self, _directory: &str) -> Result<(), Failure> {
        Err(Failure::runtime("An LV2 plugin rendering offline has no snapshot"))
    }
    pub fn load_snapshot(&self, _directory: &str) -> Result<(), Failure> {
        Err(Failure::runtime("An LV2 plugin rendering offline has no snapshot"))
    }

    pub fn service(&self) {
        self.host_mut().service()
    }
    pub fn supports_state(&self) -> bool {
        self.host().supports_state()
    }
    pub fn save_state(&self, directory: &str) -> Result<(), Failure> {
        self.host_mut().save_state(directory).map_err(Failure::runtime)
    }
    pub fn load_state(&self, directory: &str) -> Result<(), Failure> {
        self.host_mut().load_state(directory).map_err(Failure::runtime)
    }
    pub fn presets(&self) -> Vec<(String, String)> {
        self.host_mut().presets().into_iter().map(|p| (p.uri, p.name)).collect()
    }
    pub fn load_preset(&self, uri: &str) -> Result<(), Failure> {
        self.host_mut().load_preset(uri).map_err(Failure::runtime)
    }
    pub fn parameter_value(&self, id: u32) -> f64 {
        self.host().parameter_value(id)
    }
    pub fn parameter_text(&self, id: u32, value: f64) -> Vec<u8> {
        self.host().parameter_text(id, value).into_bytes()
    }
    pub fn set_parameter(&self, id: u32, value: f64) -> bool {
        self.host_mut().set_parameter(id, value)
    }
    pub fn parameter_gesture(&self, id: u32, begin: bool) -> bool {
        self.host().parameter_gesture(id, begin)
    }
    pub fn send_event(&self, _e: &Event) -> bool {
        false
    }
    pub fn pop_output(&self) -> Option<Event> {
        None
    }
    pub fn statistics(&self) -> Statistics {
        let s = self.host().statistics();
        Statistics {
            blocks: s.blocks,
            dropped_events: s.dropped_events,
            process_errors: s.process_errors,
            last_microseconds: s.last_microseconds,
            maximum_microseconds: s.maximum_microseconds,
            deadline_misses: s.deadline_misses,
            control_silences: s.control_silences,
            idle_blocks: s.idle_blocks,
            restarts: s.restarts,
            cpu_microseconds: s.cpu_microseconds,
        }
    }
    pub fn panic(&self) {
        self.host().panic()
    }
    pub fn output_event_drops(&self) -> u64 {
        self.host().output_event_drops()
    }
    pub fn output_events(&self) -> &[Event] {
        let e = self.host().output_events();
        // SAFETY: the same 64 bytes, aligned alike (above).
        unsafe { std::slice::from_raw_parts(e.as_ptr().cast(), e.len()) }
    }
    /// # Safety
    /// As Instance::process.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn process(
        &self,
        inputs: *const *const f32,
        ni: u32,
        outputs: *const *mut f32,
        no: u32,
        frames: u32,
        events: *const Event,
        count: u32,
        transport: *const clap_event_transport,
    ) -> bool {
        // SAFETY: the caller's; the host reads the table of outputs only.
        unsafe { self.host_mut().process(inputs, ni, outputs.cast_mut(), no, frames, events.cast(), count, transport.cast()) }
    }
}

fn parameter(p: &lv2::Parameter) -> Parameter {
    Parameter {
        id: p.id,
        name: text(&p.name),
        module: text(&p.module),
        minimum: p.minimum,
        maximum: p.maximum,
        default_value: p.default_value,
        flags: p.flags,
        widget: 0,
        priority: 0,
        range_high: u32::MAX,
        group: 0,
        role: 0,
        view: 0,
        field: 0,
        index: 0,
        algorithms: Vec::new(),
        seconds: Vec::new(),
    }
}
