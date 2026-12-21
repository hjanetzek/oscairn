// SPDX-License-Identifier: AGPL-3.0-or-later
//! Profile::desktop from hosts/common/DesktopProfile.cpp.
//! The full Profile parser and loadProfile are separate from this utility slice.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Platform {
    pub os: String,
    pub cpu: String,
    pub runtime: String,
    pub board: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compute {
    pub cores: i32,
    pub memory: i32,
    pub capture_seconds: i32,
}

impl Default for Compute {
    fn default() -> Self {
        Self { cores: 0, memory: 0, capture_seconds: -1 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audio {
    pub inputs: i32,
    pub outputs: i32,
    pub block: i32,
    pub headphones: bool,
}

impl Default for Audio {
    fn default() -> Self {
        Self { inputs: 0, outputs: 2, block: 0, headphones: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Install {
    pub method: String,
    pub update: String,
    pub user_data: String,
    pub systems: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopProfile {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub compute: Compute,
    pub audio: Audio,
    pub reliability: String,
    pub install: Install,
    pub apps: Vec<String>,
    pub always_available: Vec<String>,
    pub on_screen_keyboard: bool,
    pub roland_next_boot: bool,
}

/// Construct the computer's desktop profile, as Profile::desktop does.
pub fn desktop_profile() -> DesktopProfile {
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let cpu = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { "arm64" } else { "x86_64" };
    DesktopProfile {
        id: "desktop".into(),
        name: "This computer".into(),
        platform: Platform { os: os.into(), cpu: cpu.into(), runtime: String::new(), board: String::new() },
        compute: Compute { cores: crate::os::cores(), memory: crate::os::memory_mib(), ..Compute::default() },
        audio: Audio::default(),
        reliability: "desktop".into(),
        install: Install { method: "desktop".into(), update: "none".into(), user_data: "separate".into(), systems: 1 },
        apps: ["oscairn.performance", "oscairn.library", "oscairn.setlist", "oscairn.recordings", "oscairn.settings"].into_iter().map(String::from).collect(),
        always_available: ["oscairn.performance", "oscairn.library"].into_iter().map(String::from).collect(),
        on_screen_keyboard: true,
        roland_next_boot: false,
    }
}
