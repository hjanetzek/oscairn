// SPDX-License-Identifier: AGPL-3.0-or-later
//! Unit tests for `ControllerPorts`, following `controller_ports_test.cpp` without opening MIDI.

use oscairn_audio_host::controller_ports::{control_groups, read_profile, ControllerPorts};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static NEXT: AtomicU64 = AtomicU64::new(0);
static ENV_LOCK: Mutex<()> = Mutex::new(());
struct EnvRestore(Vec<(&'static str, Option<OsString>)>);
impl Drop for EnvRestore {
    fn drop(&mut self) {
        for (key, value) in self.0.drain(..) {
            if let Some(value) = value {
                std::env::set_var(key, value);
            } else {
                std::env::remove_var(key);
            }
        }
    }
}
struct TempDir(PathBuf);
impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("oscairn-rust-controller-ports-{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}
fn port<'a>(ports: &'a [oscairn_audio_host::controller_ports::MidiPort], name: &str) -> &'a oscairn_audio_host::controller_ports::MidiPort {
    ports.iter().find(|port| port.name == name).unwrap()
}

#[test]
fn cpp_reference_flow_and_persistence() {
    let root = TempDir::new("reference");
    let data = root.path().join("data");
    let configuration = root.path().join("config");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&configuration).unwrap();
    let stock = include_str!("../../../common/profiles/smk37-elite.json");
    let custom_text = stock
        .replace("\"smk37-elite\"", "\"smk37-elite-custom\"")
        .replace("(stock firmware)", "(custom firmware)")
        .replace("\"ignore\": true", "\"ignore\": false");
    let custom = root.path().join("smk37-custom.json");
    std::fs::write(&custom, custom_text).unwrap();
    let old = configuration.join("controller-profiles.json");
    std::fs::write(&old, r#"{"SMK-37 Elite -Master": ["smk37-elite-custom"]}"#).unwrap();
    let files = vec![custom.to_string_lossy().into_owned()];
    let ports = ControllerPorts::with_folders(&files, &data, &configuration).unwrap();
    let kept = data.join("controllers.json");
    assert!(kept.is_file());
    assert!(std::fs::read_to_string(&kept).unwrap().contains("smk37-elite-custom"));
    assert!(old.is_file());
    let inputs = strings(&["IAC Bus 1", "SMK-37 Elite -Private", "SMK-37 Elite -Master", "SMK-37 Elite -MCP"]);
    ports.set_inputs(inputs.clone());
    let listed = ports.list();
    assert_eq!(listed.len(), 4);
    let iac = port(&listed, "IAC Bus 1");
    assert!(iac.profiles.is_empty() && iac.automatic && iac.use_.is_empty() && !iac.ignored);
    let master = port(&listed, "SMK-37 Elite -Master");
    assert_eq!(master.profiles.len(), 2);
    assert_eq!(master.profiles[0].id, "smk37-elite");
    assert_eq!(master.profiles[1].name, "SMK37 Elite (custom firmware)");
    assert!(!master.automatic);
    assert_eq!(master.chosen, strings(&["smk37-elite-custom"]));
    assert_eq!(master.playing, strings(&["smk37-elite-custom"]));
    assert_eq!(master.use_, "controls");
    let duplicate = port(&listed, "SMK-37 Elite -Private");
    assert!(duplicate.automatic);
    assert_eq!(duplicate.playing, strings(&["smk37-elite"]));
    assert_eq!(duplicate.use_, "duplicate");
    let mcp = port(&listed, "SMK-37 Elite -MCP");
    assert_eq!(mcp.playing, strings(&["smk37-elite"]));
    assert_eq!(mcp.use_, "mackie");

    let played = ports.applied();
    let stock_groups = control_groups(&read_profile("smk37-elite").unwrap()).len();
    assert_eq!(played.ports.len(), 1);
    assert_eq!(played.ports[0].input, "SMK-37 Elite -Master");
    assert_eq!(played.ports[0].device, "smk37-elite-custom");
    assert_eq!(played.ports[0].port, 1);
    assert_eq!(played.groups.len(), 2 * stock_groups);
    assert_eq!(played.ignored, strings(&["SMK-37 Elite -Private", "SMK-37 Elite -MCP"]));

    let changes = ports.changes();
    let chosen = ports.choose("SMK-37 Elite -Master", Some(Vec::new())).unwrap();
    let chosen = port(&chosen, "SMK-37 Elite -Master");
    assert!(!chosen.automatic && chosen.chosen.is_empty() && chosen.playing.is_empty() && chosen.use_.is_empty());
    assert!(ports.changes() > changes && ports.applied().ports.is_empty());
    let chosen = ports.choose("SMK-37 Elite -Master", Some(strings(&["smk37-elite", "smk37-elite-custom"]))).unwrap();
    assert_eq!(port(&chosen, "SMK-37 Elite -Master").playing, strings(&["smk37-elite", "smk37-elite-custom"]));
    assert_eq!(ports.applied().ports.len(), 2);
    let chosen = ports.choose("SMK-37 Elite -Master", None).unwrap();
    assert!(port(&chosen, "SMK-37 Elite -Master").automatic);
    assert_eq!(port(&chosen, "SMK-37 Elite -Master").playing, strings(&["smk37-elite"]));
    assert!(ports.choose("SMK-37 Elite -Master", Some(strings(&["nonesuch"]))).is_err());
    ports.choose("SMK-37 Elite -Master", Some(strings(&["smk37-elite-custom"]))).unwrap();
    ports.choose("Left keyboard", Some(strings(&["smk37-elite-custom"]))).unwrap();
    let mut renamed = inputs.clone();
    renamed.push("Left keyboard".into());
    ports.set_inputs(renamed);
    let renamed = ports.list();
    let renamed = port(&renamed, "Left keyboard");
    assert_eq!(renamed.profiles.len(), 1);
    assert_eq!(renamed.profiles[0].id, "smk37-elite-custom");
    assert_eq!(renamed.use_, "controls");
    ports.set_inputs(inputs.clone());

    let changes = ports.changes();
    let ignored = ports.ignore("IAC Bus 1", true).unwrap();
    assert!(port(&ignored, "IAC Bus 1").ignored);
    assert!(ports.changes() > changes);
    assert!(ports.applied().ignored.contains(&"IAC Bus 1".to_string()));
    ports.ignore("SMK-37 Elite -MCP", true).unwrap();
    let unignored = ports.ignore("SMK-37 Elite -MCP", false).unwrap();
    assert!(!port(&unignored, "SMK-37 Elite -MCP").ignored);

    std::fs::write(&old, r#"{"SMK-37 Elite -Master": []}"#).unwrap();
    let restarted = ControllerPorts::with_folders(&files, &data, &configuration).unwrap();
    restarted.set_inputs(inputs);
    let listed = restarted.list();
    assert_eq!(port(&listed, "SMK-37 Elite -Master").chosen, strings(&["smk37-elite-custom"]));
    assert!(port(&listed, "IAC Bus 1").ignored);
    assert!(!port(&listed, "SMK-37 Elite -MCP").ignored);
}

#[test]
fn refusals_and_hostile_inputs_are_errors_not_panics() {
    let root = TempDir::new("hostile");
    let data = root.path().join("data");
    let configuration = root.path().join("config");
    let ports = ControllerPorts::with_folders(&[], &data, &configuration).unwrap();
    assert!(ports.choose("", None).is_err());
    assert!(ports.choose(&"x".repeat(257), None).is_err());
    assert!(ports.ignore("", true).is_err());
    assert!(ControllerPorts::with_folders(&strings(&["kick"]), &data, &configuration).is_err());
    let bad = root.path().join("bad.json");
    std::fs::write(&bad, "{\"format\":\"oscairn.profile\",\"version\":2,\"id\":\"bad\",\"name\":\"Bad\",\"midi\":{\"ports\":[\"not an object\"]}}").unwrap();
    assert!(ControllerPorts::with_folders(&strings(&[bad.to_str().unwrap()]), &data, &configuration).is_err());
    ports.set_inputs(Vec::new());
    assert!(ports.list().is_empty());
    assert!(ports.applied().groups.is_empty());
}

#[test]
fn matching_is_case_insensitive_and_rounds_repeated_devices() {
    let root = TempDir::new("matching");
    let ports = ControllerPorts::with_folders(&[], root.path(), root.path()).unwrap();
    ports.set_inputs(strings(&["MODX M one", "modx m two", "MODX M three"]));
    let listed = ports.list();
    assert!(listed.iter().all(|port| port.name.to_ascii_lowercase().contains("modx m")));
    // The built-in MODX M has two same-named ports, indexed one and two; the third turns to one.
    assert_eq!(listed[0].use_, "controls");
    assert_eq!(listed[1].use_, "mackie");
    assert_eq!(listed[2].use_, "controls");
    assert_eq!(ports.surfaces()[0].port, 2);
}

#[test]
fn missing_home_disables_persistence_without_panicking() {
    let _lock = ENV_LOCK.lock().unwrap();
    const KEYS: &[&str] = &["OSCAIRN_DATA_HOME", "OSCAIRN_CONFIG_HOME", "HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "APPDATA", "USERPROFILE"];
    let _restore = EnvRestore(
        KEYS.iter()
            .map(|key| {
                let value = std::env::var_os(key);
                std::env::remove_var(key);
                (*key, value)
            })
            .collect(),
    );
    let ports = ControllerPorts::new(&[]).unwrap();
    assert!(ports.ignore("IAC Bus 1", true).is_err());
    assert_eq!(ports.changes(), 0);
}
