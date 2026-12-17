// SPDX-License-Identifier: AGPL-3.0-or-later
//! The LV2 host (`core/lv2-host/Host.cpp`): its shared state, accessors, control-thread calls and
//! destruction. Loading is in `load.rs`, the audio path in `run.rs`, state in `state.rs`.

use crate::clap::*;
use crate::lilv::*;
use crate::patch::{Patch, PropertyInfo, PropertyValue};
use crate::ports::Port;
use crate::state_bridge::{AssetReference, AssetResolver, LV2_Feature, LV2_State_Interface, LilvInstance};
use crate::state_files::TemporaryDirectory;
use crate::worker::Worker;
use crate::Urids;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

extern "C" {
    fn snprintf(s: *mut c_char, n: usize, format: *const c_char, ...) -> c_int;
}

/// `Lv2Host::Timed` (`Host.cpp:63`).
#[derive(Clone, Copy, Default)]
pub(crate) struct Timed {
    pub event: Event,
    pub order: u32,
}

/// The C++ `Lv2Host` (`Host.cpp:47-743`).
pub struct Host {
    pub(crate) world: *mut LilvWorld,
    pub(crate) instance: *mut LilvInstance,
    pub(crate) active: bool,
    pub(crate) plugin: *const LilvPlugin,
    pub(crate) state: *const LV2_State_Interface,
    pub(crate) state_port_error: bool,
    pub(crate) scratch: TemporaryDirectory,
    pub(crate) assets: Option<*mut dyn AssetResolver>,
    pub(crate) state_assets: BTreeMap<Vec<u8>, AssetReference>,
    pub(crate) patch: Option<Box<Patch>>,
    pub(crate) patch_input: u32,
    pub(crate) atom_object: u32,
    pub(crate) atom_blank: u32,
    pub(crate) gate: AtomicBool,
    pub(crate) state_busy: AtomicBool,
    pub(crate) resume_panic: AtomicBool,
    pub(crate) faulted: AtomicBool,
    pub(crate) state_silences: AtomicU64,
    pub(crate) descriptor: Descriptor,
    pub(crate) parameters: Vec<Parameter>,
    pub(crate) inputs: Vec<crate::clap::Port>,
    pub(crate) outputs: Vec<crate::clap::Port>,
    pub(crate) ports: Vec<Port>,
    pub(crate) values: Vec<AtomicU64>,
    pub(crate) note_inputs: u32,
    pub(crate) note_outputs: u32,
    pub(crate) mode: ProcessingMode,
    pub(crate) rate: f64,
    pub(crate) max_frames: u32,
    pub(crate) urids: Box<Urids>,
    pub(crate) worker: Box<Worker>,
    pub(crate) map: LV2_URID_Map,
    pub(crate) unmap: LV2_URID_Unmap,
    pub(crate) forge_uris: crate::patch::ForgeUris,
    pub(crate) sequence: u32,
    pub(crate) chunk: u32,
    pub(crate) frame_time: u32,
    pub(crate) midi: u32,
    pub(crate) position: u32,
    pub(crate) frame: u32,
    pub(crate) speed: u32,
    pub(crate) bpm: u32,
    pub(crate) beat: u32,
    pub(crate) bar: u32,
    pub(crate) bar_beat: u32,
    pub(crate) beat_unit: u32,
    pub(crate) beats_per_bar: u32,
    pub(crate) minimum: i32,
    pub(crate) maximum: i32,
    pub(crate) sequence_size: i32,
    pub(crate) sample_rate: f32,
    pub(crate) options: [LV2_Options_Option; 5],
    pub(crate) make_path: LV2_State_Make_Path,
    pub(crate) free_path: LV2_State_Free_Path,
    pub(crate) features: [LV2_Feature; 9],
    pub(crate) feature_pointers: [*const LV2_Feature; 10],
    pub(crate) commands: [Event; MAX_EVENTS],
    pub(crate) head: AtomicUsize,
    pub(crate) tail: AtomicUsize,
    pub(crate) ordered: Vec<Timed>,
    pub(crate) emitted: [Event; MAX_BLOCK_EVENTS],
    pub(crate) emitted_count: u32,
    pub(crate) input_panic: bool,
    pub(crate) output_panic: bool,
    pub(crate) blocks: AtomicU64,
    pub(crate) drops: AtomicU64,
    pub(crate) errors: AtomicU64,
    pub(crate) deadlines: AtomicU64,
    pub(crate) last_us: AtomicU64,
    pub(crate) max_us: AtomicU64,
    pub(crate) total_us: AtomicU64,
}

/// `Lv2Host::Quiescent` (`Host.cpp:80-94`): rendering excluded, the worker joined and offline.
pub(crate) struct Quiescent {
    host: *mut Host,
}

impl Quiescent {
    pub(crate) unsafe fn new(host: *mut Host) -> Self {
        let h = &*host;
        h.state_busy.store(true, Ordering::SeqCst);
        while h.gate.swap(true, Ordering::Acquire) {
            std::thread::sleep(Duration::from_micros(50));
        }
        crate::tsan::acquire(&h.gate);
        h.worker.quiesce();
        Quiescent { host }
    }
}

impl Drop for Quiescent {
    fn drop(&mut self) {
        unsafe {
            let h = &*self.host;
            if catch_unwind(AssertUnwindSafe(|| h.worker.resume())).is_err() {
                h.faulted.store(true, Ordering::SeqCst);
                h.errors.fetch_add(1, Ordering::Relaxed);
            }
            crate::tsan::release(&h.gate);
            h.gate.store(false, Ordering::Release);
            h.state_busy.store(false, Ordering::SeqCst);
        }
    }
}

impl Host {
    pub(crate) fn f64_atomic(load: &AtomicU64) -> f64 {
        f64::from_bits(load.load(Ordering::Relaxed))
    }
    pub(crate) fn store_f64(store: &AtomicU64, value: f64) {
        store.store(value.to_bits(), Ordering::Relaxed);
    }

    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }
    pub fn input_ports(&self) -> &[crate::clap::Port] {
        &self.inputs
    }
    pub fn output_ports(&self) -> &[crate::clap::Port] {
        &self.outputs
    }
    pub fn note_input_ports(&self) -> u32 {
        self.note_inputs
    }
    pub fn note_output_ports(&self) -> u32 {
        self.note_outputs
    }
    pub fn supports_state(&self) -> bool {
        !self.state.is_null()
    }
    pub fn service(&mut self) {
        if let Some(patch) = self.patch.as_mut() {
            let errors = patch.service() as u64;
            self.errors.fetch_add(errors, Ordering::Relaxed);
        }
    }
    pub fn properties(&self) -> Vec<PropertyInfo> {
        self.patch.as_ref().map_or_else(Vec::new, |p| p.properties())
    }
    pub fn set_property(&mut self, uri: &str, value: &PropertyValue) -> bool {
        if self.patch_input == u32::MAX {
            return false;
        }
        let bytes = self.ports[self.patch_input as usize].atom_bytes();
        self.patch.as_mut().is_some_and(|p| p.request(uri, Some(value), bytes))
    }
    pub fn request_property(&mut self, uri: &str) -> bool {
        if self.patch_input == u32::MAX {
            return false;
        }
        let bytes = self.ports[self.patch_input as usize].atom_bytes();
        self.patch.as_mut().is_some_and(|p| p.request(uri, None, bytes))
    }
    pub fn property_value(&self, uri: &str) -> Option<PropertyValue> {
        self.patch.as_ref().and_then(|p| p.value(uri))
    }
    pub fn set_assets(&mut self, assets: Option<*mut dyn AssetResolver>) {
        self.assets = assets;
    }
    pub fn asset_dependencies(&self) -> Vec<AssetReference> {
        let mut out: Vec<AssetReference> = Vec::new();
        for reference in self.state_assets.values() {
            if !out.iter().any(|r| r.library == reference.library && r.path == reference.path) {
                out.push(reference.clone());
            }
        }
        out
    }

    pub(crate) fn parameter(&self, id: clap_id) -> Option<&Parameter> {
        let index = self.parameters.partition_point(|p| p.id < id);
        self.parameters.get(index).filter(|p| p.id == id)
    }
    pub(crate) fn writable(&self, id: clap_id) -> bool {
        self.parameter(id).is_some_and(|p| p.flags & CLAP_PARAM_IS_READONLY == 0)
    }
    pub fn parameter_value(&self, id: clap_id) -> f64 {
        if self.parameter(id).is_some() {
            f64::from_bits(self.values[id as usize].load(Ordering::SeqCst))
        } else {
            0.0
        }
    }
    pub fn parameter_text(&self, _id: clap_id, value: f64) -> String {
        let mut buffer = [0u8; 512];
        unsafe {
            snprintf(buffer.as_mut_ptr().cast::<c_char>(), buffer.len(), c"%.6f".as_ptr(), value);
            CStr::from_ptr(buffer.as_ptr().cast::<c_char>()).to_string_lossy().into_owned()
        }
    }
    pub fn parameter_gesture(&self, id: clap_id, _begin: bool) -> bool {
        self.writable(id)
    }
    pub fn pop_output(&mut self) -> bool {
        false
    }
    pub fn output_event_drops(&self) -> u64 {
        0
    }
    pub fn output_events(&self) -> &[Event] {
        &self.emitted[..self.emitted_count as usize]
    }
    pub fn statistics(&self) -> Statistics {
        Statistics {
            blocks: self.blocks.load(Ordering::SeqCst),
            dropped_events: self.drops.load(Ordering::SeqCst) + self.worker.drops(),
            process_errors: self.errors.load(Ordering::SeqCst) + self.worker.errors(),
            last_microseconds: Self::f64_atomic(&self.last_us),
            maximum_microseconds: Self::f64_atomic(&self.max_us),
            deadline_misses: self.deadlines.load(Ordering::SeqCst),
            control_silences: self.state_silences.load(Ordering::SeqCst),
            cpu_microseconds: Self::f64_atomic(&self.total_us),
            ..Statistics::default()
        }
    }
    pub fn panic(&self) {
        self.resume_panic.store(true, Ordering::SeqCst);
    }
    pub fn main_audio_ports(&self, input: bool) -> Result<Vec<u32>, String> {
        let ports = if input { &self.inputs } else { &self.outputs };
        if ports.is_empty() || ports.len() > 2 {
            return Err("Ambiguous LV2 audio bus; specify port/channel routes".to_string());
        }
        Ok(ports.iter().map(|p| p.id).collect())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.worker.finish();
        if self.active {
            unsafe { instance_deactivate(self.instance) };
        }
        if !self.instance.is_null() {
            unsafe { lilv_instance_free(self.instance) };
            self.instance = std::ptr::null_mut();
        }
        if !self.world.is_null() {
            unsafe { lilv_world_free(self.world) };
            self.world = std::ptr::null_mut();
        }
    }
}

/// `std::to_string(i)` used in port error messages.
pub(crate) fn cstring(text: &str) -> CString {
    CString::new(text).unwrap_or_default()
}
