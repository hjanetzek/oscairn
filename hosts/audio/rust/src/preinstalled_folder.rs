// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/PreinstalledFolder.h`: the release's preinstalled package folder.

use std::path::{Path, PathBuf};

/// `preinstalledFolder`: use `Resources/Preinstalled` beside the application's `Contents`
/// folder when it is a directory, otherwise `Preinstalled` beside the executable.
///
/// The source checks the shipped folder with a non-throwing `std::error_code` overload;
/// Rust's `Path::is_dir` has the same fallback behavior for missing and inaccessible paths.
pub fn preinstalled_folder(executable: &Path) -> PathBuf {
    let here = parent(executable);
    let shipped = parent(here).join("Resources").join("Preinstalled");
    if shipped.is_dir() {
        shipped
    } else {
        here.join("Preinstalled")
    }
}

/// `std::filesystem::path::parent_path` also returns the root for a root path; Rust's
/// `Path::parent` returns `None` there. Empty and relative single-component paths have an
/// empty parent in both implementations.
fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or_else(|| if path.has_root() { path } else { Path::new("") })
}
