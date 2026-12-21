// SPDX-License-Identifier: AGPL-3.0-or-later
// Native controller paths retain the current directory's bytes and lexical components.

use oscairn_audio_host::channel_map::AudioConfiguration;
use std::ffi::OsStr;
#[cfg(target_os = "linux")]
use std::ffi::OsString;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStringExt;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
struct RestoreDir(PathBuf);

#[cfg(target_os = "linux")]
impl Drop for RestoreDir {
    fn drop(&mut self) {
        std::env::set_current_dir(&self.0).expect("restore the test working directory");
    }
}

fn os_bytes(value: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        value.as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        value.to_string_lossy().as_bytes().to_vec()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_current_directory_is_preserved() {
    let original = std::env::current_dir().expect("current directory");
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
    let mut name = format!("oscairn-native-{}-{unique}-", std::process::id()).into_bytes();
    name.push(0xff);
    let directory = std::env::temp_dir().join(OsString::from_vec(name));
    std::fs::create_dir(&directory).expect("create native-path test directory");
    let _restore = RestoreDir(original);
    std::env::set_current_dir(&directory).expect("enter native-path test directory");

    let mut config = AudioConfiguration::default();
    config.set_option("--controller", "./controller.json").expect("set controller");
    let expected = directory.join("./controller.json");
    assert_eq!(config.controllers, vec![expected.clone()]);
    let arguments = config.arguments().expect("render arguments");
    assert_eq!(os_bytes(arguments.last().expect("controller argument").as_os_str()), os_bytes(expected.as_os_str()));

    drop(_restore);
    std::fs::remove_dir(&directory).expect("remove native-path test directory");
}

#[cfg(not(target_os = "linux"))]
#[test]
fn controller_path_uses_native_absolute_join() {
    let current = std::env::current_dir().expect("current directory");
    let mut config = AudioConfiguration::default();
    config.set_option("--controller", "./controller.json").expect("set controller");
    let expected = current.join("./controller.json");
    assert_eq!(config.controllers, vec![expected.clone()]);
    let arguments = config.arguments().expect("render arguments");
    assert_eq!(os_bytes(arguments.last().expect("controller argument").as_os_str()), os_bytes(expected.as_os_str()));
}
