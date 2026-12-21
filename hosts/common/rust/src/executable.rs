// SPDX-License-Identifier: AGPL-3.0-or-later
//! The running program's own file, from hosts/common/Executable.h.

use std::path::PathBuf;

/// Return the OS executable path, or an empty path if the OS cannot provide one.
/// `current_exe` uses the platform's executable-path syscall; unlike `argv[0]` it also works through `PATH`.
pub fn executable_file() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
