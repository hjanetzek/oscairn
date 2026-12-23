// SPDX-License-Identifier: MIT
//! CLAP preset discovery, the Rust counterpart of `preset-discovery-plugin.hpp`: a binary's one provider says only
//! where its presets are and what each is called. Implement [`Presets`] and export it with
//! `oscairn_plugin::entry!(MyPlugin; presets = MyPresets);`. A preset is then loaded by its location and key:
//! [`crate::Plugin::load_preset`], and [`crate::contexts::Sounds::preset`] for a sound context.
use clap_sys::factory::preset_discovery::*;
use clap_sys::universal_plugin_id::clap_universal_plugin_id;
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::{null, null_mut};

/// Where a preset is: inside the plugin (its key tells them apart), or in a file (a key only when it holds several).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetLocation<'a> {
    Plugin,
    File(&'a str),
}

impl<'a> PresetLocation<'a> {
    /// CLAP's kind and path; None for an unknown kind, a file without a path or a path that is not UTF-8.
    ///
    /// # Safety
    /// `location` is null or a NUL-terminated string that lives for `'a`.
    pub(crate) unsafe fn read(kind: u32, location: *const c_char) -> Option<PresetLocation<'a>> {
        match (kind, location.is_null()) {
            (CLAP_PRESET_DISCOVERY_LOCATION_PLUGIN, true) => Some(PresetLocation::Plugin),
            // SAFETY: the caller's.
            (CLAP_PRESET_DISCOVERY_LOCATION_FILE, false) => unsafe { CStr::from_ptr(location) }.to_str().ok().map(PresetLocation::File),
            _ => None,
        }
    }
}

/// A binary's preset provider.
pub trait Presets: 'static {
    const ID: &'static CStr;
    const NAME: &'static CStr;
    const VENDOR: &'static CStr;
    /// The plugin its presets are for.
    const PLUGIN_ID: &'static CStr;
    /// Where the presets are.
    fn declare(to: &mut Declarations);
    /// The presets in one location: [`Listing::add`] for each, until it returns false.
    fn list(location: PresetLocation, to: &mut Listing);
}

/// Says where presets are, during [`Presets::declare`].
pub struct Declarations<'a> {
    indexer: &'a clap_preset_discovery_indexer,
    ok: bool,
}

impl Declarations<'_> {
    fn location(&mut self, name: &str, kind: u32, path: Option<&CStr>, flags: u32) {
        let Ok(name) = CString::new(name) else {
            self.ok = false;
            return;
        };
        let l = clap_preset_discovery_location { flags, name: name.as_ptr(), kind, location: path.map_or(null(), CStr::as_ptr) };
        // SAFETY: the host's indexer, during its init call; our strings live through it.
        self.ok &= self.indexer.declare_location.is_some_and(|f| unsafe { f(self.indexer, &l) });
    }
    /// Presets inside the plugin.
    pub fn inside(&mut self, name: &str) {
        self.location(name, CLAP_PRESET_DISCOVERY_LOCATION_PLUGIN, None, CLAP_PRESET_DISCOVERY_IS_FACTORY_CONTENT);
    }
    /// A file, or a folder searched for files ending ".`extension`" (empty: every file). Oscairn applies every
    /// declared extension to every folder of the provider. `flags` are `CLAP_PRESET_DISCOVERY_IS_*`.
    pub fn files(&mut self, name: &str, path: &str, extension: &str, flags: u32) {
        let (Ok(c_name), Ok(c_path), Ok(c_extension)) = (CString::new(name), CString::new(path), CString::new(extension)) else {
            self.ok = false;
            return;
        };
        let t = clap_preset_discovery_filetype { name: c_name.as_ptr(), description: null(), file_extension: c_extension.as_ptr() };
        // SAFETY: as location.
        self.ok &= self.indexer.declare_filetype.is_some_and(|f| unsafe { f(self.indexer, &t) });
        self.location(name, CLAP_PRESET_DISCOVERY_LOCATION_FILE, Some(&c_path), flags);
    }
    /// The host's indexer, for what this has no method for (`oscairn.assets`' library_root, a sound pack).
    pub fn indexer(&self) -> *const clap_preset_discovery_indexer {
        self.indexer
    }
}

/// Takes the presets of one location, during [`Presets::list`].
pub struct Listing<'a> {
    receiver: &'a clap_preset_discovery_metadata_receiver,
    plugin_id: &'static CStr,
    more: bool,
}

impl Listing<'_> {
    /// A preset of this location, its key None for a file that is one preset. False when the host wants no more.
    pub fn add(&mut self, name: &str, key: Option<&str>) -> bool {
        let (Ok(name), Ok(key)) = (CString::new(name), key.map(CString::new).transpose()) else {
            self.error("a preset's name or key holds a NUL");
            return self.more;
        };
        let key = key.as_ref().map_or(null(), |k| k.as_ptr());
        // SAFETY: the host's receiver, during its get_metadata call; our strings live through each call.
        self.more = self.more && self.receiver.begin_preset.is_some_and(|f| unsafe { f(self.receiver, name.as_ptr(), key) });
        if let (true, Some(f)) = (self.more, self.receiver.add_plugin_id) {
            let id = clap_universal_plugin_id { abi: c"clap".as_ptr(), id: self.plugin_id.as_ptr() };
            // SAFETY: as above.
            unsafe { f(self.receiver, &id) }
        }
        self.more
    }
    /// Tells the host why this location was not read.
    pub fn error(&mut self, message: &str) {
        let message = CString::new(message.replace('\0', " ")).unwrap_or_default();
        if let Some(f) = self.receiver.on_error {
            // SAFETY: as add.
            unsafe { f(self.receiver, 0, message.as_ptr()) }
        }
    }
}

/// A binary's preset-discovery factory: [`crate::entry!`] makes one static.
#[doc(hidden)]
#[repr(C)]
pub struct PresetFactory {
    raw: clap_preset_discovery_factory, // first: the host's pointer to it is a pointer to the PresetFactory
    descriptor: clap_preset_discovery_provider_descriptor,
}

impl PresetFactory {
    pub const fn of<P: Presets>() -> PresetFactory {
        PresetFactory {
            raw: clap_preset_discovery_factory { count: Some(count), get_descriptor: Some(descriptor), create: Some(create::<P>) },
            descriptor: clap_preset_discovery_provider_descriptor {
                clap_version: crate::CLAP_VERSION,
                id: P::ID.as_ptr(),
                name: P::NAME.as_ptr(),
                vendor: P::VENDOR.as_ptr(),
            },
        }
    }
    /// # Safety
    /// `id` is a NUL-terminated string.
    pub unsafe fn get(&'static self, id: *const c_char) -> *const c_void {
        // SAFETY: the caller's.
        let ours = !id.is_null() && [CLAP_PRESET_DISCOVERY_FACTORY_ID, CLAP_PRESET_DISCOVERY_FACTORY_ID_COMPAT].contains(&unsafe { CStr::from_ptr(id) });
        if ours {
            std::ptr::from_ref(self).cast()
        } else {
            null()
        }
    }
}

unsafe extern "C" fn count(_: *const clap_preset_discovery_factory) -> u32 {
    1
}

unsafe extern "C" fn descriptor(f: *const clap_preset_discovery_factory, index: u32) -> *const clap_preset_discovery_provider_descriptor {
    if index == 0 {
        // SAFETY: the host passes back our factory, whose first field `f` points at.
        unsafe { &raw const (*f.cast::<PresetFactory>()).descriptor }
    } else {
        null()
    }
}

#[repr(C)]
struct Provider {
    raw: clap_preset_discovery_provider, // first, as in PresetFactory
    indexer: *const clap_preset_discovery_indexer,
}

unsafe extern "C" fn create<P: Presets>(
    f: *const clap_preset_discovery_factory,
    indexer: *const clap_preset_discovery_indexer,
    id: *const c_char,
) -> *const clap_preset_discovery_provider {
    // SAFETY: the host's NUL-terminated id.
    if indexer.is_null() || id.is_null() || unsafe { CStr::from_ptr(id) } != P::ID {
        return null();
    }
    let raw = clap_preset_discovery_provider {
        // SAFETY: the host passes back our factory.
        desc: unsafe { descriptor(f, 0) },
        provider_data: null_mut(),
        init: Some(provider_init::<P>),
        destroy: Some(provider_destroy),
        get_metadata: Some(provider_list::<P>),
        get_extension: Some(provider_extension),
    };
    Box::into_raw(Box::new(Provider { raw, indexer })).cast()
}

unsafe extern "C" fn provider_init<P: Presets>(p: *const clap_preset_discovery_provider) -> bool {
    // SAFETY: our provider, and the host's indexer, which outlives it.
    let indexer = unsafe { &*(*p.cast::<Provider>()).indexer };
    catch_unwind(AssertUnwindSafe(|| {
        let mut d = Declarations { indexer, ok: true };
        P::declare(&mut d);
        d.ok
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn provider_destroy(p: *const clap_preset_discovery_provider) {
    // SAFETY: our provider, from Box::into_raw, destroyed once.
    drop(unsafe { Box::from_raw(p.cast::<Provider>().cast_mut()) });
}

unsafe extern "C" fn provider_list<P: Presets>(
    _: *const clap_preset_discovery_provider,
    kind: u32,
    location: *const c_char,
    receiver: *const clap_preset_discovery_metadata_receiver,
) -> bool {
    // SAFETY: the host's receiver and NUL-terminated location for this call.
    let (Some(receiver), Some(location)) = (unsafe { receiver.as_ref() }, unsafe { PresetLocation::read(kind, location) }) else { return false };
    catch_unwind(AssertUnwindSafe(|| P::list(location, &mut Listing { receiver, plugin_id: P::PLUGIN_ID, more: true }))).is_ok()
}

unsafe extern "C" fn provider_extension(_: *const clap_preset_discovery_provider, _: *const c_char) -> *const c_void {
    null()
}
