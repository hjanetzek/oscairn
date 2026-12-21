// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the local transport needs from the system beyond std, each behind a safe function: poll() over sockets, the
//! endpoint's privacy (POSIX: owner and mode; Windows: owner and DACL), its identity and its removal; on POSIX this user's
//! ID and no SIGPIPE from a socket, on Windows a connection's peer process. The one module of the crate allowed unsafe
//! code (the crate denies it): std has no poll, no geteuid and no ACLs, and Windows' AF_UNIX sockets come from
//! uds_windows, whose descriptors these calls take.
#![allow(unsafe_code)] // C pointers and strings across the seam

/// A copied oscairn.assets table, sent with a version job. The host-owned context outlives the
/// Session, and the table is read-only while that job's workers use it (Graph does the same).
#[derive(Clone, Copy)]
pub struct Assets(pub Option<oscairn_clap_host::oscairn_clap_assets>);
// SAFETY: the copied table and its host-owned context outlive the job; no field is mutated after
// publication. The item-list context is separately kept alive by Session::item_listing.
unsafe impl Send for Assets {}
unsafe impl Sync for Assets {}

/// An endpoint's identity on its file system, so cleanup removes only the endpoint it made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub device: u64,
    pub file: u64,
}

/// One socket for `poll`, laid out as the system's pollfd (WSAPOLLFD on Windows).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PollFd {
    pub fd: Raw,
    pub events: i16,
    pub revents: i16,
}

impl PollFd {
    pub fn new(fd: Raw, events: i16) -> Self {
        PollFd { fd, events, revents: 0 }
    }
}

/// The longest endpoint path, its terminating NUL left out: sun_path's size less one.
pub const MAX_PATH_BYTES: usize = if cfg!(any(target_os = "macos", target_os = "ios", target_os = "freebsd")) { 103 } else { 107 };

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
mod unix {
    use super::{Identity, PollFd};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::path::Path;

    pub use std::os::unix::net::{UnixListener, UnixStream};
    pub type Raw = std::os::fd::RawFd;
    pub const POLLIN: i16 = libc::POLLIN;
    pub const POLLOUT: i16 = libc::POLLOUT;
    pub const POLLERR: i16 = libc::POLLERR;
    pub const POLLHUP: i16 = libc::POLLHUP;
    pub const POLLNVAL: i16 = libc::POLLNVAL;
    const _: () = assert!(std::mem::size_of::<PollFd>() == std::mem::size_of::<libc::pollfd>());

    pub fn raw(socket: &impl std::os::fd::AsRawFd) -> Raw {
        socket.as_raw_fd()
    }

    pub fn poll(fds: &mut [PollFd], timeout_ms: i32) -> io::Result<usize> {
        // SAFETY: PollFd is laid out as pollfd (checked above) and the slice holds fds.len() of them.
        let n = unsafe { libc::poll(fds.as_mut_ptr().cast(), fds.len() as libc::nfds_t, timeout_ms) };
        usize::try_from(n).map_err(|_| io::Error::last_os_error())
    }

    fn euid() -> u32 {
        // SAFETY: geteuid has no preconditions and cannot fail.
        unsafe { libc::geteuid() }
    }

    /// Owned by this user and private to it: a folder of mode 0700 (or tighter), not a link.
    pub fn private_folder(path: &Path) -> io::Result<bool> {
        let meta = std::fs::symlink_metadata(path)?;
        Ok(meta.is_dir() && meta.uid() == euid() && meta.mode() & 0o077 == 0)
    }

    /// A folder private to this user (0700, past the umask). One already there is an error.
    pub fn make_private_folder(path: &Path) -> io::Result<()> {
        std::fs::DirBuilder::new().mode(0o700).create(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }

    /// The endpoint just bound made private to this user (0600), and its identity.
    pub fn protect_endpoint(path: &Path) -> io::Result<Identity> {
        let meta = std::fs::symlink_metadata(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Identity { device: meta.dev(), file: meta.ino() })
    }

    /// Removes the endpoint at `path` if it is still the socket `identity` names.
    pub fn remove_endpoint(path: &Path, identity: &Identity) {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            if meta.file_type().is_socket() && meta.dev() == identity.device && meta.ino() == identity.file {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// No SIGPIPE from writing to this socket once its peer is gone: macOS's SO_NOSIGPIPE (Linux's send passes MSG_NOSIGNAL).
    pub fn no_sigpipe(socket: &UnixStream) -> io::Result<()> {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            let (fd, yes, mut on, mut size) = (raw(socket), 1 as libc::c_int, 0 as libc::c_int, std::mem::size_of::<libc::c_int>() as libc::socklen_t);
            let length = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
            // SAFETY: fd is an open socket; the option values are c_ints of the lengths given.
            let set = unsafe { libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_NOSIGPIPE, (&yes as *const libc::c_int).cast(), length) };
            // A socket whose client closed before it was accepted refuses it again (EINVAL): what counts is that it is on.
            // SAFETY: as above; `on` and `size` are valid for writing.
            if set < 0
                && (unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_NOSIGPIPE, (&mut on as *mut libc::c_int).cast(), &mut size) } < 0 || on == 0)
            {
                return Err(io::Error::last_os_error());
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = socket;
        Ok(())
    }

    /// send(), with no SIGPIPE on Linux.
    pub fn send(socket: &UnixStream, bytes: &[u8]) -> io::Result<usize> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let flags = libc::MSG_NOSIGNAL;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let flags = 0;
        // SAFETY: the socket is open and the buffer valid for its length.
        let n = unsafe { libc::send(raw(socket), bytes.as_ptr().cast(), bytes.len(), flags) };
        usize::try_from(n).map_err(|_| io::Error::last_os_error())
    }

    fn close_on_exec(fd: Raw) {
        // SAFETY: fd is an open descriptor just received via SCM_RIGHTS.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags >= 0 {
            // SAFETY: setting FD_CLOEXEC on an open descriptor.
            unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
        }
    }

    /// Sends one byte accompanied by a single file descriptor via `SCM_RIGHTS` (local_transport.cpp's `sendDescriptor`).
    pub fn send_fd(socket: &UnixStream, byte: u8, passed: Raw) -> io::Result<usize> {
        use std::mem::{size_of, zeroed};
        #[repr(C)]
        union Control {
            // SAFETY: CMSG_SPACE(size_of::<Raw>()) is at most 64 bytes on all supported Unix targets.
            buf: [u8; 64],
            _align: libc::cmsghdr,
        }
        // SAFETY: CMSG_SPACE is a pure alignment calculation.
        let space = unsafe { libc::CMSG_SPACE(size_of::<Raw>() as u32) } as usize;
        if space > 64 {
            return Err(io::Error::other("SCM_RIGHTS control buffer too small"));
        }
        let mut data = byte;
        let mut io = libc::iovec { iov_base: (&mut data as *mut u8).cast(), iov_len: 1 };
        // SAFETY: zero-initialized control buffer and msghdr are valid; all active fields are set below.
        let mut control: Control = unsafe { zeroed() };
        // SAFETY: msghdr is a plain C struct; zeroing handles platform-specific padding.
        let mut msg: libc::msghdr = unsafe { zeroed() };
        msg.msg_iov = &mut io;
        msg.msg_iovlen = 1;
        // SAFETY: reading the byte-array view of a zero-initialized union.
        msg.msg_control = unsafe { control.buf.as_mut_ptr() }.cast();
        msg.msg_controllen = space as _;
        // SAFETY: msg_control points to `space` bytes aligned for cmsghdr.
        let header = unsafe { libc::CMSG_FIRSTHDR(&msg) };
        if header.is_null() {
            return Err(io::Error::other("SCM_RIGHTS header missing"));
        }
        // SAFETY: header points inside `control.buf` with room for `Raw`.
        unsafe {
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            (*header).cmsg_len = libc::CMSG_LEN(size_of::<Raw>() as u32) as _;
            std::ptr::copy_nonoverlapping((&passed as *const Raw).cast::<u8>(), libc::CMSG_DATA(header), size_of::<Raw>());
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let flags = libc::MSG_NOSIGNAL;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let flags = 0;
        // SAFETY: `socket` is open and `msg` points to valid stack buffers for the call's duration.
        let n = unsafe { libc::sendmsg(raw(socket), &msg, flags) };
        usize::try_from(n).map_err(|_| io::Error::last_os_error())
    }

    /// Reads bytes and any accompanying `SCM_RIGHTS` descriptors (local_transport.cpp's `Stream::read`).
    /// Sets `FD_CLOEXEC` on every received descriptor; keeps up to 8 when `take` is true, and closes the rest.
    pub fn recv_with_fds(socket: &UnixStream, buf: &mut [u8], received: &mut std::collections::VecDeque<UnixStream>, take: bool) -> io::Result<usize> {
        use std::mem::{size_of, zeroed};
        use std::os::fd::FromRawFd;
        #[repr(C)]
        union Control {
            buf: [u8; 128],
            _align: libc::cmsghdr,
        }
        // SAFETY: CMSG_SPACE is a pure alignment calculation.
        let space = (unsafe { libc::CMSG_SPACE((4 * size_of::<Raw>()) as u32) } as usize).min(128);
        let mut io = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
        // SAFETY: zero-initialized control buffer and msghdr.
        let mut control: Control = unsafe { zeroed() };
        // SAFETY: zero-initialized msghdr.
        let mut msg: libc::msghdr = unsafe { zeroed() };
        msg.msg_iov = &mut io;
        msg.msg_iovlen = 1;
        // SAFETY: byte-array view of zero-initialized union.
        msg.msg_control = unsafe { control.buf.as_mut_ptr() }.cast();
        msg.msg_controllen = space as _;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let flags = libc::MSG_CMSG_CLOEXEC;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let flags = 0;
        // SAFETY: `socket` is open and `msg` points to valid writable buffers.
        let n = unsafe { libc::recvmsg(raw(socket), &mut msg, flags) };
        let count = usize::try_from(n).map_err(|_| io::Error::last_os_error())?;
        #[allow(clippy::useless_conversion)]
        let control_len = usize::try_from(msg.msg_controllen).unwrap_or(0);
        if control_len > 0 {
            // SAFETY: recvmsg populated `msg_controllen` bytes in `msg_control`.
            let base_len = unsafe { libc::CMSG_LEN(0) } as usize;
            // SAFETY: `msg` holds valid control messages returned by the kernel.
            let mut header = unsafe { libc::CMSG_FIRSTHDR(&msg) };
            while !header.is_null() {
                // SAFETY: `header` was returned by CMSG_FIRSTHDR / CMSG_NXTHDR for `msg`.
                let (level, kind, len, data) = unsafe { ((*header).cmsg_level, (*header).cmsg_type, (*header).cmsg_len as usize, libc::CMSG_DATA(header)) };
                if level == libc::SOL_SOCKET && kind == libc::SCM_RIGHTS && len >= base_len {
                    let fds = (len - base_len) / size_of::<Raw>();
                    for i in 0..fds {
                        // SAFETY: `data` has at least `fds` `Raw` descriptors.
                        let fd = unsafe { std::ptr::read_unaligned(data.add(i * size_of::<Raw>()).cast::<Raw>()) };
                        close_on_exec(fd);
                        // SAFETY: `fd` is a newly received, uniquely owned file descriptor from SCM_RIGHTS.
                        let owned = unsafe { UnixStream::from_raw_fd(fd) };
                        if take && received.len() < 8 {
                            received.push_back(owned);
                        }
                    }
                }
                // SAFETY: advancing to the next control message within `msg`.
                header = unsafe { libc::CMSG_NXTHDR(&msg, header) };
            }
        }
        Ok(count)
    }

    /// kill(pid, 0) failing with ESRCH: no process has that ID (removeStaleStaging's check).
    /// Ends the process at once, as C's _Exit: no atexit handlers, no static destructors.
    pub fn exit_now(code: i32) -> ! {
        // SAFETY: _exit takes any status and does not return.
        unsafe { libc::_exit(code) }
    }

    pub fn process_gone(pid: u32) -> bool {
        let Ok(pid) = libc::pid_t::try_from(pid) else { return true };
        // SAFETY: signal 0 only checks the process is there.
        unsafe { libc::kill(pid, 0) != 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) }
    }

    /// plugin_host.cpp's residentBytes(pid): its resident memory (macOS: the task's resident size; Linux: statm's
    /// resident pages), 0 when it cannot be read.
    pub fn resident_bytes(pid: u32) -> u64 {
        #[cfg(target_os = "macos")]
        {
            const PROC_PIDTASKINFO: libc::c_int = 4;
            extern "C" {
                fn proc_pidinfo(pid: libc::c_int, flavor: libc::c_int, arg: u64, buffer: *mut libc::c_void, size: libc::c_int) -> libc::c_int;
            }
            let mut info = [0u64; 12]; // proc_taskinfo: pti_virtual_size, pti_resident_size, ... (96 bytes)
            let size = std::mem::size_of_val(&info) as libc::c_int;
            // SAFETY: a buffer of proc_taskinfo's size for PROC_PIDTASKINFO.
            if unsafe { proc_pidinfo(pid as libc::c_int, PROC_PIDTASKINFO, 0, info.as_mut_ptr().cast(), size) } != size {
                return 0;
            }
            info[1]
        }
        #[cfg(not(target_os = "macos"))]
        {
            let statm = std::fs::read_to_string(format!("/proc/{pid}/statm")).unwrap_or_default();
            let resident: u64 = statm.split_whitespace().nth(1).and_then(|r| r.parse().ok()).unwrap_or(0);
            // SAFETY: sysconf has no preconditions.
            resident * u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(0)
        }
    }

    /// Available bytes (for an unprivileged caller) and total capacity of the filesystem holding `path`
    /// (`std::filesystem::space`).
    pub fn disk_space(path: &std::path::Path) -> std::io::Result<(u64, u64)> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let raw = CString::new(path.as_os_str().as_bytes()).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path contains NUL"))?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `raw` is a valid NUL-terminated path and `stat` is a writable `statvfs` struct.
        if unsafe { libc::statvfs(raw.as_ptr(), &mut stat) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        #[allow(clippy::useless_conversion)] // `fsblkcnt_t` / `f_frsize` width varies between macOS (u32/u64) and Linux (u64/u64)
        let (unit, avail, blocks) =
            (u64::from(if stat.f_frsize != 0 { stat.f_frsize } else { stat.f_bsize }), u64::from(stat.f_bavail), u64::from(stat.f_blocks));
        Ok((avail.saturating_mul(unit), blocks.saturating_mul(unit)))
    }

    /// Plain-file flag, hard link count, and byte size for `path`, without following symlinks (`lstat`).
    pub fn hard_link_count(path: &Path) -> io::Result<(bool, u64, u64)> {
        let meta = std::fs::symlink_metadata(path)?;
        Ok((meta.is_file(), meta.nlink(), meta.len()))
    }

    /// Current local time formatted as `YYYY-MM-DD HH-MM-SS` (RFC 0020 take folder stamp).
    pub fn local_timestamp() -> String {
        // SAFETY: `libc::time` accepts null and returns the current Unix timestamp.
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        // SAFETY: `libc::tm` is a plain-data struct.
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: `now` and `local` are valid pointers; `localtime_r` is thread-safe.
        if unsafe { libc::localtime_r(&now, &mut local) }.is_null() {
            return "1970-01-01 00-00-00".to_owned();
        }
        format!(
            "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
            local.tm_year + 1900,
            local.tm_mon + 1,
            local.tm_mday,
            local.tm_hour,
            local.tm_min,
            local.tm_sec
        )
    }
}

#[cfg(windows)]
mod windows {
    use super::{Identity, PollFd};
    use std::ffi::c_void;
    use std::io;
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Networking::WinSock::{WSAIoctl, WSAPoll, SOCKET, WSAPOLLFD};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, EqualSid, GetAce, GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER,
        ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, CreateFileW, FileAttributeTagInfo, FileDispositionInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_TAG_INFO, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL, WRITE_DAC,
    };
    use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE, IO_REPARSE_TAG_AF_UNIX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    pub use uds_windows::{UnixListener, UnixStream};
    pub type Raw = SOCKET;
    pub const POLLIN: i16 = windows_sys::Win32::Networking::WinSock::POLLIN;
    pub const POLLOUT: i16 = windows_sys::Win32::Networking::WinSock::POLLOUT;
    pub const POLLERR: i16 = windows_sys::Win32::Networking::WinSock::POLLERR;
    pub const POLLHUP: i16 = windows_sys::Win32::Networking::WinSock::POLLHUP;
    pub const POLLNVAL: i16 = windows_sys::Win32::Networking::WinSock::POLLNVAL;
    const _: () = assert!(std::mem::size_of::<PollFd>() == std::mem::size_of::<WSAPOLLFD>());
    // The peer's process ID of an AF_UNIX connection: _WSAIOR(IOC_VENDOR, 256), from afunix.h.
    const SIO_AF_UNIX_GETPEERPID: u32 = 0x5800_0100;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    pub fn raw(socket: &impl std::os::windows::io::AsRawSocket) -> Raw {
        socket.as_raw_socket() as Raw
    }

    pub fn poll(fds: &mut [PollFd], timeout_ms: i32) -> io::Result<usize> {
        // WSAPoll refuses an empty set at once rather than waiting.
        if fds.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0)));
            return Ok(0);
        }
        // SAFETY: PollFd is laid out as WSAPOLLFD (checked above) and the slice holds fds.len() of them.
        let n = unsafe { WSAPoll(fds.as_mut_ptr().cast(), fds.len() as u32, timeout_ms) };
        usize::try_from(n).map_err(|_| io::Error::last_os_error())
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// Frees what LocalAlloc gave when it goes.
    struct Local(*mut c_void);
    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the pointer came from a call that allocates with LocalAlloc, and is freed once.
                unsafe { LocalFree(self.0) };
            }
        }
    }
    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                // SAFETY: an open handle of ours, closed once.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// `f` given this process's user's SID.
    fn with_user<T>(f: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the current process's pseudo-handle, and a place for the token.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Handle(token);
        let mut buffer = [0u64; 128]; // 1 KiB, aligned for TOKEN_USER; a SID is at most 68 bytes
        let mut size = 0u32;
        // SAFETY: the buffer is writable for the length given.
        if unsafe { GetTokenInformation(token.0, TokenUser, buffer.as_mut_ptr().cast(), std::mem::size_of_val(&buffer) as u32, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: GetTokenInformation wrote a TOKEN_USER at the buffer's start, which outlives this use of its SID.
        let user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
        f(user.User.Sid)
    }

    /// This user's SID in SDDL's string form (S-1-5-21-...).
    fn user_sddl() -> io::Result<String> {
        with_user(|sid| {
            let mut text: *mut u16 = std::ptr::null_mut();
            // SAFETY: a valid SID; the string is allocated for us and freed by Local.
            if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let _free = Local(text.cast());
            // SAFETY: a NUL-terminated string from ConvertSidToStringSidW.
            let length = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
            // SAFETY: `length` u16s are readable there.
            Ok(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) }))
        })
    }

    /// A security descriptor from SDDL text, freed when it goes.
    fn descriptor(sddl: &str) -> io::Result<Local> {
        let text: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: NUL-terminated text, and a place for the descriptor.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Local(sd))
    }

    /// Owned by this user, and nobody but it and SYSTEM allowed anything (inherit-only entries too: they reach the endpoint).
    fn private_to_user(path: &Path) -> bool {
        let (mut owner, mut dacl, mut sd): (PSID, *mut ACL, PSECURITY_DESCRIPTOR) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        let name = wide(path);
        // SAFETY: a NUL-terminated path and places for what it returns; the descriptor is freed by Local.
        let status = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        let _free = Local(sd);
        if status != ERROR_SUCCESS || owner.is_null() || dacl.is_null() {
            return false; // no DACL: everyone has every right
        }
        let mut system = [0u64; 9]; // SECURITY_MAX_SID_SIZE (68 bytes), aligned
        let mut size = std::mem::size_of_val(&system) as u32;
        // SAFETY: the buffer is writable for the size given.
        if unsafe { CreateWellKnownSid(WinLocalSystemSid, std::ptr::null_mut(), system.as_mut_ptr().cast(), &mut size) } == 0 {
            return false;
        }
        with_user(|user| {
            // SAFETY: owner and user are valid SIDs.
            if unsafe { EqualSid(owner, user) } == 0 {
                return Ok(false);
            }
            // SAFETY: dacl points into the descriptor, alive until _free goes.
            let count = unsafe { (*dacl).AceCount };
            for i in 0..u32::from(count) {
                let mut entry: *mut c_void = std::ptr::null_mut();
                // SAFETY: i is below the ACL's count.
                if unsafe { GetAce(dacl, i, &mut entry) } == 0 {
                    return Ok(false);
                }
                // SAFETY: every ACE starts with its header.
                let kind = u32::from(unsafe { (*(entry as *const ACE_HEADER)).AceType });
                if kind == ACCESS_DENIED_ACE_TYPE {
                    continue;
                }
                if kind != ACCESS_ALLOWED_ACE_TYPE {
                    return Ok(false); // object, callback and the rest: not ours to judge
                }
                // SAFETY: an allowed ACE's SID starts at its SidStart.
                let who: PSID = unsafe { std::ptr::addr_of_mut!((*(entry as *mut ACCESS_ALLOWED_ACE)).SidStart) }.cast();
                // SAFETY: valid SIDs.
                if unsafe { EqualSid(who, user) } == 0 && unsafe { EqualSid(who, system.as_mut_ptr().cast()) } == 0 {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .unwrap_or(false)
    }

    /// A folder, not a reparse point, owned by this user, whose DACL allows only it and SYSTEM.
    pub fn private_folder(path: &Path) -> io::Result<bool> {
        let attributes = std::fs::symlink_metadata(path)?.file_attributes();
        Ok(attributes & FILE_ATTRIBUTE_DIRECTORY != 0 && attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 && private_to_user(path))
    }

    /// A folder this user owns (named owner: in an elevated session the default would be Administrators), that only the
    /// user and SYSTEM may use, and that passes the same on to what is made in it.
    pub fn make_private_folder(path: &Path) -> io::Result<()> {
        let user = user_sddl()?;
        let sd = descriptor(&format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)"))?;
        let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
        // SAFETY: a NUL-terminated path, and attributes whose descriptor lives until the call returns.
        if unsafe { CreateDirectoryW(wide(path).as_ptr(), &attributes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The endpoint itself, not what its reparse point would lead to.
    fn open_endpoint(path: &Path, access: u32) -> Handle {
        // SAFETY: a NUL-terminated path; the handle is closed by Handle.
        Handle(unsafe {
            CreateFileW(
                wide(path).as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        })
    }

    fn identity_of(file: &Handle) -> io::Result<Identity> {
        // SAFETY: BY_HANDLE_FILE_INFORMATION is plain data; an open handle and a place for its information.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        if unsafe { GetFileInformationByHandle(file.0, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Identity { device: u64::from(info.dwVolumeSerialNumber), file: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow) })
    }

    /// As chmod 0600: the endpoint just bound gets a DACL of its own, the user and SYSTEM only, whatever its folder would
    /// pass on; and its identity.
    pub fn protect_endpoint(path: &Path) -> io::Result<Identity> {
        let endpoint = open_endpoint(path, READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES);
        if endpoint.0 == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let identity = identity_of(&endpoint)?;
        let sd = descriptor(&format!("D:P(A;;FA;;;{})(A;;FA;;;SY)", user_sddl()?))?;
        let (mut present, mut defaulted, mut dacl) = (0, 0, std::ptr::null_mut());
        // SAFETY: a descriptor from SDDL and places for its DACL, which lives as long as `sd`.
        if unsafe { GetSecurityDescriptorDacl(sd.0, &mut present, &mut dacl, &mut defaulted) } == 0 || present == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: an open handle with WRITE_DAC and a valid DACL.
        let status = unsafe {
            SetSecurityInfo(
                endpoint.0,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(identity)
    }

    /// Removes the endpoint at `path` if it is still the one `identity` names, checked and deleted through one handle:
    /// nothing put in its place meanwhile is removed.
    pub fn remove_endpoint(path: &Path, identity: &Identity) {
        let endpoint = open_endpoint(path, DELETE | FILE_READ_ATTRIBUTES);
        if endpoint.0 == INVALID_HANDLE_VALUE {
            return;
        }
        let mut tag = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
        // SAFETY: an open handle and a place of the size given.
        let tagged = unsafe {
            GetFileInformationByHandleEx(
                endpoint.0,
                FileAttributeTagInfo,
                (&mut tag as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
                std::mem::size_of_val(&tag) as u32,
            )
        };
        if tagged == 0 || tag.ReparseTag != IO_REPARSE_TAG_AF_UNIX || identity_of(&endpoint).ok() != Some(*identity) {
            return;
        }
        let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: an open handle with DELETE, and the information of the size given.
        unsafe {
            SetFileInformationByHandle(endpoint.0, FileDispositionInfo, (&gone as *const FILE_DISPOSITION_INFO).cast(), std::mem::size_of_val(&gone) as u32)
        };
    }

    /// Nothing to do: Windows has no SIGPIPE.
    pub fn no_sigpipe(_socket: &UnixStream) -> io::Result<()> {
        Ok(())
    }

    pub fn send(socket: &UnixStream, bytes: &[u8]) -> io::Result<usize> {
        let mut socket = socket;
        socket.write(bytes)
    }

    /// The process at the other end of an AF_UNIX connection.
    pub fn peer_pid(socket: &UnixStream) -> io::Result<u32> {
        let (mut pid, mut bytes) = (0u32, 0u32);
        // SAFETY: an open socket, and an output buffer of the size given.
        let status = unsafe {
            WSAIoctl(raw(socket), SIO_AF_UNIX_GETPEERPID, std::ptr::null(), 0, (&mut pid as *mut u32).cast(), 4, &mut bytes, std::ptr::null_mut(), None)
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }

    /// signing.cpp's check of a key file (local::privateFile): owned by this user, only it and SYSTEM allowed.
    pub fn private_file(path: &Path) -> bool {
        private_to_user(path)
    }

    /// local_transport.cpp's writePrivateFile: a new file whose DACL allows only this user and SYSTEM, `bytes` in it and
    /// flushed. None when it cannot be made (it may exist), else whether everything was written.
    pub fn write_private_file(path: &Path, bytes: &[u8]) -> Option<bool> {
        use windows_sys::Win32::Foundation::GENERIC_WRITE;
        use windows_sys::Win32::Storage::FileSystem::{FlushFileBuffers, WriteFile, CREATE_NEW, FILE_ATTRIBUTE_NORMAL};
        let user = user_sddl().ok()?;
        let sd = descriptor(&format!("O:{user}D:P(A;;FA;;;{user})(A;;FA;;;SY)")).ok()?;
        let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
        // SAFETY: a NUL-terminated path, and attributes whose descriptor lives until the call returns; the handle is closed by Handle.
        let file = Handle(unsafe { CreateFileW(wide(path).as_ptr(), GENERIC_WRITE, 0, &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut()) });
        if file.0 == INVALID_HANDLE_VALUE {
            return None;
        }
        let length = u32::try_from(bytes.len()).ok()?;
        let mut written = 0u32;
        // SAFETY: an open handle, and `length` readable bytes.
        let wrote = unsafe { WriteFile(file.0, bytes.as_ptr(), length, &mut written, std::ptr::null_mut()) } != 0 && written == length;
        // SAFETY: an open handle.
        Some(wrote && unsafe { FlushFileBuffers(file.0) } != 0)
    }

    /// posix_win32.h's kill(pid, 0) failing with ESRCH: no process has that ID, or it has ended.
    /// Ends the process at once, as the C runtime's _Exit does on Windows.
    pub fn exit_now(code: i32) -> ! {
        // SAFETY: TerminateProcess on the current process's pseudo-handle ends it; it does not return.
        unsafe { windows_sys::Win32::System::Threading::TerminateProcess(windows_sys::Win32::System::Threading::GetCurrentProcess(), code as u32) };
        std::process::abort()
    }

    pub fn process_gone(pid: u32) -> bool {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        // SAFETY: a handle opened here and closed by Handle.
        let process = Handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) });
        if process.0.is_null() {
            // SAFETY: no preconditions.
            return unsafe { GetLastError() } != ERROR_ACCESS_DENIED;
        }
        // SAFETY: an open handle.
        unsafe { WaitForSingleObject(process.0, 0) != WAIT_TIMEOUT }
    }

    /// Extractors do not run on Windows (isolated.rs): nothing to measure.
    pub fn resident_bytes(_pid: u32) -> u64 {
        0
    }

    /// Bytes from the system's random number generator, for a key's seed (signing.cpp's BCryptGenRandom).
    pub fn random(bytes: &mut [u8]) -> io::Result<()> {
        use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
        let length = u32::try_from(bytes.len()).map_err(|_| io::Error::other("too many bytes"))?;
        // SAFETY: no algorithm handle (the system's preferred generator), and `length` writable bytes.
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), length, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } != 0 {
            return Err(io::Error::other("BCryptGenRandom failed"));
        }
        Ok(())
    }

    /// Available bytes (for the caller) and total capacity of the filesystem holding `path`
    /// (`std::filesystem::space`).
    pub fn disk_space(path: &Path) -> io::Result<(u64, u64)> {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut available: u64 = 0;
        let mut capacity: u64 = 0;
        // SAFETY: `wide` is NUL-terminated UTF-16 and the out pointers are valid writable `u64`s.
        if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut capacity, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((available, capacity))
    }

    /// Plain-file flag (not a directory or reparse point), hard link count, and byte size, without following links.
    pub fn hard_link_count(path: &Path) -> io::Result<(bool, u64, u64)> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING,
        };
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        // SAFETY: `wide` is NUL-terminated; handle is closed by `Handle`.
        let file = Handle(unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        });
        if file.0 == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `BY_HANDLE_FILE_INFORMATION` is a plain-data Windows struct.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `file.0` is a valid handle and `info` is writable.
        if unsafe { GetFileInformationByHandle(file.0, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let plain = info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0;
        let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
        Ok((plain, u64::from(info.nNumberOfLinks), size))
    }

    /// Current local time formatted as `YYYY-MM-DD HH-MM-SS` (RFC 0020 take folder stamp).
    pub fn local_timestamp() -> String {
        #[repr(C)]
        struct SystemTime {
            w_year: u16,
            w_month: u16,
            w_day_of_week: u16,
            w_day: u16,
            w_hour: u16,
            w_minute: u16,
            w_second: u16,
            w_milliseconds: u16,
        }
        extern "system" {
            fn GetLocalTime(lp_system_time: *mut SystemTime);
        }
        let mut st = SystemTime { w_year: 1970, w_month: 1, w_day_of_week: 0, w_day: 1, w_hour: 0, w_minute: 0, w_second: 0, w_milliseconds: 0 };
        // SAFETY: `st` is a valid writable `SYSTEMTIME` struct.
        unsafe { GetLocalTime(&mut st) };
        format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", st.w_year, st.w_month, st.w_day, st.w_hour, st.w_minute, st.w_second)
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod tests {
        use super::*;

        /// A new file whose security descriptor is `sddl`.
        fn file_with(path: &Path, sddl: &str) {
            use windows_sys::Win32::Foundation::GENERIC_WRITE;
            use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, FILE_ATTRIBUTE_NORMAL};
            let sd = descriptor(sddl).unwrap();
            let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
            // SAFETY: a NUL-terminated path, and attributes whose descriptor lives until the call returns; closed by Handle.
            let file = Handle(unsafe { CreateFileW(wide(path).as_ptr(), GENERIC_WRITE, 0, &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut()) });
            assert!(file.0 != INVALID_HANDLE_VALUE, "{}", io::Error::last_os_error());
        }

        #[test]
        fn a_file_only_the_owner_and_system_can_use_is_private_and_one_users_can_read_is_not() {
            let folder = std::env::temp_dir().join(format!("oscairn-private-file-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let user = user_sddl().unwrap();
            let made = folder.join("made.key");
            assert_eq!(write_private_file(&made, b"x"), Some(true));
            assert!(private_file(&made), "write_private_file's own file");
            let only = folder.join("only.key");
            file_with(&only, &format!("O:{user}D:P(A;;FA;;;{user})(A;;FA;;;SY)"));
            assert!(private_file(&only), "the owner and SYSTEM");
            for (name, other) in [("users", "BU"), ("everyone", "WD"), ("authenticated", "AU"), ("administrators", "BA")] {
                let file = folder.join(format!("{name}.key"));
                file_with(&file, &format!("O:{user}D:P(A;;FA;;;{user})(A;;FA;;;SY)(A;;FR;;;{other})"));
                assert!(!private_file(&file), "{name} can read it");
            }
            let _ = std::fs::remove_dir_all(&folder);
        }
    }
}

/// The operating system's memory-pressure notification, armed on the control thread.
/// Linux uses PSI; macOS uses a dispatch source whose callback only increments an atomic count.
pub struct MemoryPressure {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
    #[cfg(target_os = "macos")]
    source: usize,
}

impl MemoryPressure {
    /// `Session::armPressure`: `None` means no trigger is armed.
    pub fn arm(on: bool) -> Option<Self> {
        if !on {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
            use std::os::unix::ffi::OsStrExt;
            let root = std::env::var_os("OSCAIRN_CGROUP").filter(|v| !v.is_empty());
            let file = root.map_or_else(|| std::path::PathBuf::from("/proc/pressure/memory"), |r| std::path::PathBuf::from(r).join("memory.pressure"));
            let path = std::ffi::CString::new(file.as_os_str().as_bytes()).ok()?;
            // budget.cpp:497: the two PSI trigger windows, including their terminating NUL.
            for trigger in [&b"some 100000 1000000\0"[..], &b"some 150000 2000000\0"[..]] {
                // SAFETY: `path` is NUL-terminated and the flags are those of budget.cpp:499.
                let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
                if fd < 0 {
                    break;
                }
                // SAFETY: `fd` is a new descriptor owned by this value.
                let owned = unsafe { OwnedFd::from_raw_fd(fd) };
                // SAFETY: `trigger` is a live byte string of the length passed.
                let written = unsafe { libc::write(owned.as_raw_fd(), trigger.as_ptr().cast(), trigger.len()) };
                if written > 0 {
                    return Some(Self { fd: owned });
                }
            }
            #[allow(clippy::needless_return)] // one of the cfg branches; others follow
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            use std::sync::atomic::AtomicU32;
            let count = Box::new(AtomicU32::new(0));
            let count_ptr = Box::into_raw(count);
            // libdispatch's source.h: warning | critical; qos.h: QOS_CLASS_UTILITY (0x11).
            let source = unsafe {
                dispatch_source_create(
                    &_dispatch_source_type_memorypressure as *const u8 as *const std::ffi::c_void,
                    0,
                    0x02 | 0x04,
                    dispatch_get_global_queue(0x11, 0),
                )
            };
            if source.is_null() {
                // SAFETY: creation failed, so the cancellation handler will not run.
                drop(unsafe { Box::from_raw(count_ptr) });
                return None;
            }
            unsafe {
                dispatch_set_context(source, count_ptr.cast());
                dispatch_source_set_event_handler_f(source, pressure_event);
                dispatch_source_set_cancel_handler_f(source, pressure_cancel);
                dispatch_resume(source);
            }
            Some(Self { source: source as usize })
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            None
        }
    }

    /// The number of pressure reports to apply at the next control tick.
    pub fn poll(&self) -> u32 {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let mut p = PollFd::new(self.fd.as_raw_fd(), libc::POLLPRI);
            #[allow(clippy::needless_return)] // one of the cfg branches; others follow
            return match poll(std::slice::from_mut(&mut p), 0) {
                Ok(n) if n > 0 && p.revents & libc::POLLPRI != 0 => 1,
                _ => 0,
            };
        }
        #[cfg(target_os = "macos")]
        {
            use std::sync::atomic::Ordering::Relaxed;
            let count = unsafe { dispatch_get_context(self.source as *mut std::ffi::c_void) }.cast::<std::sync::atomic::AtomicU32>();
            if count.is_null() {
                return 0;
            }
            // SAFETY: the dispatch context owns this count until its cancellation handler.
            #[allow(clippy::needless_return)] // one of three cfg branches; the others follow it
            return unsafe { (*count).swap(0, Relaxed) };
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            0
        }
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" fn pressure_event(count: *mut std::ffi::c_void) {
    use std::sync::atomic::Ordering::Relaxed;
    // SAFETY: the dispatch context is a live AtomicU32 until pressure_cancel.
    unsafe { &*count.cast::<std::sync::atomic::AtomicU32>() }.fetch_add(1, Relaxed);
}

#[cfg(target_os = "macos")]
unsafe extern "C" fn pressure_cancel(count: *mut std::ffi::c_void) {
    if !count.is_null() {
        // SAFETY: the count was made by Box::into_raw in arm and freed once here.
        drop(unsafe { Box::from_raw(count.cast::<std::sync::atomic::AtomicU32>()) });
    }
}

#[cfg(target_os = "macos")]
impl Drop for MemoryPressure {
    fn drop(&mut self) {
        // SAFETY: this is the source created in arm; cancellation frees its count.
        unsafe {
            dispatch_source_cancel(self.source as *mut std::ffi::c_void);
            dispatch_release(self.source as *mut std::ffi::c_void);
        }
    }
}

#[cfg(target_os = "macos")]
extern "C" {
    static _dispatch_source_type_memorypressure: u8;
    fn dispatch_source_create(
        kind: *const std::ffi::c_void,
        handle: usize,
        mask: usize,
        queue: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn dispatch_get_global_queue(identifier: usize, flags: usize) -> *mut std::ffi::c_void;
    fn dispatch_set_context(object: *mut std::ffi::c_void, context: *mut std::ffi::c_void);
    fn dispatch_get_context(object: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn dispatch_source_set_event_handler_f(source: *mut std::ffi::c_void, handler: unsafe extern "C" fn(*mut std::ffi::c_void));
    fn dispatch_source_set_cancel_handler_f(source: *mut std::ffi::c_void, handler: unsafe extern "C" fn(*mut std::ffi::c_void));
    fn dispatch_resume(source: *mut std::ffi::c_void);
    fn dispatch_source_cancel(source: *mut std::ffi::c_void);
    fn dispatch_release(source: *mut std::ffi::c_void);
}
