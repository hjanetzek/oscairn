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
fn configuration_folder_uses_passwd_home_without_home() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _restore = remove_env(&["OSCAIRN_CONFIG_HOME", "HOME", "XDG_CONFIG_HOME"]);
    #[allow(deprecated)]
    let passwd_home = std::env::home_dir().expect("the test user has a passwd home");
    let expected = if cfg!(target_os = "macos") {
        passwd_home.join("Library/Application Support/Oscairn")
    } else {
        passwd_home.join(".config/Oscairn")
    };
    assert_eq!(configuration_folder().unwrap(), expected);
    std::env::set_var("HOME", "");
    assert_eq!(configuration_folder().unwrap(), expected);
}
