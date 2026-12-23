// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/ControllerPorts.{h,cpp}`: external controller profiles, choices and MIDI ports.

use crate::json::{self, Value};
use crate::profile::{self, ProfileChoices};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

#[cfg(all(test, unix))]
mod unix_tests;

pub use crate::profile::{control_groups, read_profile, ControlGroup, Profile};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerProfile {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiPort {
    pub name: String,
    pub profiles: Vec<ControllerProfile>,
    pub automatic: bool,
    pub chosen: Vec<String>,
    pub playing: Vec<String>,
    pub use_: String,
    pub ignored: bool,
}
impl Default for MidiPort {
    fn default() -> Self {
        Self { name: String::new(), profiles: Vec::new(), automatic: true, chosen: Vec::new(), playing: Vec::new(), use_: String::new(), ignored: false }
    }
}
impl MidiPort {
    pub fn new() -> Self {
        Self::default()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerPort {
    pub input: String,
    pub device: String,
    pub port: u32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    pub groups: Vec<ControlGroup>,
    pub ports: Vec<ControllerPort>,
    pub ignored: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Surface {
    pub input: usize,
    pub device: String,
    pub port: u32,
    pub display: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub output: usize,
    pub device: String,
    pub port: u32,
}

/// What went wrong, and whether what was asked is at fault (the C++'s `std::invalid_argument`), not keeping it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControllerPortsError(pub String, pub bool);
impl fmt::Display for ControllerPortsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
impl std::error::Error for ControllerPortsError {}
fn error(message: impl Into<String>) -> ControllerPortsError {
    ControllerPortsError(message.into(), false)
}
fn invalid(message: impl Into<String>) -> ControllerPortsError {
    ControllerPortsError(message.into(), true)
}

#[derive(Default)]
struct State {
    choices: ProfileChoices,
    ignored: Vec<String>,
    inputs: Vec<String>,
    changes: u64,
}

/// The engine's controller registry. The mutex has the same role as `ControllerPorts::lock_`:
/// input threads and the control thread may query it concurrently. A poisoned lock is recovered
/// rather than turning a hostile caller into a panic.
pub struct ControllerPorts {
    profiles: Vec<Profile>,
    data_home: Option<PathBuf>,
    state: Mutex<State>,
}

impl ControllerPorts {
    /// Loads the built-in controllers and replacement profile files, then reads the kept choices.
    /// An unavailable home folder disables persistence, as the C++ constructor's catch block does.
    pub fn new(files: &[String]) -> Result<Self, ControllerPortsError> {
        let profiles = profile::controller_profiles(files).map_err(error)?;
        let data = data_home().ok();
        let configuration = configuration_folder().ok();
        Self::from_profiles_optional(profiles, data.as_deref(), configuration.as_deref())
    }

    /// Same as `new`, with explicit folders for an isolated engine or test.
    pub fn with_folders(files: &[String], data_home: &Path, configuration_home: &Path) -> Result<Self, ControllerPortsError> {
        let profiles = profile::controller_profiles(files).map_err(error)?;
        Self::from_profiles(profiles, data_home, configuration_home)
    }

    /// Constructs from already parsed profiles. This is useful for embedders which read profiles
    /// themselves; file-based construction remains `new`/`with_folders`.
    pub fn from_profiles(profiles: Vec<Profile>, data_home: &Path, configuration_home: &Path) -> Result<Self, ControllerPortsError> {
        Self::from_profiles_optional(profiles, Some(data_home), Some(configuration_home))
    }

    fn from_profiles_optional(mut profiles: Vec<Profile>, data_home: Option<&Path>, configuration_home: Option<&Path>) -> Result<Self, ControllerPortsError> {
        profiles.sort_by(|a, b| a.id.cmp(&b.id));
        let mut state = State::default();
        if let Some(data) = data_home {
            let kept = data.join("controllers.json");
            if kept.exists() {
                if let Ok(text) = std::fs::read_to_string(&kept) {
                    if let Some(value) = json::parse(&text) {
                        if value.get("format").and_then(Value::as_str) == Some("oscairn.controllers") {
                            if let Some(choices) = value.get("choices").and_then(Value::as_object) {
                                for (port, ids) in choices {
                                    if let Some(ids) = ids.as_array() {
                                        state.choices.insert(port.clone(), ids.iter().filter_map(Value::as_str).map(str::to_string).collect());
                                    }
                                }
                            }
                            if let Some(ignored) = value.get("ignored").and_then(Value::as_array) {
                                state.ignored = ignored.iter().filter_map(Value::as_str).map(str::to_string).collect();
                            }
                        }
                    }
                }
                return Ok(Self { profiles, data_home: Some(data.to_path_buf()), state: Mutex::new(state) });
            }
            if let Some(configuration) = configuration_home {
                let old = configuration.join("controller-profiles.json");
                if old.is_file() {
                    if let Ok(text) = std::fs::read_to_string(&old) {
                        if let Some(value) = json::parse(&text) {
                            if let Some(choices) = value.as_object() {
                                for (port, ids) in choices {
                                    if let Some(ids) = ids.as_array() {
                                        let ids: Vec<String> = ids.iter().filter_map(Value::as_str).map(str::to_string).collect();
                                        if !ids.is_empty() {
                                            state.choices.insert(port.clone(), ids);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // The app's old file is left untouched. Like the C++ constructor's catch block,
                    // failure to migrate is not a profile refusal.
                    match write_state(&state, data) {
                        Ok(()) => eprintln!(
                            "oscairn: the controller profiles chosen for {} ports, taken over from {}",
                            state.choices.len(),
                            old.display()
                        ),
                        Err(why) => eprintln!("oscairn: the controller profiles chosen are not read: {why}"),
                    }
                }
            }
        }
        Ok(Self { profiles, data_home: data_home.map(Path::to_path_buf), state: Mutex::new(state) })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_inputs(&self, names: Vec<String>) {
        let mut state = self.lock();
        if state.inputs != names {
            state.inputs = names;
            state.changes = state.changes.wrapping_add(1);
        }
    }

    pub fn changes(&self) -> u64 {
        self.lock().changes
    }

    fn write(&self, state: &State) -> Result<(), ControllerPortsError> {
        let Some(data) = &self.data_home else {
            return Err(error("cannot write controllers.json"));
        };
        write_state(state, data)
    }

    pub fn choose(&self, input: &str, profiles: Option<Vec<String>>) -> Result<Vec<MidiPort>, ControllerPortsError> {
        {
            let mut state = self.lock();
            validate_input(input)?;
            if let Some(ids) = &profiles {
                for id in ids {
                    if !self.profiles.iter().any(|profile| profile.id == *id) {
                        return Err(invalid(format!("No controller profile is named {id}")));
                    }
                }
            }
            let before = state.choices.clone();
            if let Some(ids) = profiles {
                state.choices.insert(input.to_string(), ids);
            } else {
                state.choices.remove(input);
            }
            if let Err(write_error) = self.write(&state) {
                state.choices = before;
                return Err(error(format!("Not kept, so not changed: {write_error}")));
            }
            state.changes = state.changes.wrapping_add(1);
        }
        Ok(self.list())
    }

    pub fn ignore(&self, input: &str, ignored: bool) -> Result<Vec<MidiPort>, ControllerPortsError> {
        {
            let mut state = self.lock();
            validate_input(input)?;
            let before = state.ignored.clone();
            state.ignored.retain(|name| name != input);
            if ignored {
                state.ignored.push(input.to_string());
            }
            if let Err(write_error) = self.write(&state) {
                state.ignored = before;
                return Err(error(format!("Not kept, so not changed: {write_error}")));
            }
            state.changes = state.changes.wrapping_add(1);
        }
        Ok(self.list())
    }
}

fn validate_input(input: &str) -> Result<(), ControllerPortsError> {
    if input.is_empty() || input.len() > 256 {
        Err(invalid("A MIDI input is named by up to 256 bytes"))
    } else {
        Ok(())
    }
}

pub(crate) fn data_home() -> Result<PathBuf, String> {
    if let Some(home) = std::env::var_os("OSCAIRN_DATA_HOME").filter(|home| !home.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .filter(|home| !home.is_empty())
            .map(|home| PathBuf::from(home).join("Oscairn"))
            .ok_or_else(|| "cannot find the user's application data folder (APPDATA) for the library".into());
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).ok_or_else(|| "cannot find the user's home folder for the library".to_string())?;
    if cfg!(target_os = "macos") {
        return Ok(PathBuf::from(home).join("Library/Application Support/Oscairn"));
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|home| !home.is_empty()) {
        return Ok(PathBuf::from(xdg).join("oscairn"));
    }
    Ok(PathBuf::from(home).join(".local/share/oscairn"))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod passwd {
    use std::os::raw::{c_char, c_uint};

    // Layouts from the macOS and Linux pwd.h declarations used by SessionSetup.cpp.
    #[repr(C)]
    pub struct Passwd {
        _pw_name: *mut c_char,
        _pw_passwd: *mut c_char,
        _pw_uid: c_uint,
        _pw_gid: c_uint,
        #[cfg(target_os = "macos")]
        _pw_change: i64,
        #[cfg(target_os = "macos")]
        _pw_class: *mut c_char,
        _pw_gecos: *mut c_char,
        pub pw_dir: *mut c_char,
        _pw_shell: *mut c_char,
        #[cfg(target_os = "macos")]
        _pw_expire: i64,
    }

    unsafe extern "C" {
        pub fn getuid() -> c_uint;
        pub fn getpwuid(uid: c_uint) -> *mut Passwd;
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn passwd_home() -> PathBuf {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStringExt;

    // SAFETY: getuid has no preconditions; getpwuid returns null or a pointer to static passwd storage.
    let entry = unsafe { passwd::getpwuid(passwd::getuid()) };
    if entry.is_null() {
        return PathBuf::from("/");
    }
    // SAFETY: entry is non-null and points to a valid passwd; pw_dir is checked before use.
    let directory = unsafe { (*entry).pw_dir };
    if directory.is_null() {
        return PathBuf::from("/");
    }
    // SAFETY: POSIX passwd strings are NUL-terminated, and directory is non-null.
    let bytes = unsafe { CStr::from_ptr(directory) }.to_bytes().to_vec();
    PathBuf::from(std::ffi::OsString::from_vec(bytes))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn passwd_home() -> PathBuf {
    PathBuf::from("/")
}

/// `SessionSetup.cpp`'s `configurationFolder`: the user's configuration folder.
pub fn configuration_folder() -> Result<PathBuf, String> {
    if let Some(home) = std::env::var_os("OSCAIRN_CONFIG_HOME").filter(|home| !home.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    if cfg!(windows) {
        return windows_configuration_folder();
    }
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(passwd_home);
    if cfg!(target_os = "macos") {
        Ok(home.join("Library/Application Support/Oscairn"))
    } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|home| !home.is_empty()) {
        Ok(PathBuf::from(xdg).join("Oscairn"))
    } else {
        Ok(home.join(".config/Oscairn"))
    }
}

fn windows_configuration_folder() -> Result<PathBuf, String> {
    // SessionSetup.cpp returns an empty path when APPDATA is unavailable.
    Ok(std::env::var_os("APPDATA")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join("Oscairn"))
        .unwrap_or_default())
}

fn write_state(state: &State, data_home: &Path) -> Result<(), ControllerPortsError> {
    let mut text = String::from("{\"format\":\"oscairn.controllers\",\"version\":1,\"choices\":{");
    let mut first = true;
    for (port, ids) in &state.choices {
        if !first {
            text.push(',');
        }
        first = false;
        text.push_str(&json::quote(port));
        text.push_str(":[");
        for (index, id) in ids.iter().enumerate() {
            if index != 0 {
                text.push(',');
            }
            text.push_str(&json::quote(id));
        }
        text.push(']');
    }
    text.push_str("},\"ignored\":[");
    for (index, name) in state.ignored.iter().enumerate() {
        if index != 0 {
            text.push(',');
        }
        text.push_str(&json::quote(name));
    }
    text.push_str("]}\n");
    write_atomically(&data_home.join("controllers.json"), text.as_bytes()).map_err(error)
}

pub(crate) fn write_atomically(file: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let failed = || format!("cannot write {}", file.display());
    let folder = file.parent().ok_or_else(failed)?;
    std::fs::create_dir_all(folder).map_err(|_| failed())?;
    let name = file.file_name().ok_or_else(failed)?.to_string_lossy();
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let temporary = folder.join(format!(".{name}.{}.{serial}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // 0644 under every umask, as the C++ writeAtomically opens it.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
    let written = options.open(&temporary).and_then(|mut output| {
        output.write_all(bytes)?;
        output.sync_all()
    });
    if written.and_then(|()| std::fs::rename(&temporary, file)).is_err() {
        let _ = std::fs::remove_file(&temporary);
        return Err(failed());
    }
    if !cfg!(windows) {
        let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}

impl ControllerPorts {
    /// The inputs in system order, with every fitting profile, the chosen and playing profiles,
    /// and whether controls, Mackie, a duplicate, or nothing plays each one (`list`).
    pub fn list(&self) -> Vec<MidiPort> {
        let state = self.lock();
        let midi = profile::match_ports(&self.profiles, &state.inputs, "midi", &state.choices);
        let mackie = profile::match_ports(&self.profiles, &state.inputs, "mackie", &state.choices);
        let duplicates = profile::ignored_inputs(&self.profiles, &state.inputs, &state.choices);
        let matched = |matches: &[profile::PortMatch], input| matches.iter().any(|m| m.input == input);
        let mut out = Vec::new();
        for (index, name) in state.inputs.iter().enumerate() {
            let mut port = MidiPort::new();
            port.name = name.clone();
            for profile_index in profile::profiles_for(&self.profiles, &state.inputs, index) {
                if let Some(profile) = self.profiles.get(profile_index) {
                    port.profiles.push(ControllerProfile { id: profile.id.clone(), name: profile.name.clone() });
                }
            }
            if let Some(chosen) = state.choices.get(name) {
                port.automatic = false;
                port.chosen = chosen.clone();
                for id in chosen {
                    for profile in &self.profiles {
                        if profile.id == *id && !port.profiles.iter().any(|known| known.id == *id) {
                            port.profiles.push(ControllerProfile { id: profile.id.clone(), name: profile.name.clone() });
                        }
                    }
                }
            }
            for profile_index in profile::profiles_of(&self.profiles, &state.inputs, index, &state.choices) {
                if let Some(profile) = self.profiles.get(profile_index) {
                    port.playing.push(profile.id.clone());
                }
            }
            port.use_ = if matched(&midi, index) {
                "controls"
            } else if matched(&mackie, index) {
                "mackie"
            } else if !port.playing.is_empty() && duplicates.contains(name) {
                "duplicate"
            } else {
                ""
            }
            .to_string();
            if port.use_.is_empty() {
                port.playing.clear();
            }
            port.ignored = state.ignored.contains(name);
            out.push(port);
        }
        out
    }

    /// What the engine plays: joined groups, bound MIDI ports, and all ignored inputs.
    pub fn applied(&self) -> Applied {
        let state = self.lock();
        let mut applied = Applied::default();
        let mut joined = vec![false; self.profiles.len()];
        for m in profile::match_ports(&self.profiles, &state.inputs, "midi", &state.choices) {
            if let (Some(input), Some(profile)) = (state.inputs.get(m.input), self.profiles.get(m.profile)) {
                applied.ports.push(ControllerPort { input: input.clone(), device: profile.id.clone(), port: m.port as u32 });
                if let Some(flag) = joined.get_mut(m.profile) {
                    *flag = true;
                }
            }
        }
        applied.ignored = profile::ignored_inputs(&self.profiles, &state.inputs, &state.choices);
        for name in &state.inputs {
            if state.ignored.contains(name) {
                applied.ignored.push(name.clone());
            }
        }
        for m in profile::match_ports(&self.profiles, &state.inputs, "mackie", &state.choices) {
            if let Some(input) = state.inputs.get(m.input) {
                applied.ignored.push(input.clone());
            }
            if let Some(flag) = joined.get_mut(m.profile) {
                *flag = true;
            }
        }
        for (index, profile) in self.profiles.iter().enumerate() {
            if joined.get(index) == Some(&true) {
                applied.groups.extend(profile::control_groups(profile));
            }
        }
        applied
    }

    /// The Mackie ports read by `ControllerSurfaces`, in input order.
    pub fn surfaces(&self) -> Vec<Surface> {
        let state = self.lock();
        let mut out = Vec::new();
        for m in profile::match_ports(&self.profiles, &state.inputs, "mackie", &state.choices) {
            let Some(profile) = self.profiles.get(m.profile) else {
                continue;
            };
            let port = usize::try_from(m.port - 1).ok().and_then(|index| profile.midi.ports.get(index));
            out.push(Surface { input: m.input, device: profile.id.clone(), port: m.port as u32, display: port.is_some_and(|port| port.display) });
        }
        out
    }

    /// Which named outputs take values back: Mackie ports and feedback-enabled MIDI controls.
    pub fn outputs(&self, names: &[String]) -> Vec<Output> {
        let state = self.lock();
        let mut joined = vec![false; self.profiles.len()];
        let midi = profile::match_ports(&self.profiles, &state.inputs, "midi", &state.choices);
        let mackie = profile::match_ports(&self.profiles, &state.inputs, "mackie", &state.choices);
        for m in midi.iter().chain(mackie.iter()) {
            if let Some(flag) = joined.get_mut(m.profile) {
                *flag = true;
            }
        }
        let mut out = Vec::new();
        for protocol in ["midi", "mackie"] {
            for m in profile::match_ports(&self.profiles, names, protocol, &state.choices) {
                let Some(profile) = self.profiles.get(m.profile) else {
                    continue;
                };
                let wanted = if protocol == "mackie" {
                    mackie.iter().any(|input| input.profile == m.profile && input.port == m.port)
                } else {
                    joined.get(m.profile) == Some(&true) && profile.controls.iter().any(|control| control.midi.feedback && control.midi.port == m.port)
                };
                if wanted {
                    out.push(Output { output: m.input, device: profile.id.clone(), port: m.port as u32 });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod windows_tests;
