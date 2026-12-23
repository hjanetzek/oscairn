// SPDX-License-Identifier: AGPL-3.0-or-later
//! Loading an LV2 plugin into the Rust host (`core/lv2-host/Host.cpp:389-567`): bundle discovery,
//! required features/options, ports, patch, instantiation, worker and default state, plus the
//! host's `makePath`/`freePath`/`getPort`/`setPort` callbacks.

use crate::clap::*;
use crate::host::{Block, Host, Timed};
use crate::lilv::uri::*;
use crate::lilv::*;
use crate::patch::{ForgeUris, Patch, PropertyInfo, PropertyType};
use crate::ports;
use crate::state_bridge::LV2_Feature;
use crate::state_files::TemporaryDirectory;
use crate::worker::{LV2_Worker_Interface, Worker};
use crate::Urids;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::BTreeMap;
use std::ffi::{CStr, OsStr};
use std::os::raw::{c_char, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};

const URI_MAP: &CStr = c"http://lv2plug.in/ns/ext/urid#map";
const URI_UNMAP: &CStr = c"http://lv2plug.in/ns/ext/urid#unmap";
const URI_OPTIONS: &CStr = c"http://lv2plug.in/ns/ext/options#options";
const URI_BOUNDED: &CStr = c"http://lv2plug.in/ns/ext/buf-size#boundedBlockLength";
const URI_IN_PLACE_BROKEN: &CStr = c"http://lv2plug.in/ns/lv2core#inPlaceBroken";
const URI_WORKER_SCHEDULE: &CStr = c"http://lv2plug.in/ns/ext/worker#schedule";
const URI_LOAD_DEFAULT_STATE: &CStr = c"http://lv2plug.in/ns/ext/state#loadDefaultState";
const URI_MAKE_PATH: &CStr = c"http://lv2plug.in/ns/ext/state#makePath";
const URI_FREE_PATH: &CStr = c"http://lv2plug.in/ns/ext/state#freePath";
const URI_WORKER_INTERFACE: &CStr = c"http://lv2plug.in/ns/ext/worker#interface";

extern "C" {
    fn strdup(s: *const c_char) -> *mut c_char;
}

#[allow(clippy::too_many_arguments)]
fn empty_host(world: *mut LilvWorld, urids: Box<Urids>, worker: Box<Worker>, map: LV2_URID_Map, unmap: LV2_URID_Unmap, mode: ProcessingMode, rate: f64, frames: u32, scratch: TemporaryDirectory) -> Host {
    Host {
        world,
        instance: std::ptr::null_mut(),
        active: Cell::new(false),
        plugin: std::ptr::null(),
        state: std::ptr::null(),
        state_port_error: Cell::new(false),
        scratch,
        assets: Cell::new(None),
        state_assets: RefCell::new(BTreeMap::new()),
        patch: None,
        patch_input: u32::MAX,
        patch_bytes: 0,
        atom_object: 0,
        atom_blank: 0,
        gate: AtomicBool::new(false),
        state_busy: AtomicBool::new(false),
        resume_panic: AtomicBool::new(false),
        faulted: AtomicBool::new(false),
        state_silences: AtomicU64::new(0),
        descriptor: Descriptor::default(),
        parameters: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        ports: UnsafeCell::new(Vec::new()),
        toggles: Vec::new(),
        values: Vec::new(),
        note_inputs: 0,
        note_outputs: 0,
        mode,
        rate,
        max_frames: frames,
        urids,
        worker,
        map,
        unmap,
        forge_uris: ForgeUris { object: 0, vector: 0, bool_: 0, int: 0, long: 0, float: 0, double: 0, urid: 0 },
        sequence: 0,
        chunk: 0,
        frame_time: 0,
        midi: 0,
        position: 0,
        frame: 0,
        speed: 0,
        bpm: 0,
        beat: 0,
        bar: 0,
        bar_beat: 0,
        beat_unit: 0,
        beats_per_bar: 0,
        minimum: 1,
        maximum: frames as i32,
        sequence_size: 0,
        sample_rate: rate as f32,
        options: [LV2_Options_Option::default(); 5],
        make_path: LV2_State_Make_Path { handle: std::ptr::null_mut(), make_path: None },
        free_path: LV2_State_Free_Path { handle: std::ptr::null_mut(), free_path: None },
        features: [LV2_Feature { URI: std::ptr::null(), data: std::ptr::null_mut() }; 9],
        feature_pointers: [std::ptr::null(); 10],
        commands: [const { UnsafeCell::new(Event { bytes: [0; 64] }) }; MAX_EVENTS],
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        block: UnsafeCell::new(Block {
            ordered: vec![Timed::default(); MAX_BLOCK_EVENTS + MAX_PROCESS_EVENTS],
            emitted: [Event::default(); MAX_BLOCK_EVENTS],
            emitted_count: 0,
            input_panic: false,
            output_panic: false,
        }),
        blocks: AtomicU64::new(0),
        drops: AtomicU64::new(0),
        errors: AtomicU64::new(0),
        deadlines: AtomicU64::new(0),
        last_us: AtomicU64::new(0),
        max_us: AtomicU64::new(0),
        total_us: AtomicU64::new(0),
    }
}

unsafe fn read_patch_properties(world: *mut LilvWorld, plugin: *const LilvPlugin) -> Result<Vec<PropertyInfo>, String> {
    let mut entries: Vec<PropertyInfo> = Vec::new();
    let types = [ATOM__BOOL, ATOM__INT, ATOM__LONG, ATOM__FLOAT, ATOM__DOUBLE, ATOM__STRING, ATOM__PATH];
    for writable in [false, true] {
        let key = OwnedNode::uri(world, if writable { "http://lv2plug.in/ns/ext/patch#writable" } else { PATCH__READABLE });
        let nodes = OwnedNodes(lilv_plugin_get_value(plugin, key.as_ptr()));
        for node in nodes.items() {
            if !lilv_node_is_uri(node) {
                continue;
            }
            let uri = String::from_utf8_lossy(&node_uri(node)).into_owned();
            let existing = entries.iter().position(|e| e.uri == uri);
            let index = match existing {
                Some(index) => index,
                None => {
                    if entries.len() == 256 {
                        return Err("LV2 property limit exceeded".to_string());
                    }
                    entries.push(PropertyInfo { uri: uri.clone(), name: uri.clone(), type_: PropertyType::Unknown, readable: false, writable: false });
                    let index = entries.len() - 1;
                    let label = OwnedNode::uri(world, RDFS__LABEL);
                    let name_node = OwnedNode(lilv_world_get(world, node, label.as_ptr(), std::ptr::null()));
                    if !name_node.0.is_null() {
                        entries[index].name = node_text(name_node.as_ptr());
                    }
                    let range = OwnedNode::uri(world, RDFS__RANGE);
                    let type_node = OwnedNode(lilv_world_get(world, node, range.as_ptr(), std::ptr::null()));
                    if !type_node.0.is_null() {
                        let type_text = node_text(type_node.as_ptr());
                        for (t, expected) in types.iter().enumerate() {
                            if type_text == *expected {
                                entries[index].type_ = match t {
                                    0 => PropertyType::Bool,
                                    1 => PropertyType::Int,
                                    2 => PropertyType::Long,
                                    3 => PropertyType::Float,
                                    4 => PropertyType::Double,
                                    5 => PropertyType::String,
                                    _ => PropertyType::Path,
                                };
                            }
                        }
                    }
                    index
                }
            };
            if writable {
                entries[index].writable = true;
            } else {
                entries[index].readable = true;
            }
        }
    }
    Ok(entries)
}

/// `Lv2Host::makePath` (`Host.cpp:122-133`).
unsafe extern "C" fn make_path(handle: *mut c_void, relative: *const c_char) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() || relative.is_null() {
            return std::ptr::null_mut();
        }
        let host = &*(handle as *const Host);
        let bytes = CStr::from_ptr(relative).to_bytes();
        if bytes.first() == Some(&b'/') {
            return std::ptr::null_mut();
        }
        let mut parts: Vec<&[u8]> = Vec::new();
        for part in bytes.split(|&b| b == b'/') {
            if part.is_empty() || part == b"." {
                continue;
            }
            if part == b".." {
                if parts.is_empty() {
                    return std::ptr::null_mut();
                }
                parts.pop();
            } else {
                parts.push(part);
            }
        }
        let mut path: PathBuf = host.scratch.path.clone();
        for part in parts {
            use std::os::unix::ffi::OsStrExt;
            path.push(OsStr::from_bytes(part));
        }
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return std::ptr::null_mut();
            }
        }
        use std::os::unix::ffi::OsStrExt;
        let text = path.as_os_str().as_bytes();
        let copy = crate::host::cstring(&String::from_utf8_lossy(text));
        strdup(copy.as_ptr())
    }))
    .unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn free_path(_handle: *mut c_void, path: *mut c_char) {
    if !path.is_null() {
        free(path.cast());
    }
}

/// `Lv2Host::getPort` (`Host.cpp:134-139`).
pub(crate) unsafe extern "C" fn get_port(symbol: *const c_char, data: *mut c_void, size: *mut u32, type_: *mut u32) -> *const c_void {
    catch_unwind(AssertUnwindSafe(|| -> *const c_void {
        if symbol.is_null() || data.is_null() || size.is_null() || type_.is_null() {
            return std::ptr::null();
        }
        let host = &*(data as *const Host);
        let symbol = CStr::from_ptr(symbol).to_bytes();
        // save_state's, which holds the gate.
        for port in (*host.ports.get()).iter() {
            if port.symbol.as_bytes() == symbol && port.kind == crate::ports::Kind::Control && port.input {
                *size = std::mem::size_of::<f32>() as u32;
                *type_ = host.urids.urid(ATOM__FLOAT);
                return (&port.control as *const f32).cast();
            }
        }
        *size = 0;
        *type_ = 0;
        std::ptr::null()
    }))
    .unwrap_or(std::ptr::null())
}

/// `Lv2Host::setPort` (`Host.cpp:140-156`).
pub(crate) unsafe extern "C" fn set_port(symbol: *const c_char, data: *mut c_void, value: *const c_void, size: u32, type_: u32) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if symbol.is_null() || data.is_null() || value.is_null() {
            return;
        }
        let host = &*(data as *const Host);
        let mut number = 0.0f64;
        let mut valid = true;
        let float_uri = host.urids.urid(ATOM__FLOAT);
        if type_ == float_uri && size == std::mem::size_of::<f32>() as u32 {
            let mut v = 0f32;
            std::ptr::copy_nonoverlapping(value.cast::<u8>(), (&mut v as *mut f32).cast::<u8>(), 4);
            number = v as f64;
        } else {
            let double_uri = host.urids.urid(ATOM__DOUBLE);
            if type_ == double_uri && size == std::mem::size_of::<f64>() as u32 {
                std::ptr::copy_nonoverlapping(value.cast::<u8>(), (&mut number as *mut f64).cast::<u8>(), 8);
            } else {
                let int_uri = host.urids.urid(ATOM__INT);
                if type_ == int_uri && size == std::mem::size_of::<i32>() as u32 {
                    let mut v = 0i32;
                    std::ptr::copy_nonoverlapping(value.cast::<u8>(), (&mut v as *mut i32).cast::<u8>(), 4);
                    number = v as f64;
                } else {
                    valid = false;
                }
            }
        }
        let symbol = CStr::from_ptr(symbol).to_bytes();
        let ports = &mut *host.ports.get(); // restore's, which holds the gate
        for i in 0..ports.len() {
            if ports[i].symbol.as_bytes() == symbol && host.writable(i as u32) {
                if !valid || !number.is_finite() {
                    host.state_port_error.set(true);
                    return;
                }
                let e = clap_event_param_value_t {
                    header: clap_event_header_t::default(),
                    param_id: i as u32,
                    _pad: 0,
                    cookie: std::ptr::null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    _pad2: [0; 6],
                    value: number,
                };
                let event = Event::from(&e);
                host.apply(ports, &event);
                return;
            }
        }
    }));
}

impl Host {
    unsafe fn init(&mut self, bundle: &str, id: &str, limits: Lv2BufferLimits) -> Result<(), String> {
        if !self.rate.is_finite() || self.rate <= 0.0 || self.max_frames == 0 || self.max_frames > 1048576 {
            return Err("Invalid LV2 host configuration".to_string());
        }
        let aligned = |n: u32| (n as u64 + 7) & !7u64;
        if limits.default_bytes < std::mem::size_of::<crate::lilv::LV2_Atom_Sequence>() as u32
            || limits.max_port_bytes > i32::MAX as u32
            || aligned(limits.default_bytes) > limits.max_port_bytes as u64
            || aligned(limits.default_bytes) > limits.max_total_bytes as u64
        {
            return Err("Invalid LV2 Atom buffer limits".to_string());
        }
        self.sequence_size = aligned(limits.default_bytes) as i32;
        let canonical = std::fs::canonicalize(bundle).map_err(|e| e.to_string())?;
        let path = format!("{}/", canonical.to_string_lossy());
        let path_c = crate::host::cstring(&path);
        let bundle_uri = OwnedNode(lilv_new_file_uri(self.world, std::ptr::null(), path_c.as_ptr()));
        lilv_world_load_bundle(self.world, bundle_uri.as_ptr());
        let plugins = lilv_world_get_all_plugins(self.world);
        let plugin: *const LilvPlugin = if id.is_empty() {
            if lilv_plugins_size(plugins) != 1 {
                return Err(format!("LV2 bundle must contain one plugin, or supply pluginId as its URI: {bundle}"));
            }
            lilv_plugins_get(plugins, lilv_plugins_begin(plugins))
        } else {
            let key = OwnedNode::uri(self.world, id);
            lilv_plugins_get_by_uri(plugins, key.as_ptr())
        };
        if plugin.is_null() || !lilv_plugin_verify(plugin) {
            return Err(format!("No valid matching LV2 plugin in {bundle}"));
        }
        self.plugin = plugin;
        self.descriptor.path = canonical.to_string_lossy().into_owned();
        self.descriptor.id = node_text(lilv_plugin_get_uri(plugin));
        let name = OwnedNode(lilv_plugin_get_name(plugin));
        self.descriptor.name = node_text(name.as_ptr());
        let author = OwnedNode(lilv_plugin_get_author_name(plugin));
        self.descriptor.vendor = node_text(author.as_ptr());
        self.descriptor.features = vec!["lv2".to_string()];
        self.sequence = self.urids.urid(ATOM__SEQUENCE);
        self.chunk = self.urids.urid(ATOM__CHUNK);
        self.frame_time = self.urids.urid(ATOM__FRAME_TIME);
        self.midi = self.urids.urid(MIDI__MIDI_EVENT);
        self.position = self.urids.urid(TIME__POSITION);
        self.frame = self.urids.urid(TIME__FRAME);
        self.speed = self.urids.urid(TIME__SPEED);
        self.bpm = self.urids.urid(TIME__BEATS_PER_MINUTE);
        self.beat = self.urids.urid(TIME__BEAT);
        self.bar = self.urids.urid(TIME__BAR);
        self.bar_beat = self.urids.urid(TIME__BAR_BEAT);
        self.beat_unit = self.urids.urid(TIME__BEAT_UNIT);
        self.beats_per_bar = self.urids.urid(TIME__BEATS_PER_BAR);
        self.forge_uris = ForgeUris::new(&self.urids);
        let instance_self = self as *mut Host;
        let min_key = self.urids.urid(BUF_SIZE__MIN_BLOCK_LENGTH);
        let int_type = self.urids.urid(ATOM__INT);
        self.options[0] = LV2_Options_Option { context: 0, subject: 0, key: min_key, size: 4, type_: int_type, value: (&self.minimum as *const i32).cast() };
        let max_key = self.urids.urid(BUF_SIZE__MAX_BLOCK_LENGTH);
        self.options[1] = LV2_Options_Option { context: 0, subject: 0, key: max_key, size: 4, type_: int_type, value: (&self.maximum as *const i32).cast() };
        let seq_key = self.urids.urid(BUF_SIZE__SEQUENCE_SIZE);
        self.options[2] = LV2_Options_Option { context: 0, subject: 0, key: seq_key, size: 4, type_: int_type, value: (&self.sequence_size as *const i32).cast() };
        let rate_key = self.urids.urid(PARAMETERS__SAMPLE_RATE);
        let float_type = self.urids.urid(ATOM__FLOAT);
        self.options[3] = LV2_Options_Option { context: 0, subject: 0, key: rate_key, size: 4, type_: float_type, value: (&self.sample_rate as *const f32).cast() };
        self.make_path = LV2_State_Make_Path { handle: instance_self.cast(), make_path: Some(make_path) };
        self.free_path = LV2_State_Free_Path { handle: std::ptr::null_mut(), free_path: Some(free_path) };
        let worker_feature = self.worker.feature();
        self.features = [
            LV2_Feature { URI: URI_MAP.as_ptr(), data: (&mut self.map as *mut LV2_URID_Map).cast() },
            LV2_Feature { URI: URI_UNMAP.as_ptr(), data: (&mut self.unmap as *mut LV2_URID_Unmap).cast() },
            LV2_Feature { URI: URI_OPTIONS.as_ptr(), data: self.options.as_mut_ptr().cast() },
            LV2_Feature { URI: URI_BOUNDED.as_ptr(), data: std::ptr::null_mut() },
            LV2_Feature { URI: URI_IN_PLACE_BROKEN.as_ptr(), data: std::ptr::null_mut() },
            LV2_Feature { URI: URI_WORKER_SCHEDULE.as_ptr(), data: worker_feature.cast() },
            LV2_Feature { URI: URI_LOAD_DEFAULT_STATE.as_ptr(), data: std::ptr::null_mut() },
            LV2_Feature { URI: URI_MAKE_PATH.as_ptr(), data: (&mut self.make_path as *mut LV2_State_Make_Path).cast() },
            LV2_Feature { URI: URI_FREE_PATH.as_ptr(), data: (&mut self.free_path as *mut LV2_State_Free_Path).cast() },
        ];
        for i in 0..self.features.len() {
            self.feature_pointers[i] = &self.features[i] as *const LV2_Feature;
        }
        self.feature_pointers[9] = std::ptr::null();
        let required = OwnedNodes(lilv_plugin_get_required_features(plugin));
        for node in required.items() {
            let feature = node_text(node);
            let supported = self.features.iter().any(|f| !f.URI.is_null() && CStr::from_ptr(f.URI).to_bytes() == feature.as_bytes());
            if !supported {
                return Err(format!("Unsupported required LV2 feature: {feature}"));
            }
        }
        let required_option = OwnedNode::uri(self.world, OPTIONS__REQUIRED_OPTION);
        let required_options = OwnedNodes(lilv_plugin_get_value(plugin, required_option.as_ptr()));
        for node in required_options.items() {
            let name = node_text(node);
            let urids_ptr = (&*self.urids as *const Urids) as *mut c_void;
            let mut found = false;
            if lilv_node_is_uri(node) {
                for o in self.options.iter() {
                    let key = crate::unmap(urids_ptr, o.key);
                    if !key.is_null() && CStr::from_ptr(key).to_bytes() == name.as_bytes() {
                        found = true;
                        break;
                    }
                }
            }
            if !found {
                return Err(format!("Unsupported required LV2 option: {name}"));
            }
        }
        let setup = ports::setup(self.world, plugin, self.rate, self.max_frames, limits, self.sequence_size)?;
        self.toggles = setup.ports.iter().map(|p| p.toggle).collect();
        self.patch_bytes = setup.ports.get(setup.patch_input as usize).map_or(0, |p| p.atom_bytes());
        self.ports = UnsafeCell::new(setup.ports);
        self.parameters = setup.parameters;
        self.inputs = setup.inputs;
        self.outputs = setup.outputs;
        self.note_inputs = setup.note_inputs;
        self.note_outputs = setup.note_outputs;
        self.patch_input = setup.patch_input;
        self.sequence_size = setup.sequence_size;
        self.values = setup.values.into_iter().map(|v| AtomicU64::new(v.to_bits())).collect();
        if self.ports.get_mut().iter().any(|p| p.kind == crate::ports::Kind::Atom && p.patch) {
            let properties = read_patch_properties(self.world, plugin)?;
            let patch = Box::new(Patch::new(properties, &self.urids));
            self.atom_object = self.urids.urid(ATOM__OBJECT);
            self.atom_blank = self.urids.urid(ATOM__BLANK);
            self.patch = Some(patch);
        }
        let instance = lilv_plugin_instantiate(plugin, self.rate, self.feature_pointers.as_ptr());
        if instance.is_null() {
            return Err(format!("LV2 instantiation failed: {}", self.descriptor.id));
        }
        self.instance = instance;
        self.state = instance_state_interface(instance);
        if !self.state.is_null() && (unsafe { (*self.state).save.is_none() || (*self.state).restore.is_none() }) {
            return Err("Invalid LV2 state interface".to_string());
        }
        let worker_iface = instance_get_extension_data(instance, URI_WORKER_INTERFACE.as_ptr()).cast::<LV2_Worker_Interface>();
        let worker_feature_node = OwnedNode::uri(self.world, WORKER__SCHEDULE);
        if !worker_iface.is_null() {
            let interface = unsafe { &*worker_iface };
            self.worker.attach(instance_get_handle(instance), interface).map_err(|e| e.to_string())?;
        } else if lilv_nodes_contains(required.0, worker_feature_node.as_ptr()) {
            return Err("Required LV2 Worker interface is missing".to_string());
        }
        for (i, p) in self.ports.get_mut().iter_mut().enumerate() {
            let data: *mut c_void = match p.kind {
                crate::ports::Kind::Audio => p.audio.as_mut_ptr().cast(),
                crate::ports::Kind::Control => (&mut p.control as *mut f32).cast(),
                crate::ports::Kind::Atom => p.atom.as_mut_ptr().cast(),
                crate::ports::Kind::Ignored => std::ptr::null_mut(),
            };
            unsafe { instance_connect_port(instance, i as u32, data) };
        }
        let state_key = OwnedNode::uri(self.world, STATE__STATE);
        let defaults = OwnedNodes(lilv_plugin_get_value(plugin, state_key.as_ptr()));
        if !defaults.is_empty() {
            let initial = OwnedState(lilv_state_new_from_world(self.world, &mut self.map, lilv_plugin_get_uri(plugin)));
            if initial.0.is_null() {
                return Err("Cannot read LV2 default state".to_string());
            }
            self.restore(initial.0, &BTreeMap::new(), Path::new(""))?;
        } else {
            let load_default = OwnedNode::uri(self.world, STATE__LOAD_DEFAULT_STATE);
            if lilv_nodes_contains(required.0, load_default.as_ptr()) {
                return Err("Required LV2 default state is missing".to_string());
            }
            unsafe { instance_activate(instance) };
            self.active.set(true);
        }
        Ok(())
    }
}

/// `loadLv2Plugin` (`Host.cpp:750-752`).
pub fn load_lv2_plugin(bundle: &str, id: &str, rate: f64, frames: u32, mode: ProcessingMode, limits: Lv2BufferLimits) -> Result<Box<Host>, String> {
    let scratch = TemporaryDirectory::new(&std::env::temp_dir())?;
    let world = unsafe { lilv_world_new() };
    if world.is_null() {
        return Err("Invalid LV2 host configuration".to_string());
    }
    let urids = Box::new(Urids::new());
    let urids_ptr = (&*urids as *const Urids) as *mut c_void;
    let map = LV2_URID_Map { handle: urids_ptr, map: Some(crate::map) };
    let unmap = LV2_URID_Unmap { handle: urids_ptr, unmap: Some(crate::unmap) };
    let worker = Box::new(Worker::new(mode == ProcessingMode::Offline));
    let mut host = Box::new(empty_host(world, urids, worker, map, unmap, mode, rate, frames, scratch));
    unsafe { host.init(bundle, id, limits)? };
    Ok(host)
}
