// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/PreinstalledFolder.h`: the release's preinstalled package folder.

use std::path::{Path, PathBuf};

/// `preinstalledFolder`: use `Resources/Preinstalled` beside the application's `Contents`
/// folder when it is a directory, otherwise `Preinstalled` beside the executable.
///
/// The source checks the shipped folder with a non-throwing `std::error_code` overload;
/// Rust's `Path::is_dir` has the same fallback behavior for missing and inaccessible paths.
pub fn preinstalled_folder(executable: &Path) -> PathBuf {
    let here = executable.parent().unwrap_or_else(|| Path::new(""));
    let shipped = here.parent().unwrap_or_else(|| Path::new("")).join("Resources").join("Preinstalled");
    if shipped.is_dir() {
        shipped
    } else {
        here.join("Preinstalled")
    }
}
