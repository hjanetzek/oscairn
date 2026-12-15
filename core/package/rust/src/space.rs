// SPDX-License-Identifier: AGPL-3.0-or-later
//! The room free where a package is staged, as the installers read it (`std::filesystem::space`'s
//! `available`: the bytes this user may still write). None where it cannot be read, or not known here.
use std::path::Path;

/// The bytes free on the drive holding `path`, or None when they cannot be read. The staging folder itself
/// does not exist yet, so the caller passes the folder that holds it, as readPackage4 does.
#[cfg(unix)]
pub fn available(path: &Path) -> Option<u64> {
    let v = rustix::fs::statvfs(path).ok()?;
    Some(v.f_bavail.saturating_mul(v.f_frsize))
}

/// Windows: not read here; the C++ installer's free space check covers what it stages (package4.cpp).
#[cfg(not(unix))]
pub fn available(_path: &Path) -> Option<u64> {
    None
}
