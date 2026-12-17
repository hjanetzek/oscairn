// SPDX-License-Identifier: AGPL-3.0-or-later
//! C ABI seam for the Rust LV2 host (`core/lv2-host/lv2_host.h`), consumed by
//! `core/lv2-host/RustHost.cpp` behind `oscairn::PluginHost`.
//!
//! Real-time calls (`rust_lv2_process`, `rust_lv2_output_events`, `rust_lv2_set_parameter`,
//! `rust_lv2_parameter_value`, `rust_lv2_parameter_gesture`, `rust_lv2_pop_output`,
//! `rust_lv2_output_event_drops`, `rust_lv2_statistics`, `rust_lv2_panic`) perform no allocations
//! and take no locks.
//!
//! Note: several `Host` methods (`process`, `set_parameter`, `service`, `save_state`, `load_state`)
//! currently take `&mut self` and coordinate concurrently via atomics and `Quiescent` (matching
//! `Host.cpp`). Moving those fields to `UnsafeCell`-backed interior mutability is tracked separately.
#![allow(non_camel_case_types)]

use crate::clap::{clap_event_transport_t, Event, Lv2BufferLimits, ProcessingMode, Statistics};
use crate::patch::{FilePath, PropertyType, PropertyValue};
use crate::state_bridge::{AssetError, AssetReference, AssetResolver};
use crate::{load_lv2_plugin, Host};
use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

pub const OSCAIRN_LV2_RUNTIME_ERROR: c_int = 1;
pub const OSCAIRN_LV2_INVALID_ARGUMENT: c_int = 2;

/// Opaque handle returned to C++. Field order matters: `host` is dropped before `assets` so the
/// raw `*mut dyn AssetResolver` stored inside `host` never dangles during teardown.
pub struct oscairn_lv2_host {
    host: Box<Host>,
    assets: Option<Box<CAssetResolver>>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct oscairn_lv2_buffer_limits {
    pub default_bytes: u32,
    pub max_port_bytes: u32,
    pub max_total_bytes: u32,
}

#[repr(C)]
pub struct oscairn_lv2_descriptor {
    pub path: *const c_char,
    pub path_len: usize,
    pub id: *const c_char,
    pub id_len: usize,
    pub name: *const c_char,
    pub name_len: usize,
    pub vendor: *const c_char,
    pub vendor_len: usize,
    pub version: *const c_char,
    pub version_len: usize,
    pub description: *const c_char,
    pub description_len: usize,
}

#[repr(C)]
pub struct oscairn_lv2_port {
    pub id: u32,
    pub name: *const c_char,
    pub name_len: usize,
    pub channels: u32,
    pub flags: u32,
}

#[repr(C)]
pub struct oscairn_lv2_parameter {
    pub id: u32,
    pub name: *const c_char,
    pub name_len: usize,
    pub module: *const c_char,
    pub module_len: usize,
    pub minimum: f64,
    pub maximum: f64,
    pub default_value: f64,
    pub flags: u32,
}

#[repr(C)]
pub struct oscairn_lv2_description {
    pub context: *mut c_void,
    pub descriptor: unsafe extern "C" fn(context: *mut c_void, d: *const oscairn_lv2_descriptor),
    pub feature: unsafe extern "C" fn(context: *mut c_void, feature: *const c_char, len: usize),
    pub port: unsafe extern "C" fn(context: *mut c_void, input: bool, p: *const oscairn_lv2_port),
    pub parameter: unsafe extern "C" fn(context: *mut c_void, p: *const oscairn_lv2_parameter),
}

#[repr(C)]
pub struct oscairn_lv2_property_info {
    pub uri: *const c_char,
    pub uri_len: usize,
    pub name: *const c_char,
    pub name_len: usize,
    pub type_: u32,
    pub readable: bool,
    pub writable: bool,
}

#[repr(C)]
pub struct oscairn_lv2_property_value {
    pub type_: u32,
    pub bool_value: bool,
    pub int_value: i32,
    pub long_value: i64,
    pub float_value: f32,
    pub double_value: f64,
    pub text: *const c_char,
    pub text_len: usize,
}

#[repr(C)]
pub struct oscairn_lv2_asset {
    pub library: *const c_char,
    pub library_len: usize,
    pub path: *const c_char,
    pub path_len: usize,
    pub sha256: *const c_char,
    pub sha256_len: usize,
    pub optional: bool,
}

type AssetCreateOk = unsafe extern "C" fn(dst: *mut c_void, reference: *const oscairn_lv2_asset);
type AssetResolveOk = unsafe extern "C" fn(dst: *mut c_void, local_path: *const c_char, local_path_len: usize, sha256: *const c_char, sha256_len: usize);
type AssetErr = unsafe extern "C" fn(dst: *mut c_void, msg: *const c_char, msg_len: usize);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct oscairn_lv2_assets {
    pub context: *mut c_void,
    pub create: unsafe extern "C" fn(context: *mut c_void, path: *const c_char, path_len: usize, ok: AssetCreateOk, err: AssetErr, dst: *mut c_void) -> c_int,
    pub resolve: unsafe extern "C" fn(
        context: *mut c_void,
        library: *const c_char,
        library_len: usize,
        path: *const c_char,
        path_len: usize,
        sha256: *const c_char,
        sha256_len: usize,
        ok: AssetResolveOk,
        err: AssetErr,
        dst: *mut c_void,
    ) -> c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct oscairn_lv2_statistics {
    pub blocks: u64,
    pub dropped_events: u64,
    pub process_errors: u64,
    pub last_microseconds: f64,
    pub maximum_microseconds: f64,
    pub deadline_misses: u64,
    pub control_silences: u64,
    pub idle_blocks: u64,
    pub restarts: u64,
    pub late_blocks: u64,
    pub silent_blocks: u64,
    pub allowance_microseconds: f64,
    pub busy_blocks: u64,
    pub miss_panics: u64,
    pub minor_faults: u64,
    pub major_faults: u64,
    pub involuntary_switches: u64,
    pub called_blocks: u64,
    pub rested_blocks: u64,
    pub cpu_microseconds: f64,
}

const _: () = {
    assert!(std::mem::size_of::<oscairn_lv2_statistics>() == 8 * 20);
    assert!(std::mem::align_of::<oscairn_lv2_statistics>() == 8);
    assert!(std::mem::size_of::<Event>() == 64 && std::mem::align_of::<Event>() == 8);
};

struct LastError {
    kind: c_int,
    message: CString,
}

thread_local! {
    static LAST_ERROR: RefCell<LastError> = RefCell::new(LastError {
        kind: 0,
        message: CString::default(),
    });
}

fn set_error(kind: c_int, message: &str) {
    let bytes: Vec<u8> = message.bytes().map(|b| if b == 0 { b'?' } else { b }).collect();
    let cstr = CString::new(bytes).unwrap_or_default();
    LAST_ERROR.with(|slot| {
        let mut s = slot.borrow_mut();
        s.kind = kind;
        s.message = cstr;
    });
}

fn str_parts(s: &str) -> (*const c_char, usize) {
    (s.as_ptr().cast(), s.len())
}

fn bytes_parts(b: &[u8]) -> (*const c_char, usize) {
    (b.as_ptr().cast(), b.len())
}

unsafe fn slice_from_raw<'a>(ptr: *const c_char, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    Some(std::slice::from_raw_parts(ptr.cast(), len))
}

unsafe fn str_from_raw<'a>(ptr: *const c_char, len: usize) -> Result<&'a str, ()> {
    let bytes = slice_from_raw(ptr, len).ok_or(())?;
    std::str::from_utf8(bytes).map_err(|_| ())
}

fn property_type_to_u32(t: PropertyType) -> u32 {
    match t {
        PropertyType::Unknown => 0,
        PropertyType::Bool => 1,
        PropertyType::Int => 2,
        PropertyType::Long => 3,
        PropertyType::Float => 4,
        PropertyType::Double => 5,
        PropertyType::String => 6,
        PropertyType::Path => 7,
    }
}

fn with_property_value<R>(value: &PropertyValue, f: impl FnOnce(&oscairn_lv2_property_value) -> R) -> R {
    let mut raw = oscairn_lv2_property_value {
        type_: 0,
        bool_value: false,
        int_value: 0,
        long_value: 0,
        float_value: 0.0,
        double_value: 0.0,
        text: std::ptr::null(),
        text_len: 0,
    };
    match value {
        PropertyValue::Bool(v) => {
            raw.type_ = 1;
            raw.bool_value = *v;
        }
        PropertyValue::Int(v) => {
            raw.type_ = 2;
            raw.int_value = *v;
        }
        PropertyValue::Long(v) => {
            raw.type_ = 3;
            raw.long_value = *v;
        }
        PropertyValue::Float(v) => {
            raw.type_ = 4;
            raw.float_value = *v;
        }
        PropertyValue::Double(v) => {
            raw.type_ = 5;
            raw.double_value = *v;
        }
        PropertyValue::String(s) => {
            raw.type_ = 6;
            raw.text = s.as_ptr().cast();
            raw.text_len = s.len();
        }
        PropertyValue::Path(p) => {
            raw.type_ = 7;
            raw.text = p.value.as_ptr().cast();
            raw.text_len = p.value.len();
        }
    }
    f(&raw)
}

unsafe fn property_value_from_raw(raw: &oscairn_lv2_property_value) -> Option<PropertyValue> {
    match raw.type_ {
        1 => Some(PropertyValue::Bool(raw.bool_value)),
        2 => Some(PropertyValue::Int(raw.int_value)),
        3 => Some(PropertyValue::Long(raw.long_value)),
        4 => Some(PropertyValue::Float(raw.float_value)),
        5 => Some(PropertyValue::Double(raw.double_value)),
        6 => str_from_raw(raw.text, raw.text_len).ok().map(|s| PropertyValue::String(s.to_owned())),
        7 => str_from_raw(raw.text, raw.text_len).ok().map(|s| PropertyValue::Path(FilePath { value: s.to_owned() })),
        _ => None,
    }
}

struct CAssetResolver(oscairn_lv2_assets);

impl AssetResolver for CAssetResolver {
    fn create(&mut self, path: &[u8]) -> Result<AssetReference, AssetError> {
        let mut out: Result<AssetReference, AssetError> = Err(AssetError::Unknown);
        unsafe extern "C" fn on_ok(dst: *mut c_void, reference: *const oscairn_lv2_asset) {
            if dst.is_null() || reference.is_null() {
                return;
            }
            let r = &*reference;
            let (Some(lib), Some(p), Some(sha)) = (slice_from_raw(r.library, r.library_len), slice_from_raw(r.path, r.path_len), slice_from_raw(r.sha256, r.sha256_len)) else {
                return;
            };
            *dst.cast::<Result<AssetReference, AssetError>>() =
                Ok(AssetReference { library: lib.to_vec(), path: p.to_vec(), sha256: sha.to_vec(), optional: r.optional });
        }
        unsafe extern "C" fn on_err(dst: *mut c_void, msg: *const c_char, msg_len: usize) {
            if dst.is_null() {
                return;
            }
            let bytes = slice_from_raw(msg, msg_len).unwrap_or_default();
            *dst.cast::<Result<AssetReference, AssetError>>() = Err(AssetError::Message(bytes.to_vec()));
        }
        let rc = unsafe { (self.0.create)(self.0.context, path.as_ptr().cast(), path.len(), on_ok, on_err, std::ptr::addr_of_mut!(out).cast()) };
        if rc == 0 || rc == 1 {
            out
        } else {
            Err(AssetError::Unknown)
        }
    }

    fn resolve(&mut self, library: &[u8], path: &[u8], sha256: &mut Vec<u8>) -> Result<Vec<u8>, AssetError> {
        struct State {
            result: Result<Vec<u8>, AssetError>,
            sha256: Vec<u8>,
        }
        let mut state = State { result: Err(AssetError::Unknown), sha256: Vec::new() };
        unsafe extern "C" fn on_ok(dst: *mut c_void, local_path: *const c_char, local_path_len: usize, sha: *const c_char, sha_len: usize) {
            if dst.is_null() {
                return;
            }
            let (Some(lp), Some(s)) = (slice_from_raw(local_path, local_path_len), slice_from_raw(sha, sha_len)) else {
                return;
            };
            let st = &mut *dst.cast::<State>();
            st.result = Ok(lp.to_vec());
            st.sha256 = s.to_vec();
        }
        unsafe extern "C" fn on_err(dst: *mut c_void, msg: *const c_char, msg_len: usize) {
            if dst.is_null() {
                return;
            }
            let bytes = slice_from_raw(msg, msg_len).unwrap_or_default();
            (*dst.cast::<State>()).result = Err(AssetError::Message(bytes.to_vec()));
        }
        let rc = unsafe {
            (self.0.resolve)(
                self.0.context,
                library.as_ptr().cast(),
                library.len(),
                path.as_ptr().cast(),
                path.len(),
                sha256.as_ptr().cast(),
                sha256.len(),
                on_ok,
                on_err,
                std::ptr::addr_of_mut!(state).cast(),
            )
        };
        if rc == 0 {
            if state.result.is_ok() {
                *sha256 = state.sha256;
            }
            state.result
        } else if rc == 1 {
            state.result
        } else {
            Err(AssetError::Unknown)
        }
    }
}

fn stats_to_c(s: Statistics) -> oscairn_lv2_statistics {
    oscairn_lv2_statistics {
        blocks: s.blocks,
        dropped_events: s.dropped_events,
        process_errors: s.process_errors,
        last_microseconds: s.last_microseconds,
        maximum_microseconds: s.maximum_microseconds,
        deadline_misses: s.deadline_misses,
        control_silences: s.control_silences,
        idle_blocks: s.idle_blocks,
        restarts: s.restarts,
        late_blocks: s.late_blocks,
        silent_blocks: s.silent_blocks,
        allowance_microseconds: s.allowance_microseconds,
        busy_blocks: s.busy_blocks,
        miss_panics: s.miss_panics,
        minor_faults: s.minor_faults,
        major_faults: s.major_faults,
        involuntary_switches: s.involuntary_switches,
        called_blocks: s.called_blocks,
        rested_blocks: s.rested_blocks,
        cpu_microseconds: s.cpu_microseconds,
    }
}

/// Returns the last error message on this thread (valid until the next failing call on this
/// thread), and writes its error kind into `kind` if non-null.
///
/// # Safety
/// `kind` must be null or point to a writable `c_int`.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_error(kind: *mut c_int) -> *const c_char {
    LAST_ERROR.with(|slot| {
        let s = slot.borrow();
        if !kind.is_null() {
            *kind = s.kind;
        }
        s.message.as_ptr()
    })
}

/// Instantiates a new LV2 host, returning null on failure (with `rust_lv2_error` populated).
///
/// # Safety
/// `bundle` and `id` must be valid NUL-terminated C strings; `limits` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_new(
    bundle: *const c_char,
    id: *const c_char,
    rate: f64,
    frames: u32,
    offline: bool,
    limits: *const oscairn_lv2_buffer_limits,
) -> *mut oscairn_lv2_host {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if bundle.is_null() || id.is_null() || limits.is_null() {
            set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 host configuration");
            return std::ptr::null_mut();
        }
        let Ok(bundle_str) = CStr::from_ptr(bundle).to_str() else {
            set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 bundle path");
            return std::ptr::null_mut();
        };
        let Ok(id_str) = CStr::from_ptr(id).to_str() else {
            set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 plugin ID");
            return std::ptr::null_mut();
        };
        let lim = *limits;
        let mode = if offline { ProcessingMode::Offline } else { ProcessingMode::Realtime };
        let rust_limits = Lv2BufferLimits { default_bytes: lim.default_bytes, max_port_bytes: lim.max_port_bytes, max_total_bytes: lim.max_total_bytes };
        match load_lv2_plugin(bundle_str, id_str, rate, frames, mode, rust_limits) {
            Ok(host) => Box::into_raw(Box::new(oscairn_lv2_host { host, assets: None })),
            Err(msg) => {
                let kind = if msg == "Invalid LV2 host configuration" || msg == "Invalid LV2 Atom buffer limits" {
                    OSCAIRN_LV2_INVALID_ARGUMENT
                } else {
                    OSCAIRN_LV2_RUNTIME_ERROR
                };
                set_error(kind, &msg);
                std::ptr::null_mut()
            }
        }
    }));
    match result {
        Ok(ptr) => ptr,
        Err(_) => {
            set_error(OSCAIRN_LV2_RUNTIME_ERROR, "LV2 host panicked during load");
            std::ptr::null_mut()
        }
    }
}

/// Frees a host returned by `rust_lv2_new`. Null is a no-op.
///
/// # Safety
/// `host` must be null or a live pointer previously returned by `rust_lv2_new` and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_free(host: *mut oscairn_lv2_host) {
    if host.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        drop(Box::from_raw(host));
    }));
}

/// Reports the host's immutable descriptor, features, audio ports, and parameters to `to`.
///
/// # Safety
/// `host` and `to` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_describe(host: *const oscairn_lv2_host, to: *const oscairn_lv2_description) {
    if host.is_null() || to.is_null() {
        return;
    }
    let h = &(*host).host;
    let cb = &*to;
    let d = h.descriptor();
    let (path, path_len) = str_parts(&d.path);
    let (id, id_len) = str_parts(&d.id);
    let (name, name_len) = str_parts(&d.name);
    let (vendor, vendor_len) = str_parts(&d.vendor);
    let (version, version_len) = str_parts(&d.version);
    let (description, description_len) = str_parts(&d.description);
    let raw_d = oscairn_lv2_descriptor { path, path_len, id, id_len, name, name_len, vendor, vendor_len, version, version_len, description, description_len };
    (cb.descriptor)(cb.context, &raw_d);
    for f in &d.features {
        let (ptr, len) = str_parts(f);
        (cb.feature)(cb.context, ptr, len);
    }
    for (input, list) in [(true, h.input_ports()), (false, h.output_ports())] {
        for p in list {
            let (name, name_len) = str_parts(&p.name);
            let raw_p = oscairn_lv2_port { id: p.id, name, name_len, channels: p.channels, flags: p.flags };
            (cb.port)(cb.context, input, &raw_p);
        }
    }
    for p in h.parameters() {
        let (name, name_len) = str_parts(&p.name);
        let (module, module_len) = str_parts(&p.module);
        let raw_p = oscairn_lv2_parameter { id: p.id, name, name_len, module, module_len, minimum: p.minimum, maximum: p.maximum, default_value: p.default_value, flags: p.flags };
        (cb.parameter)(cb.context, &raw_p);
    }
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_note_input_ports(host: *const oscairn_lv2_host) -> u32 {
    if host.is_null() { 0 } else { (*host).host.note_input_ports() }
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_note_output_ports(host: *const oscairn_lv2_host) -> u32 {
    if host.is_null() { 0 } else { (*host).host.note_output_ports() }
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_supports_state(host: *const oscairn_lv2_host) -> bool {
    !host.is_null() && (*host).host.supports_state()
}

/// # Safety
/// `host` must be null or a valid pointer; called on the control thread.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_service(host: *mut oscairn_lv2_host) {
    if host.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| (*host).host.service()));
}

/// # Safety
/// `host` must be valid; `cb` must be callable with `ctx`.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_properties(
    host: *const oscairn_lv2_host,
    cb: Option<unsafe extern "C" fn(ctx: *mut c_void, info: *const oscairn_lv2_property_info)>,
    ctx: *mut c_void,
) {
    let (Some(h), Some(cb)) = (host.as_ref(), cb) else { return };
    for info in h.host.properties() {
        let (uri, uri_len) = str_parts(&info.uri);
        let (name, name_len) = str_parts(&info.name);
        let raw = oscairn_lv2_property_info { uri, uri_len, name, name_len, type_: property_type_to_u32(info.type_), readable: info.readable, writable: info.writable };
        cb(ctx, &raw);
    }
}

/// # Safety
/// `host` and `value` must be valid; `uri` must be valid for `uri_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_set_property(
    host: *mut oscairn_lv2_host,
    uri: *const c_char,
    uri_len: usize,
    value: *const oscairn_lv2_property_value,
) -> bool {
    let (Some(h), Some(raw)) = (host.as_mut(), value.as_ref()) else { return false };
    let Ok(uri_str) = str_from_raw(uri, uri_len) else { return false };
    let Some(val) = property_value_from_raw(raw) else { return false };
    catch_unwind(AssertUnwindSafe(|| h.host.set_property(uri_str, &val))).unwrap_or(false)
}

/// # Safety
/// `host` must be valid; `uri` must be valid for `uri_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_request_property(host: *mut oscairn_lv2_host, uri: *const c_char, uri_len: usize) -> bool {
    let Some(h) = host.as_mut() else { return false };
    let Ok(uri_str) = str_from_raw(uri, uri_len) else { return false };
    catch_unwind(AssertUnwindSafe(|| h.host.request_property(uri_str))).unwrap_or(false)
}

/// # Safety
/// `host` must be valid; `uri` must be valid for `uri_len` bytes; `cb` must be valid.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_property_value(
    host: *const oscairn_lv2_host,
    uri: *const c_char,
    uri_len: usize,
    cb: Option<unsafe extern "C" fn(ctx: *mut c_void, value: *const oscairn_lv2_property_value)>,
    ctx: *mut c_void,
) -> bool {
    let (Some(h), Some(cb)) = (host.as_ref(), cb) else { return false };
    let Ok(uri_str) = str_from_raw(uri, uri_len) else { return false };
    match h.host.property_value(uri_str) {
        Some(val) => {
            with_property_value(&val, |raw| cb(ctx, raw));
            true
        }
        None => false,
    }
}

/// # Safety
/// `host` must be valid; `assets` must be null or point to a valid callback table whose `context`
/// outlives the resolver registration.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_set_assets(host: *mut oscairn_lv2_host, assets: *const oscairn_lv2_assets) {
    let Some(h) = host.as_mut() else { return };
    if assets.is_null() {
        h.host.set_assets(None);
        h.assets = None;
    } else {
        let mut boxed = Box::new(CAssetResolver(*assets));
        let ptr: *mut dyn AssetResolver = &mut *boxed;
        h.host.set_assets(Some(ptr));
        h.assets = Some(boxed);
    }
}

/// # Safety
/// `host` must be valid; `cb` must be valid.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_asset_dependencies(
    host: *const oscairn_lv2_host,
    cb: Option<unsafe extern "C" fn(ctx: *mut c_void, asset: *const oscairn_lv2_asset)>,
    ctx: *mut c_void,
) {
    let (Some(h), Some(cb)) = (host.as_ref(), cb) else { return };
    for r in h.host.asset_dependencies() {
        let (library, library_len) = bytes_parts(&r.library);
        let (path, path_len) = bytes_parts(&r.path);
        let (sha256, sha256_len) = bytes_parts(&r.sha256);
        let raw = oscairn_lv2_asset { library, library_len, path, path_len, sha256, sha256_len, optional: r.optional };
        cb(ctx, &raw);
    }
}

/// # Safety
/// `host` must be valid; `directory` must be valid for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_save_state(host: *mut oscairn_lv2_host, directory: *const c_char, len: usize) -> bool {
    let Some(h) = host.as_mut() else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 host");
        return false;
    };
    let Ok(dir) = str_from_raw(directory, len) else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid state directory");
        return false;
    };
    match catch_unwind(AssertUnwindSafe(|| h.host.save_state(dir))) {
        Ok(Ok(())) => true,
        Ok(Err(msg)) => {
            set_error(OSCAIRN_LV2_RUNTIME_ERROR, &msg);
            false
        }
        Err(_) => {
            set_error(OSCAIRN_LV2_RUNTIME_ERROR, "LV2 host panicked while saving state");
            false
        }
    }
}

/// # Safety
/// `host` must be valid; `directory` must be valid for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_load_state(host: *mut oscairn_lv2_host, directory: *const c_char, len: usize) -> bool {
    let Some(h) = host.as_mut() else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 host");
        return false;
    };
    let Ok(dir) = str_from_raw(directory, len) else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid state directory");
        return false;
    };
    match catch_unwind(AssertUnwindSafe(|| h.host.load_state(dir))) {
        Ok(Ok(())) => true,
        Ok(Err(msg)) => {
            set_error(OSCAIRN_LV2_RUNTIME_ERROR, &msg);
            false
        }
        Err(_) => {
            set_error(OSCAIRN_LV2_RUNTIME_ERROR, "LV2 host panicked while loading state");
            false
        }
    }
}

/// # Safety
/// `host` must be valid; `cb` must be valid.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_presets(
    host: *mut oscairn_lv2_host,
    cb: Option<unsafe extern "C" fn(ctx: *mut c_void, uri: *const c_char, uri_len: usize, name: *const c_char, name_len: usize)>,
    ctx: *mut c_void,
) {
    let (Some(h), Some(cb)) = (host.as_mut(), cb) else { return };
    for p in h.host.presets() {
        let (uri, uri_len) = str_parts(&p.uri);
        let (name, name_len) = str_parts(&p.name);
        cb(ctx, uri, uri_len, name, name_len);
    }
}

/// # Safety
/// `host` must be valid; `id` must be valid for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_load_preset(host: *mut oscairn_lv2_host, id: *const c_char, len: usize) -> bool {
    let Some(h) = host.as_mut() else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 host");
        return false;
    };
    let Ok(id_str) = str_from_raw(id, len) else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid preset URI");
        return false;
    };
    match catch_unwind(AssertUnwindSafe(|| h.host.load_preset(id_str))) {
        Ok(Ok(())) => true,
        Ok(Err(msg)) => {
            let kind = if msg == "Unknown LV2 preset" { OSCAIRN_LV2_INVALID_ARGUMENT } else { OSCAIRN_LV2_RUNTIME_ERROR };
            set_error(kind, &msg);
            false
        }
        Err(_) => {
            set_error(OSCAIRN_LV2_RUNTIME_ERROR, "LV2 host panicked while loading preset");
            false
        }
    }
}

/// # Safety
/// `host`, `out` (at least 2 `u32` elements), and `count` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_main_audio_ports(host: *const oscairn_lv2_host, input: bool, out: *mut u32, count: *mut u32) -> bool {
    let Some(h) = host.as_ref() else {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid LV2 host");
        return false;
    };
    if out.is_null() || count.is_null() {
        set_error(OSCAIRN_LV2_INVALID_ARGUMENT, "Invalid output buffer");
        return false;
    }
    match h.host.main_audio_ports(input) {
        Ok(ids) => {
            let n = ids.len().min(2);
            for (i, &id) in ids.iter().take(n).enumerate() {
                *out.add(i) = id;
            }
            *count = n as u32;
            true
        }
        Err(msg) => {
            set_error(OSCAIRN_LV2_INVALID_ARGUMENT, &msg);
            false
        }
    }
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_parameter_value(host: *const oscairn_lv2_host, id: u32) -> f64 {
    if host.is_null() { 0.0 } else { (*host).host.parameter_value(id) }
}

/// # Safety
/// `host` must be valid; `cb` must be valid.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_parameter_text(
    host: *const oscairn_lv2_host,
    id: u32,
    value: f64,
    cb: Option<unsafe extern "C" fn(ctx: *mut c_void, text: *const c_char, len: usize)>,
    ctx: *mut c_void,
) {
    let (Some(h), Some(cb)) = (host.as_ref(), cb) else { return };
    let text = h.host.parameter_text(id, value);
    let (ptr, len) = str_parts(&text);
    cb(ctx, ptr, len);
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_set_parameter(host: *mut oscairn_lv2_host, id: u32, value: f64) -> bool {
    let Some(h) = host.as_mut() else { return false };
    h.host.set_parameter(id, value)
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_parameter_gesture(host: *const oscairn_lv2_host, id: u32, begin: bool) -> bool {
    !host.is_null() && (*host).host.parameter_gesture(id, begin)
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_pop_output(host: *mut oscairn_lv2_host) -> bool {
    let Some(h) = host.as_mut() else { return false };
    h.host.pop_output()
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_output_event_drops(host: *const oscairn_lv2_host) -> u64 {
    if host.is_null() { 0 } else { (*host).host.output_event_drops() }
}

/// # Safety
/// `host` must be null or valid; `count` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_output_events(host: *const oscairn_lv2_host, count: *mut u32) -> *const Event {
    let Some(h) = host.as_ref() else {
        if !count.is_null() {
            *count = 0;
        }
        return std::ptr::null();
    };
    let slice = h.host.output_events();
    if !count.is_null() {
        *count = slice.len() as u32;
    }
    slice.as_ptr()
}

/// # Safety
/// `host` must be null or valid; `out` must be valid and non-null.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_statistics(host: *const oscairn_lv2_host, out: *mut oscairn_lv2_statistics) {
    if host.is_null() || out.is_null() {
        return;
    }
    *out = stats_to_c((*host).host.statistics());
}

/// # Safety
/// `host` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn rust_lv2_panic(host: *const oscairn_lv2_host) {
    if !host.is_null() {
        (*host).host.panic();
    }
}

/// # Safety
/// Real-time audio-thread call. `inputs` (if `ni > 0`), `outputs` (if `no > 0`), `events`
/// (if `count > 0`), and `transport` (if non-null) must be valid for `frames` samples / `count`
/// events.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn rust_lv2_process(
    host: *mut oscairn_lv2_host,
    inputs: *const *const f32,
    ni: u32,
    outputs: *mut *mut f32,
    no: u32,
    frames: u32,
    events: *const Event,
    count: u32,
    transport: *const clap_event_transport_t,
) -> bool {
    let Some(h) = host.as_mut() else { return false };
    catch_unwind(AssertUnwindSafe(|| h.host.process(inputs, ni, outputs, no, frames, events, count, transport))).unwrap_or(false)
}
