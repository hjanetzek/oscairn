// SPDX-License-Identifier: AGPL-3.0-or-later
//! `core/plugin-host/src/StateFiles.h` in Rust: the private temporary directory, the publishable
//! state bundle, and the state file read/write/materialize helpers, with the C++'s error texts.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// `state_files::TemporaryDirectory`: a canonical folder created under `parent`, removed on drop.
pub struct TemporaryDirectory {
    pub path: PathBuf,
}

impl TemporaryDirectory {
    /// `TemporaryDirectory(parent)`: a new `.oscairn-state-XXXXXX` folder under `parent`.
    pub fn new(parent: &Path) -> Result<Self, String> {
        for _ in 0..100 {
            let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
            let count = COUNTER.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id() as u64;
            let name = format!(".oscairn-state-{:06x}", (seed ^ pid.wrapping_mul(0x9e3779b97f4a7c15) ^ count.wrapping_mul(0x9e3779b9)) & 0xffffff);
            let candidate = parent.join(name);
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    let path = fs::canonicalize(&candidate).map_err(|_| "Cannot create state working directory".to_string())?;
                    return Ok(TemporaryDirectory { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
        Err("Cannot create state working directory".to_string())
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// `fs::absolute(path).lexically_normal()`: the C++ `std::filesystem::absolute` resolves against
/// the current directory without touching the filesystem, then normalizes `.` and `..`.
pub fn absolute_lexically_normal(path: &Path) -> PathBuf {
    let base = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for component in base.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `state_files::Bundle`: a destination that must not exist yet, staged in a temporary directory
/// beside it and renamed into place by `publish`.
pub struct Bundle {
    destination: PathBuf,
    pub temporary: TemporaryDirectory,
}

impl Bundle {
    pub fn new(path: &str) -> Result<Self, String> {
        if path.is_empty() || path.contains('\0') {
            return Err("Invalid state directory".to_string());
        }
        let result = absolute_lexically_normal(Path::new(path));
        if fs::symlink_metadata(&result).is_ok() {
            return Err(format!("State destination already exists: {}", result.display()));
        }
        if let Some(parent) = result.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Cannot create state working directory: {e}"))?;
        }
        let parent = result.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        let temporary = TemporaryDirectory::new(&parent)?;
        Ok(Bundle { destination: result, temporary })
    }

    pub fn publish(&mut self) -> Result<(), String> {
        if fs::symlink_metadata(&self.destination).is_ok() {
            return Err("State destination already exists".to_string());
        }
        fs::rename(&self.temporary.path, &self.destination).map_err(|e| format!("Cannot publish state directory: {e}"))?;
        self.temporary.path = PathBuf::new();
        Ok(())
    }
}

/// `state_files::write`.
pub fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut file = fs::File::create(path).map_err(|_| format!("Cannot write state file: {}", path.display()))?;
    file.write_all(data).map_err(|_| format!("Cannot write state file: {}", path.display()))?;
    file.flush().map_err(|_| format!("Cannot write state file: {}", path.display()))?;
    Ok(())
}

/// `state_files::read`: refuses a file over `limit` bytes.
pub fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(|e| format!("Cannot read state file: {}: {e}", path.display()))?.len();
    if size > limit {
        return Err("State file exceeds size limit".to_string());
    }
    fs::read(path).map_err(|_| format!("Cannot read state file: {}", path.display()))
}

/// `state_files::materialize`: copies every symlink in `directory` into a regular file beside it.
pub fn materialize(directory: &Path) -> Result<(), String> {
    let mut links = Vec::new();
    collect_symlinks(directory, &mut links)?;
    for link in links {
        let source = fs::canonicalize(&link).map_err(|e| format!("State asset must be a regular file: {e}"))?;
        if !fs::metadata(&source).map(|m| m.is_file()).unwrap_or(false) {
            return Err(format!("State asset must be a regular file: {}", source.display()));
        }
        let copy = PathBuf::from(format!("{}.oscairn-copy", link.display()));
        fs::copy(&source, &copy).map_err(|e| format!("Cannot copy state asset: {e}"))?;
        fs::remove_file(&link).map_err(|e| format!("Cannot remove state asset link: {e}"))?;
        fs::rename(&copy, &link).map_err(|e| format!("Cannot rename state asset: {e}"))?;
    }
    Ok(())
}

fn collect_symlinks(directory: &Path, links: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(directory).map_err(|e| format!("Cannot read state directory: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Cannot read state directory: {e}"))?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|e| format!("Cannot read state directory: {e}"))?;
        if metadata.file_type().is_symlink() {
            links.push(path);
        } else if metadata.is_dir() {
            collect_symlinks(&path, links)?;
        }
    }
    Ok(())
}
