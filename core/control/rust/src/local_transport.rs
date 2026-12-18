// SPDX-License-Identifier: AGPL-3.0-or-later
//! The platform layer under LocalServer and LocalClient (core/control/src/local_transport.{h,cpp}): a stream socket at a
//! path that only this user's processes may connect to, carrying newline-delimited lines. A Unix-domain socket on Linux
//! and macOS; on Windows the same, through Winsock's AF_UNIX (uds_windows), so one poll loop, one framing and the same
//! path-based endpoint serve every platform. Not here: handing a connection over with its reply (SCM_RIGHTS,
//! apps.connect), which comes with the apps relay.

use crate::sys;
pub use crate::sys::{Identity, PollFd, Raw, UnixListener, UnixStream, POLLERR, POLLHUP, POLLIN, POLLNVAL, POLLOUT};
#[cfg(unix)]
use std::collections::VecDeque;
use std::fmt;
#[cfg(not(unix))]
use std::io::Read;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Instant;

pub const MAX_QUEUED_BYTES: usize = 1024 * 1024; // LocalServer's and LocalClient's

/// A wait past its deadline (`ErrorKind::TimedOut`): the connection is slow, not gone.
pub fn timeout() -> io::Error {
    io::Error::new(ErrorKind::TimedOut, "Local RPC timed out; outcome may be unknown")
}

/// Why `listen` gave no endpoint.
#[derive(Debug)]
pub enum ListenError {
    /// The path or its folder, refused before bind.
    Refused(String),
    /// bind() itself failed, with the system's error.
    Bind(io::Error),
    /// A step before or after bind failed.
    Failed(io::Error),
}

impl fmt::Display for ListenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ListenError::Refused(why) => f.write_str(why),
            ListenError::Bind(e) => write!(f, "bind Unix socket: {e}"),
            ListenError::Failed(e) => write!(f, "listen Unix socket: {e}"),
        }
    }
}

impl std::error::Error for ListenError {}

/// An absolute path that fits sun_path, with no NUL in it.
fn address(path: &Path) -> Result<(), String> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if !path.is_absolute() || bytes.contains(&0) || bytes.len() > sys::MAX_PATH_BYTES {
        return Err("Unix socket requires an absolute path that fits sun_path".into());
    }
    Ok(())
}

/// A listening socket at `path`, nonblocking: an absolute path that fits sun_path, in a folder that exists, is not a link,
/// is owned by this user and is private to it (POSIX: mode 0700; Windows: its DACL allows only this user and SYSTEM).
/// Never replaces an existing endpoint. The endpoint is made private to this user (0600; the same DACL).
// shortcut: std listens with its own backlog (128), not the C++'s 8; the server's client limit is what bounds them.
pub fn listen(path: &Path) -> Result<(UnixListener, Identity), ListenError> {
    address(path).map_err(ListenError::Refused)?;
    let folder = path.parent().unwrap_or(Path::new(""));
    if !sys::private_folder(folder).map_err(ListenError::Failed)? {
        return Err(ListenError::Refused(format!("Socket parent must be a private directory owned by this user: {}", folder.display())));
    }
    match std::fs::symlink_metadata(path) {
        Ok(_) => return Err(ListenError::Refused(format!("Socket path already exists; refusing to replace it: {}", path.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(ListenError::Failed(e)),
    }
    let listener = UnixListener::bind(path).map_err(ListenError::Bind)?;
    let protect = || -> io::Result<Identity> {
        listener.set_nonblocking(true)?;
        sys::protect_endpoint(path)
    };
    match protect() {
        Ok(identity) => Ok((listener, identity)),
        Err(e) => {
            drop(listener);
            let _ = std::fs::remove_file(path);
            Err(ListenError::Failed(e))
        }
    }
}

/// Removes the endpoint at `path` if it is still the one `identity` names.
pub fn remove_endpoint(path: &Path, identity: &Identity) {
    sys::remove_endpoint(path, identity);
}

/// A folder private to this user, as `listen` requires of an endpoint's parent.
pub fn make_private_directory(path: &Path) -> io::Result<()> {
    sys::make_private_folder(path)
}

/// A connected socket to the endpoint at `path`.
// shortcut: std has no connect with a timeout for Unix sockets, so this waits as long as the system does (on Linux, while
// the listener's backlog is full); a client that must not wait on a stalled engine needs a nonblocking connect in sys.
pub fn connect(path: &Path) -> io::Result<UnixStream> {
    address(path).map_err(|e| io::Error::new(ErrorKind::InvalidInput, e))?;
    UnixStream::connect(path)
}

/// Two connected sockets. On Windows, which has no socketpair(), through a listener of the moment in this user's
/// temporary folder whose accepted end is checked to be this process's.
pub fn socket_pair() -> io::Result<(UnixStream, UnixStream)> {
    #[cfg(unix)]
    return UnixStream::pair();
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("oscairn-{}-{}-{nanos}.sock", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
        let pair = || -> io::Result<(UnixStream, UnixStream)> {
            let listener = UnixListener::bind(&path)?;
            let client = UnixStream::connect(&path)?;
            let (accepted, _) = listener.accept()?;
            // Another process of this user could have connected first: the end kept must be our own.
            if sys::peer_pid(&accepted)? != std::process::id() {
                return Err(io::Error::other("socket pair: another process connected"));
            }
            Ok((accepted, client))
        };
        let result = pair();
        let _ = std::fs::remove_file(&path);
        result
    }
}

/// Until `events` on `socket` or `deadline` (`timeout()`); a hangup with nothing to read is "Local RPC disconnected".
pub fn wait_for(socket: Raw, events: i16, deadline: Instant) -> io::Result<()> {
    loop {
        let left = deadline.checked_duration_since(Instant::now()).ok_or_else(timeout)?;
        let mut p = [PollFd::new(socket, events)];
        match sys::poll(&mut p, i32::try_from(left.as_millis() + 1).unwrap_or(60000).min(60000)) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
            Ok(0) => continue,
            Ok(_) => {}
        }
        let revents = p.first().map_or(0, |p| p.revents);
        // Read buffered data before treating a simultaneous hangup as EOF.
        if revents & events != 0 {
            return Ok(());
        }
        if revents & (POLLERR | POLLHUP | POLLNVAL) != 0 {
            return Err(io::Error::new(ErrorKind::ConnectionAborted, "Local RPC disconnected"));
        }
    }
}

/// One connection's newline framing: lines queued whole, written as the socket takes them, read and split.
#[derive(Debug)]
pub struct Stream {
    socket: Option<UnixStream>,
    pub input: Vec<u8>,
    pub output: Vec<u8>,
    pub sent: usize,
    /// Bytes ever queued: `total - (output.len() - sent)` have been written.
    pub total: u64,
    pub eof: bool,
    takes_descriptors: bool,
    #[cfg(unix)]
    descriptors: VecDeque<(usize, UnixStream)>,
    #[cfg(unix)]
    received: VecDeque<UnixStream>,
}

impl Stream {
    /// Nonblocking, and on macOS no SIGPIPE (std's sockets are close-on-exec, and not inherited on Windows).
    /// Server-side streams discard any descriptors sent to them; pass `with_descriptors(socket, true)` on clients.
    pub fn new(socket: UnixStream) -> io::Result<Stream> {
        Self::with_descriptors(socket, false)
    }

    pub fn with_descriptors(socket: UnixStream, takes_descriptors: bool) -> io::Result<Stream> {
        socket.set_nonblocking(true)?;
        sys::no_sigpipe(&socket)?;
        Ok(Stream {
            socket: Some(socket),
            input: Vec::new(),
            output: Vec::new(),
            sent: 0,
            total: 0,
            eof: false,
            takes_descriptors,
            #[cfg(unix)]
            descriptors: VecDeque::new(),
            #[cfg(unix)]
            received: VecDeque::new(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.socket.is_some()
    }

    pub fn raw(&self) -> Option<Raw> {
        self.socket.as_ref().map(sys::raw)
    }

    pub fn close(&mut self) {
        self.socket = None;
        self.input.clear();
        self.output.clear();
        self.sent = 0;
        #[cfg(unix)]
        {
            self.descriptors.clear();
            self.received.clear();
        }
    }

    pub fn queue(&mut self, line: &[u8]) -> io::Result<()> {
        self.queue_at(line).map(|_| ())
    }

    /// Queues `line` with a trailing newline and returns the byte offset where `line` begins in `output`.
    pub fn queue_at(&mut self, line: &[u8]) -> io::Result<usize> {
        if line.len() + 1 > MAX_QUEUED_BYTES - (self.output.len() - self.sent) {
            return Err(io::Error::other("Local RPC output queue full"));
        }
        if self.sent > 0 {
            self.output.drain(..self.sent);
            #[cfg(unix)]
            for (offset, _) in &mut self.descriptors {
                *offset = offset.saturating_sub(self.sent);
            }
            self.sent = 0;
        }
        let at = self.output.len();
        self.output.extend_from_slice(line);
        self.output.push(b'\n');
        self.total = self.total.saturating_add((line.len() + 1) as u64);
        Ok(at)
    }

    /// Attaches a descriptor to be sent via `SCM_RIGHTS` with the byte at `offset` in `output`.
    #[cfg(unix)]
    pub fn queue_descriptor(&mut self, offset: usize, descriptor: UnixStream) {
        self.descriptors.push_back((offset, descriptor));
    }

    /// Takes the oldest descriptor received via `SCM_RIGHTS`, if any. Always `None` on non-Unix platforms.
    pub fn take_descriptor(&mut self) -> Option<UnixStream> {
        #[cfg(unix)]
        return self.received.pop_front();
        #[cfg(not(unix))]
        None
    }

    /// Writes what the socket takes now, at most 64 KiB a call.
    pub fn flush(&mut self) -> io::Result<()> {
        let mut budget = 65536;
        while let Some(socket) = &self.socket {
            if self.sent >= self.output.len() || budget == 0 {
                break;
            }
            #[cfg(unix)]
            let (n, send_front_fd) = match self.descriptors.front() {
                Some(&(offset, _)) if offset == self.sent => (1, true),
                Some(&(offset, _)) => (budget.min(self.output.len() - self.sent).min(offset - self.sent), false),
                None => (budget.min(self.output.len() - self.sent), false),
            };
            #[cfg(not(unix))]
            let n = budget.min(self.output.len() - self.sent);
            let Some(chunk) = self.output.get(self.sent..self.sent + n).filter(|c| !c.is_empty()) else { break };
            #[cfg(unix)]
            let attempt = if send_front_fd {
                match (chunk.first(), self.descriptors.front()) {
                    (Some(&byte), Some((_, fd))) => sys::send_fd(socket, byte, sys::raw(fd)),
                    _ => sys::send(socket, chunk),
                }
            } else {
                sys::send(socket, chunk)
            };
            #[cfg(not(unix))]
            let attempt = sys::send(socket, chunk);
            match attempt {
                Ok(0) => return Err(io::Error::new(ErrorKind::BrokenPipe, "Local RPC write disconnected")),
                Ok(written) => {
                    #[cfg(unix)]
                    if send_front_fd {
                        let _ = self.descriptors.pop_front();
                    }
                    self.sent += written;
                    budget -= written;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(io::Error::new(e.kind(), format!("Local RPC write disconnected: {e}"))),
            }
        }
        if self.sent == self.output.len() {
            self.output.clear();
            self.sent = 0;
        }
        Ok(())
    }

    /// Reads at most one chunk; `limit` includes the newline delimiter. Callers consume complete lines before asking for
    /// more bytes. False when nothing was there (or the end came: `eof`).
    pub fn read(&mut self, limit: usize) -> io::Result<bool> {
        let Some(socket) = self.socket.as_ref().filter(|_| !self.eof) else { return Ok(false) };
        if self.input.len() >= limit {
            return Err(io::Error::new(ErrorKind::InvalidData, "Local RPC message too large"));
        }
        let mut buffer = [0u8; 4096];
        let want = buffer.len().min(limit - self.input.len());
        let n = loop {
            #[cfg(unix)]
            let attempt = sys::recv_with_fds(socket, buffer.get_mut(..want).unwrap_or_default(), &mut self.received, self.takes_descriptors);
            #[cfg(not(unix))]
            let attempt = {
                let _ = self.takes_descriptors;
                let mut s = socket;
                s.read(buffer.get_mut(..want).unwrap_or_default())
            };
            match attempt {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) => return Err(e),
                Ok(n) => break n,
            }
        };
        if n == 0 {
            self.eof = true;
            return Ok(false);
        }
        self.input.extend_from_slice(buffer.get(..n).unwrap_or_default());
        Ok(true)
    }

    /// The next whole line, its newline taken off.
    pub fn line(&mut self) -> Option<Vec<u8>> {
        let at = self.input.iter().position(|&c| c == b'\n')?;
        let mut line: Vec<u8> = self.input.drain(..=at).collect();
        line.pop();
        Some(line)
    }

    pub fn has_line(&self) -> bool {
        self.input.contains(&b'\n')
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
pub(crate) mod tests {
    //! The transport on its own, on every platform, Windows included (tests/local_transport.cpp): the endpoint's rules,
    //! connect, request and reply in the line framing, a second client, either end going away, a socket pair, cleanup.
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    const LIMIT: usize = 4 * 1024 * 1024;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// A private folder of a test's own, gone after it.
    pub(crate) struct Folder(pub PathBuf);
    impl Folder {
        pub(crate) fn new() -> Folder {
            use std::sync::atomic::{AtomicU32, Ordering};
            static SERIAL: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!("oscairn-t{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
            make_private_directory(&path).unwrap();
            Folder(path)
        }
        pub(crate) fn child(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Not std::fs::exists: Windows' AF_UNIX endpoint is a reparse point it may not follow.
    pub(crate) fn present(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    /// Refused before bind; an invalid endpoint reaching bind is a failure of the test.
    pub(crate) fn refused(path: &Path) -> bool {
        match listen(path) {
            Ok(_) => false,
            Err(ListenError::Bind(e)) => panic!("an invalid endpoint reached bind: {} ({e})", path.display()),
            Err(_) => true,
        }
    }

    fn accept_one(listener: &UnixListener) -> UnixStream {
        let until = soon();
        loop {
            match listener.accept() {
                Ok((socket, _)) => return socket,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => wait_for(sys::raw(listener), POLLIN, until).unwrap(),
                Err(e) => panic!("accept: {e}"),
            }
        }
    }

    /// Moves what `from` has queued to `to` until a whole line arrives there.
    pub(crate) fn carry(from: &mut Stream, to: &mut Stream) -> Vec<u8> {
        let until = soon();
        loop {
            if let Some(line) = to.line() {
                return line;
            }
            from.flush().unwrap();
            if to.read(LIMIT).unwrap() {
                continue;
            }
            assert!(!to.eof, "the line's reader saw the end of the stream");
            assert!(Instant::now() < until, "a line did not arrive");
            let mut fds = [PollFd::new(from.raw().unwrap(), if from.output.is_empty() { 0 } else { POLLOUT }), PollFd::new(to.raw().unwrap(), POLLIN)];
            sys::poll(&mut fds, 10).unwrap();
        }
    }

    /// The other end is gone: the read sees the end, or a hangup or reset.
    fn saw_end(stream: &mut Stream) -> bool {
        let until = soon();
        loop {
            match stream.read(LIMIT) {
                Ok(true) => continue,
                Ok(false) if stream.eof => return true,
                Ok(false) => {}
                Err(_) => return true,
            }
            match wait_for(stream.raw().unwrap(), POLLIN, until) {
                Err(e) if e.kind() == ErrorKind::TimedOut => return false,
                Err(_) => return true,
                Ok(()) => {}
            }
        }
    }

    fn write_fails(stream: &mut Stream) -> bool {
        for _ in 0..20 {
            let mut step = || -> io::Result<()> {
                stream.queue(br#"{"after":"gone"}"#)?;
                stream.flush()?;
                wait_for(stream.raw().unwrap(), POLLOUT, soon())
            };
            match step() {
                Err(e) if e.kind() == ErrorKind::TimedOut => return false,
                Err(_) => return true,
                Ok(()) => {}
            }
        }
        false
    }

    #[test]
    fn endpoint_rules() {
        let folder = Folder::new();
        assert!(refused(Path::new("relative.sock")), "a relative path is refused");
        assert!(refused(&folder.child(&"a".repeat(200))), "a path past sun_path is refused");
        assert!(refused(&folder.child("bad\0name")), "a path with a NUL is refused");
        assert!(refused(&folder.child("missing").join("engine.sock")), "a missing folder is refused");
        let occupied = folder.child("existing");
        std::fs::write(&occupied, "preserve me").unwrap();
        assert!(refused(&occupied), "an existing file is never replaced");
        assert_eq!(std::fs::read_to_string(&occupied).unwrap(), "preserve me", "the existing file is kept");
        let open = folder.child("open");
        std::fs::create_dir(&open).unwrap(); // on Windows its owner is the token's default, not the user, in an elevated session
        #[cfg(unix)]
        std::fs::set_permissions(&open, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        assert!(refused(&open.join("engine.sock")), "a folder that is not private is refused");
    }

    #[test]
    fn two_clients_framing_and_ends() {
        let folder = Folder::new();
        let path = folder.child("engine.sock");
        let (listener, identity) = listen(&path).unwrap();
        assert!(present(&path), "the endpoint is there");
        assert!(refused(&path), "a live endpoint is never replaced");
        assert!(connect(&folder.child("nobody.sock")).is_err(), "nothing listening: connect fails");

        let mut a = Stream::new(connect(&path).unwrap()).unwrap();
        let mut server_a = Stream::new(accept_one(&listener)).unwrap();
        let hello = br#"{"jsonrpc":"2.0","id":1,"method":"session.hello"}"#;
        a.queue(hello).unwrap();
        assert_eq!(carry(&mut a, &mut server_a), hello, "the request arrives whole");
        server_a.queue(br#"{"jsonrpc":"2.0","id":1,"result":{}}"#).unwrap();
        assert_eq!(carry(&mut server_a, &mut a), br#"{"jsonrpc":"2.0","id":1,"result":{}}"#, "the reply arrives whole");
        // Larger than a socket's buffers, and pipelined: written in parts, read in parts, split at the newline.
        let big = format!(r#"{{"blob":"{}"}}"#, "x".repeat(600000)).into_bytes();
        a.queue(&big).unwrap();
        a.queue(br#"{"next":2}"#).unwrap();
        assert!(carry(&mut a, &mut server_a) == big && carry(&mut a, &mut server_a) == br#"{"next":2}"#, "a long line and the one after it");

        let mut b = Stream::new(connect(&path).unwrap()).unwrap();
        let mut server_b = Stream::new(accept_one(&listener)).unwrap();
        b.queue(br#"{"from":"b"}"#).unwrap();
        a.queue(br#"{"from":"a"}"#).unwrap();
        assert!(carry(&mut b, &mut server_b) == br#"{"from":"b"}"# && carry(&mut a, &mut server_a) == br#"{"from":"a"}"#, "two clients, each its own");
        server_b.queue(br#"{"to":"b"}"#).unwrap();
        server_a.queue(br#"{"to":"a"}"#).unwrap();
        assert!(carry(&mut server_a, &mut a) == br#"{"to":"a"}"# && carry(&mut server_b, &mut b) == br#"{"to":"b"}"#, "each reply to its own client");

        a.close();
        assert!(saw_end(&mut server_a), "the server sees a client that went away");
        assert!(write_fails(&mut server_a), "and writing to it fails, without ending the process");
        b.queue(br#"{"still":true}"#).unwrap();
        assert_eq!(carry(&mut b, &mut server_b), br#"{"still":true}"#, "the other client is still served");
        server_b.close();
        assert!(saw_end(&mut b), "a client sees the server's end go away");

        drop(listener);
        remove_endpoint(&path, &identity);
        assert!(!present(&path), "the server removes its own endpoint");
        let other = folder.child("other.sock");
        let (listener, identity) = listen(&other).unwrap();
        drop(listener);
        std::fs::remove_file(&other).unwrap();
        std::fs::write(&other, "replacement").unwrap();
        remove_endpoint(&other, &identity);
        assert!(std::fs::metadata(&other).unwrap().is_file(), "cleanup keeps what replaced the endpoint");
    }

    #[test]
    fn socket_pair_carries_a_line() {
        let (left, right) = socket_pair().unwrap();
        let (mut left, mut right) = (Stream::new(left).unwrap(), Stream::new(right).unwrap());
        left.queue(b"ping").unwrap();
        assert_eq!(carry(&mut left, &mut right), b"ping");
    }

    #[test]
    fn output_queue_is_bounded() {
        let (left, _right) = socket_pair().unwrap();
        let mut left = Stream::new(left).unwrap();
        let line = vec![b'x'; MAX_QUEUED_BYTES / 4];
        for _ in 0..3 {
            left.queue(&line).unwrap();
        }
        assert!(left.queue(&line).is_err(), "a line past the queue's 1 MiB is refused");
        left.queue(&line[..MAX_QUEUED_BYTES / 4 - 4]).unwrap(); // up to the bound, its newline included
    }
}
