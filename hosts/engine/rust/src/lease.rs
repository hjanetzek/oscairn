// SPDX-License-Identifier: AGPL-3.0-or-later
//! The lifetime lock of an engine started by the desktop (hosts/process/EngineProcess.cpp's EngineLease). Under this lock
//! only, a refused connection permits removing a stale socket, never another file.

use oscairn_control::local_transport;
use std::fs::{File, Metadata, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Held until dropped, which closes the file and so lets the lock go.
pub struct EngineLease {
    _lock: File,
}

fn mine(info: &Metadata) -> bool {
    // SAFETY: a plain call.
    info.uid() == unsafe { libc::geteuid() } && info.mode() & 0o077 == 0
}

impl EngineLease {
    pub fn new(socket: &Path) -> Result<EngineLease, String> {
        let at = socket.display();
        let folder = socket.parent().filter(|p| p.is_absolute()).ok_or("Engine runtime directory must be absolute")?;
        let info = folder.symlink_metadata().map_err(|e| format!("engine runtime directory {}: {e}", folder.display()))?;
        if !info.is_dir() || !mine(&info) {
            return Err(format!("Engine runtime directory must be private and owned by this user: {}", folder.display()));
        }
        let mut name = socket.as_os_str().to_owned();
        name.push(".lock");
        let path = Path::new(&name);
        let mut lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false) // another engine's until it is locked
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK) // a FIFO in its place is refused below, not waited on
            .open(path)
            .map_err(|e| format!("open engine file {}: {e}", path.display()))?;
        let info = lock.metadata().map_err(|e| format!("stat engine file {}: {e}", path.display()))?;
        if !info.is_file() || !mine(&info) || info.nlink() != 1 {
            return Err(format!("Engine lock/log must be a private regular file: {}", path.display()));
        }
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(format!("Engine already running or starting: {at}")),
            Err(TryLockError::Error(e)) => return Err(format!("lock engine file: {e}")),
        }
        remove_stale(socket)?;
        lock.set_len(0).and_then(|()| writeln!(lock, "{}", std::process::id())).map_err(|e| format!("record engine pid: {e}"))?;
        Ok(EngineLease { _lock: lock })
    }
}

/// The socket an engine that ended left at `socket`, removed; anything else there refused.
fn remove_stale(socket: &Path) -> Result<(), String> {
    let at = socket.display();
    let look = |what: &str| match socket.symlink_metadata() {
        Ok(info) => Ok(Some(info)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{what} engine socket {at}: {e}")),
    };
    let Some(before) = look("check")? else { return Ok(()) };
    if !before.file_type().is_socket() {
        return Err(format!("Refusing to remove a non-socket endpoint: {at}"));
    }
    match local_transport::connect(socket) {
        Ok(_) => return Err(format!("A server already owns this endpoint: {at}")),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {}
        Err(e) => return Err(format!("connect to engine socket {at}: {e}")),
    }
    let Some(after) = look("recheck stale")? else { return Ok(()) };
    if (before.dev(), before.ino()) != (after.dev(), after.ino()) || !after.file_type().is_socket() {
        return Err(format!("Engine endpoint changed during startup: {at}"));
    }
    std::fs::remove_file(socket).map_err(|e| format!("remove stale engine socket {at}: {e}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;

    /// A private folder of the test's own, removed after it.
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("ol-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Folder(path)
        }
        fn socket(&self) -> PathBuf {
            self.0.join("e.sock")
        }
        fn refused(&self) -> String {
            EngineLease::new(&self.socket()).err().unwrap_or_default()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn one_engine_at_a_time_its_pid_in_the_lock() {
        let f = Folder::new("one");
        let lease = EngineLease::new(&f.socket()).unwrap();
        assert_eq!(std::fs::read_to_string(f.0.join("e.sock.lock")).unwrap(), format!("{}\n", std::process::id()));
        assert!(f.refused().starts_with("Engine already running or starting: "), "{}", f.refused());
        drop(lease);
        assert_eq!(f.refused(), "");
    }

    #[test]
    fn a_stale_socket_goes_and_nothing_else_does() {
        let f = Folder::new("stale");
        let listener = UnixListener::bind(f.socket()).unwrap();
        assert!(f.refused().starts_with("A server already owns this endpoint: "), "{}", f.refused());
        assert!(f.socket().exists());
        drop(listener);
        assert_eq!(f.refused(), "");
        assert!(!f.socket().exists());
        std::fs::write(f.socket(), "the user's").unwrap();
        assert!(f.refused().starts_with("Refusing to remove a non-socket endpoint: "), "{}", f.refused());
        assert_eq!(std::fs::read_to_string(f.socket()).unwrap(), "the user's");
    }

    #[test]
    fn the_folder_and_the_lock_must_be_private() {
        let relative = EngineLease::new(Path::new("run/e.sock")).err().unwrap_or_default();
        assert_eq!(relative, "Engine runtime directory must be absolute");
        let f = Folder::new("private");
        let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(&f.0, 0o750);
        assert!(f.refused().starts_with("Engine runtime directory must be private"), "{}", f.refused());
        mode(&f.0, 0o700);
        let lock = f.0.join("e.sock.lock");
        std::fs::write(&lock, "").unwrap();
        mode(&lock, 0o644);
        assert!(f.refused().starts_with("Engine lock/log must be a private regular file: "), "{}", f.refused());
        mode(&lock, 0o600);
        std::fs::hard_link(&lock, f.0.join("other")).unwrap();
        assert!(f.refused().starts_with("Engine lock/log must be a private regular file: "), "{}", f.refused());
        std::fs::remove_file(&lock).unwrap();
        symlink(f.0.join("other"), &lock).unwrap();
        assert!(f.refused().starts_with("open engine file "), "{}", f.refused());
    }
}
