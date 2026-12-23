// SPDX-License-Identifier: AGPL-3.0-or-later
//! The LV2 host's state (`core/lv2-host/Host.cpp:157-200, 568-660`): restore through the
//! StateBridge, save/load bundles, assets.tsv, presets, and the `setPort`/`getPort` bridge.

use crate::clap::*;
use crate::host::{Host, Quiescent};
use crate::lilv::uri::*;
use crate::lilv::*;
use crate::state_bridge::{AssetReference, StateBridge, LV2_STATE_SUCCESS};
use crate::state_files::{self, Bundle};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::path::Path;
use std::sync::atomic::Ordering;

fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

impl Host {
    /// `Lv2Host::restore` (`Host.cpp:157-183`).
    pub(crate) fn restore(&self, state: *const LilvState, assets: &BTreeMap<Vec<u8>, AssetReference>, directory: &Path) -> Result<(), String> {
        if state.is_null() || unsafe { node_text(lilv_state_get_plugin_uri(state)) } != self.descriptor.id {
            return Err("State belongs to a different LV2 plugin".to_string());
        }
        if unsafe { lilv_state_get_num_properties(state) != 0 } && self.state.is_null() {
            return Err("LV2 plugin has no state interface".to_string());
        }
        let host_ptr = std::ptr::from_ref(self).cast_mut(); // set_port and get_port make a &Host of it
        let _guard = Quiescent::new(self);
        let was_active = self.active.get();
        self.state_port_error.set(false);
        if was_active {
            unsafe { instance_deactivate(self.instance) };
            self.active.set(false);
        }
        let result = (|| -> Result<(), String> {
            let mut bridge = unsafe { StateBridge::new(self.instance, self.state) };
            let mut table = assets.clone();
            bridge.assets = self.assets.get();
            bridge.table = Some(&mut table);
            if !directory.as_os_str().is_empty() {
                let mut bytes = path_bytes(directory);
                if bytes.last() != Some(&b'/') {
                    bytes.push(b'/');
                }
                bridge.directory = bytes;
            }
            let mut proxy = bridge.proxy();
            let instance_ptr = if self.state.is_null() { std::ptr::null_mut() } else { &mut proxy as *mut crate::state_bridge::LilvInstance };
            unsafe {
                lilv_state_restore(
                    state,
                    instance_ptr,
                    Some(crate::load::set_port),
                    host_ptr.cast(),
                    0,
                    self.feature_pointers.as_ptr(),
                );
            }
            if bridge.status != LV2_STATE_SUCCESS || bridge.missing_path || self.state_port_error.get() {
                let message = if bridge.missing_path {
                    let mut m = String::from("Missing LV2 state asset");
                    if !bridge.asset_error.is_empty() {
                        m.push_str(": ");
                        m.push_str(&String::from_utf8_lossy(&bridge.asset_error));
                    }
                    m
                } else {
                    "LV2 plugin rejected state".to_string()
                };
                return Err(message);
            }
            self.state_assets.replace(assets.clone());
            let head = self.head.load(Ordering::SeqCst);
            crate::tsan::acquire(&self.head);
            crate::tsan::release(&self.tail);
            self.tail.store(head, Ordering::SeqCst);
            if let Some(patch) = self.patch.as_ref() {
                patch.clear();
            }
            unsafe { instance_activate(self.instance) };
            self.active.set(true);
            self.faulted.store(false, Ordering::SeqCst);
            self.resume_panic.store(was_active, Ordering::SeqCst);
            Ok(())
        })();
        if result.is_err() {
            self.faulted.store(true, Ordering::SeqCst);
        }
        result
    }

    /// `Lv2Host::saveState` (`Host.cpp:568-593`).
    pub fn save_state(&self, directory: &str) -> Result<(), String> {
        if !self.supports_state() {
            return Err("LV2 plugin has no complete state interface".to_string());
        }
        let mut bundle = Bundle::new(directory)?;
        let host_ptr = std::ptr::from_ref(self).cast_mut(); // set_port and get_port make a &Host of it
        let _guard = Quiescent::new(self);
        if self.faulted.load(Ordering::SeqCst) {
            return Err("Cannot save a failed LV2 instance".to_string());
        }
        if self.patch.as_ref().is_some_and(|p| p.pending() != 0) {
            return Err("Process queued LV2 property requests before saving state".to_string());
        }
        let mut tail = self.tail.load(Ordering::SeqCst);
        let head = self.head.load(Ordering::SeqCst);
        crate::tsan::acquire(&self.head);
        while tail != head {
            // SAFETY: the guard holds the gate, so the queue's reader and the ports are this thread's.
            unsafe { self.apply(&mut *self.ports.get(), &*self.commands[tail % MAX_EVENTS].get()) };
            tail = tail.wrapping_add(1);
        }
        crate::tsan::release(&self.tail);
        self.tail.store(tail, Ordering::SeqCst);
        let mut bridge = unsafe { StateBridge::new(self.instance, self.state) };
        let mut table: BTreeMap<Vec<u8>, AssetReference> = BTreeMap::new();
        bridge.assets = self.assets.get();
        bridge.table = Some(&mut table);
        let dir_bytes = path_bytes(&bundle.temporary.path);
        let dir_c = CString::new(dir_bytes).map_err(|_| "Cannot write LV2 state".to_string())?;
        let scratch_c = CString::new(path_bytes(&self.scratch.path)).map_err(|_| "Cannot write LV2 state".to_string())?;
        let mut proxy = bridge.proxy();
        let state = OwnedState(unsafe {
            lilv_state_new_from_instance(
                self.plugin,
                &mut proxy,
                std::ptr::from_ref(&self.map).cast_mut(),
                scratch_c.as_ptr(),
                dir_c.as_ptr(),
                dir_c.as_ptr(),
                dir_c.as_ptr(),
                Some(crate::load::get_port),
                host_ptr.cast(),
                1 | 2, // LV2_STATE_IS_POD | LV2_STATE_IS_PORTABLE (lv2/state/state.h:85,96)
                self.feature_pointers.as_ptr(),
            )
        });
        if state.0.is_null() || bridge.status != LV2_STATE_SUCCESS {
            let mut message = String::from("LV2 plugin state saving failed");
            if !bridge.asset_error.is_empty() {
                message.push_str(": ");
                message.push_str(&String::from_utf8_lossy(&bridge.asset_error));
            }
            return Err(message);
        }
        let filename = CString::new("state.ttl").unwrap();
        if unsafe { lilv_state_save(self.world, std::ptr::from_ref(&self.map).cast_mut(), std::ptr::from_ref(&self.unmap).cast_mut(), state.0, std::ptr::null(), dir_c.as_ptr(), filename.as_ptr()) } != 0 {
            return Err("Cannot write LV2 state".to_string());
        }
        let mut list: Vec<u8> = Vec::new();
        for (name, reference) in table.iter() {
            list.extend_from_slice(name);
            list.push(b'\t');
            list.extend_from_slice(&reference.library);
            list.push(b'\t');
            list.extend_from_slice(&reference.sha256);
            list.push(b'\t');
            list.extend_from_slice(&reference.path);
            list.push(b'\n');
        }
        if !list.is_empty() {
            state_files::write(&bundle.temporary.path.join("assets.tsv"), &list)?;
        }
        state_files::materialize(&bundle.temporary.path)?;
        bundle.publish()?;
        self.state_assets.replace(table);
        Ok(())
    }

    /// `Lv2Host::loadState` (`Host.cpp:601-620`).
    pub fn load_state(&self, directory: &str) -> Result<(), String> {
        let folder = std::fs::canonicalize(directory).map_err(|e| e.to_string())?;
        let file = folder.join("state.ttl");
        let size = std::fs::metadata(&file).map_err(|e| e.to_string())?.len();
        if size > MAX_STATE_BYTES {
            return Err("LV2 state file exceeds size limit".to_string());
        }
        let file_c = CString::new(path_bytes(&file)).map_err(|_| "Cannot read LV2 state".to_string())?;
        let state = OwnedState(unsafe { lilv_state_new_from_file(self.world, std::ptr::from_ref(&self.map).cast_mut(), std::ptr::null(), file_c.as_ptr()) });
        if state.0.is_null() {
            return Err("Cannot read LV2 state".to_string());
        }
        let mut assets: BTreeMap<Vec<u8>, AssetReference> = BTreeMap::new();
        let list = folder.join("assets.tsv");
        if list.exists() {
            let bytes = state_files::read(&list, 16 * 1024 * 1024)?;
            let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
            if bytes.last() == Some(&b'\n') {
                lines.pop();
            }
            if bytes.is_empty() {
                lines.clear();
            }
            for line in lines {
                let mut fields: Vec<&[u8]> = line.splitn(4, |&b| b == b'\t').collect();
                if fields.len() < 4 {
                    return Err("Invalid LV2 state asset list".to_string());
                }
                let path = fields.pop().unwrap().to_vec();
                let sha = fields.pop().unwrap().to_vec();
                let library = fields.pop().unwrap().to_vec();
                let name = fields.pop().unwrap().to_vec();
                if name.is_empty() || library.is_empty() || path.is_empty() || sha.len() != 64 || assets.len() >= 65536 {
                    return Err("Invalid LV2 state asset list".to_string());
                }
                assets.insert(name, AssetReference { library, path, sha256: sha, optional: false });
            }
        }
        self.restore(state.0, &assets, &folder)
    }

    /// `Lv2Host::presets` (`Host.cpp:621-632`).
    pub fn presets(&self) -> Vec<PresetInfo> {
        let type_node = unsafe { OwnedNode::uri(self.world, PRESETS__PRESET) };
        let label = unsafe { OwnedNode::uri(self.world, RDFS__LABEL) };
        let related = OwnedNodes(unsafe { lilv_plugin_get_related(self.plugin, type_node.as_ptr()) });
        let mut result = Vec::new();
        if related.0.is_null() {
            return result;
        }
        unsafe {
            let mut i = lilv_nodes_begin(related.0);
            while !lilv_nodes_is_end(related.0, i) {
                let node = lilv_nodes_get(related.0, i);
                lilv_world_load_resource(self.world, node);
                let name = OwnedNode(lilv_world_get(self.world, node, label.as_ptr(), std::ptr::null()));
                result.push(PresetInfo { uri: node_text(node), name: node_text(name.as_ptr()) });
                i = lilv_nodes_next(related.0, i);
            }
        }
        result
    }

    /// `Lv2Host::loadPreset` (`Host.cpp:633-639`).
    pub fn load_preset(&self, id: &str) -> Result<(), String> {
        let available = self.presets();
        if !available.iter().any(|p| p.uri == id) {
            return Err("Unknown LV2 preset".to_string());
        }
        let node = unsafe { OwnedNode::uri(self.world, id) };
        let state = OwnedState(unsafe { lilv_state_new_from_world(self.world, std::ptr::from_ref(&self.map).cast_mut(), node.as_ptr()) });
        if state.0.is_null() {
            return Err("Cannot read LV2 preset".to_string());
        }
        self.restore(state.0, &BTreeMap::new(), Path::new(""))
    }
}
