// SPDX-License-Identifier: AGPL-3.0-or-later

use super::*;
use std::ffi::OsString;
use std::sync::Mutex;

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

fn remove_env(keys: &[&'static str]) -> EnvRestore {
    EnvRestore(
        keys.iter()
            .map(|key| {
                let value = std::env::var_os(key);
                std::env::remove_var(key);
                (*key, value)
            })
            .collect(),
    )
}

#[test]
fn windows_configuration_folder_uses_empty_path_without_appdata() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _restore = remove_env(&["APPDATA"]);
    assert_eq!(windows_configuration_folder().unwrap(), PathBuf::new());
    std::env::set_var("APPDATA", "");
    assert_eq!(windows_configuration_folder().unwrap(), PathBuf::new());
    std::env::set_var("APPDATA", "roaming");
    assert_eq!(windows_configuration_folder().unwrap(), PathBuf::from("roaming").join("Oscairn"));
}
