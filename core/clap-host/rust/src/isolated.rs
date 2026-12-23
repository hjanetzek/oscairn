// SPDX-License-Identifier: AGPL-3.0-or-later
//! A helper program run isolated (the scan helper, the library's extractors): its own process group (Windows: the Job
//! Object it puts itself in, `confine`), its output bounded, the last of its stderr kept, killed at a timeout, on request,
//! or past a memory limit; and the helper's side, which ends it when the process that started it dies.
use std::ffi::c_int;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// How a helper ended (C++'s IsolatedRun::Outcome, in its order).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Exited,
    Failed,
    TimedOut,
    Canceled,
    Oversized,
    OverMemory,
    NoPipe,
    NoLaunch,
}
/// A helper's run: how it ended, its output, and the last 2 KiB of its stderr, its newlines as spaces.
#[derive(Debug)]
pub struct Isolated {
    pub outcome: Outcome,
    pub output: Vec<u8>,
    pub stderr_tail: String,
}

#[cfg(unix)]
#[repr(C)]
pub(crate) struct PollFd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}
#[cfg(unix)]
pub(crate) const POLLIN: i16 = 1;
#[cfg(unix)]
const SIGKILL: c_int = 9;
#[cfg(target_os = "macos")]
type Nfds = u32;
#[cfg(all(unix, not(target_os = "macos")))]
type Nfds = std::ffi::c_ulong;
#[cfg(unix)]
extern "C" {
    pub(crate) fn poll(fds: *mut PollFd, count: Nfds, milliseconds: c_int) -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn _exit(status: c_int) -> !;
}
#[cfg(unix)]
use std::os::fd::{AsRawFd, RawFd as Raw};
#[cfg(unix)]
fn raw(pipe: &impl AsRawFd) -> Raw {
    pipe.as_raw_fd()
}
/// Whether the pipe can be read without waiting (data, or its end), waiting up to `milliseconds` for that.
#[cfg(unix)]
fn ready(fd: Raw, milliseconds: c_int) -> bool {
    let mut p = PollFd { fd, events: POLLIN, revents: 0 };
    // SAFETY: one pollfd, ours.
    unsafe { poll(&mut p, 1, milliseconds) > 0 && p.revents != 0 }
}

#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, RawHandle as Raw};
#[cfg(windows)]
fn raw(pipe: &impl AsRawHandle) -> Raw {
    pipe.as_raw_handle()
}
// kernel32's, which every Windows program links (a staticlib carries no #[link]).
#[cfg(windows)]
extern "system" {
    fn PeekNamedPipe(pipe: Raw, buffer: *mut u8, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
    fn GetStdHandle(which: u32) -> Raw;
    fn GetFileType(file: Raw) -> u32;
    fn GetLastError() -> u32;
    fn GetCurrentProcess() -> Raw;
    fn TerminateProcess(process: Raw, code: u32) -> i32;
    fn CreateJobObjectW(security: *const u8, name: *const u16) -> Raw;
    fn SetInformationJobObject(job: Raw, class: c_int, information: *const u64, size: u32) -> i32;
    fn AssignProcessToJobObject(job: Raw, process: Raw) -> i32;
    fn CloseHandle(handle: Raw) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
}
/// Whether the pipe can be read without waiting (data, or its end); if not, this waits `milliseconds`.
#[cfg(windows)]
fn ready(pipe: Raw, milliseconds: u64) -> bool {
    let mut available = 0;
    // SAFETY: our end of a pipe, open while this runs; nothing is read, only counted.
    let open = unsafe { PeekNamedPipe(pipe, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut available, std::ptr::null_mut()) } != 0;
    if open && available == 0 {
        std::thread::sleep(Duration::from_millis(milliseconds));
        return false;
    }
    true
}

/// The helper and what it started ended: its process group, or on Windows the Job Object, which goes with the helper.
#[cfg(unix)]
fn end(child: &mut Child) {
    // SAFETY: a signal to the helper's own process group.
    unsafe { kill(-(child.id() as c_int), SIGKILL) };
}
#[cfg(windows)]
fn end(child: &mut Child) {
    let _ = child.kill(); // fails only for one that has ended
}

/// A pipe read as far as it goes without waiting; false once it ended.
fn drain(pipe: &mut impl Read, ready: impl Fn() -> bool, mut take: impl FnMut(&[u8]) -> bool) -> bool {
    let mut buffer = [0u8; 4096];
    while ready() {
        match pipe.read(&mut buffer) {
            Ok(0) | Err(_) => return false,
            Ok(n) if !take(&buffer[..n]) => return true,
            Ok(_) => {}
        }
    }
    true
}

/// Runs `arguments[0]` with the rest isolated: a process group of its own (no console window on Windows), its stdout kept up to `max_output` bytes,
/// the last 2 KiB of its stderr, and a stdin pipe only this process holds, which it can watch (`watch_parent_pipe`).
/// It is killed with its group at the timeout, when `canceled`, when its output passes `max_output`, or when
/// `memory_of(its pid)`, read every 10 ms or so, passes `memory_limit` (0: none; a spike between two readings is not
/// seen). Exited: it ended with status 0. Off any thread that must keep answering.
pub fn run_isolated(
    arguments: &[String],
    timeout: Duration,
    max_output: usize,
    canceled: Option<&AtomicBool>,
    memory_limit: u64,
    memory_of: Option<&dyn Fn(u32) -> u64>,
) -> Isolated {
    #[cfg(unix)]
    use std::os::unix::process::CommandExt;
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    let mut run = Isolated { outcome: Outcome::NoLaunch, output: Vec::new(), stderr_tail: String::new() };
    let Some((program, rest)) = arguments.split_first() else { return run };
    let mut command = Command::new(program);
    command.args(rest).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let Ok(mut child) = command.spawn() else { return run };
    let _life = child.stdin.take(); // dropped at our return, which ends the helper's watch
    let (Some(mut output), Some(mut errors)) = (child.stdout.take(), child.stderr.take()) else {
        run.outcome = Outcome::NoPipe;
        return run;
    };
    let (out_pipe, errors_pipe) = (raw(&output), raw(&errors));
    let (mut open, mut errors_open, mut oversized, mut over_memory, mut stopped) = (true, true, false, false, false);
    let mut tail = Vec::new();
    // Both pipes read as far as they go, stdout up to max_output.
    let mut read_all = |open: &mut bool, errors_open: &mut bool, oversized: &mut bool, kept: &mut Vec<u8>| {
        if *open && !*oversized {
            *open = drain(
                &mut output,
                || ready(out_pipe, 0),
                |b| {
                    *oversized = kept.len() + b.len() > max_output;
                    if !*oversized {
                        kept.extend_from_slice(b);
                    }
                    !*oversized
                },
            );
        }
        if *errors_open {
            *errors_open = drain(
                &mut errors,
                || ready(errors_pipe, 0),
                |b| {
                    tail.extend_from_slice(b);
                    tail.drain(..tail.len().saturating_sub(2048));
                    true
                },
            );
        }
    };
    let deadline = Instant::now() + timeout;
    let status = loop {
        read_all(&mut open, &mut errors_open, &mut oversized, &mut run.output);
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Err(_) => break None,
            Ok(None) => {}
        }
        over_memory = memory_limit != 0 && memory_of.is_some_and(|f| f(child.id()) > memory_limit);
        if oversized || over_memory || Instant::now() >= deadline || canceled.is_some_and(|c| c.load(Relaxed)) {
            stopped = !oversized && !over_memory;
            end(&mut child);
            break child.wait().ok();
        }
        if open {
            ready(out_pipe, 10);
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    read_all(&mut open, &mut errors_open, &mut oversized, &mut run.output);
    run.stderr_tail = String::from_utf8_lossy(&tail).trim_end().replace(['\n', '\r'], " ");
    run.outcome = if stopped {
        if canceled.is_some_and(|c| c.load(Relaxed)) {
            Outcome::Canceled
        } else {
            Outcome::TimedOut
        }
    } else if oversized {
        Outcome::Oversized
    } else if over_memory {
        Outcome::OverMemory
    } else if status.is_some_and(|s| s.success()) {
        Outcome::Exited
    } else {
        Outcome::Failed
    };
    run
}

/// The helper's side: when the stdin pipe its launcher holds ends (the launcher died), the helper exits at once, so a
/// hung plugin never leaves it running alone. Nothing when stdin is not a pipe (a run by hand keeps its input).
#[cfg(unix)]
pub fn watch_parent_pipe() {
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::FileTypeExt;
    std::thread::spawn(|| {
        // SAFETY: stdin, borrowed, never closed here.
        let stdin = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(0) });
        if !stdin.metadata().is_ok_and(|m| m.file_type().is_fifo()) {
            return;
        }
        let mut byte = [0u8];
        loop {
            match (&*stdin).read(&mut byte) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Ok(1) => return,
                // SAFETY: the launcher is gone and nobody waits for this process; it ends without unwinding the plugin's threads.
                _ => unsafe { _exit(1) },
            }
        }
    });
}

/// The same on Windows. The pipe is asked every 100 ms, never read: while a read waits on it, GetFileType on it waits too,
/// and a plugin's C runtime calls that for stdin as its DLL loads.
#[cfg(windows)]
pub fn watch_parent_pipe() {
    let (watching, started) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = watching.send(());
        // SAFETY: stdin's handle, never closed here.
        let stdin = unsafe { GetStdHandle(-10i32 as u32) };
        // SAFETY: as above; FILE_TYPE_PIPE.
        if unsafe { GetFileType(stdin) } != 3 {
            return;
        }
        loop {
            // SAFETY: as ready.
            if unsafe { PeekNamedPipe(stdin, std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
                // SAFETY: plain calls. ERROR_BROKEN_PIPE: the launcher is gone. TerminateProcess, as ExitProcess waits for the
                // loader's lock, which a plugin hung in its DllMain holds. Any other failure: no pipe that can be watched.
                unsafe {
                    if GetLastError() == 109 {
                        TerminateProcess(GetCurrentProcess(), 1);
                    }
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let _ = started.recv(); // a thread starts under the loader's lock, so before any plugin loads
}

/// The helper's side on Windows, before it loads anything: this process put in a Job Object of its own, at most `memory`
/// bytes committed in each of its processes, and no error dialog for a crash or a missing DLL. Only this process holds the
/// job, so whatever a plugin started ends with it, however it ends. False when it could not be.
#[cfg(windows)]
pub fn confine(memory: u64) -> bool {
    let mut limits = [0u64; 18]; // JOBOBJECT_EXTENDED_LIMIT_INFORMATION, x64: LimitFlags at byte 16, ProcessMemoryLimit at 112
    limits[2] = 0x2000 | 0x100; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY
    limits[14] = memory;
    // SAFETY: a new job (not inherited), our limits and their size (class 9); its handle is left open on purpose, for the
    // process's end to close. SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX.
    unsafe {
        SetErrorMode(0x0001 | 0x0002 | 0x8000);
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return false;
        }
        let confined =
            SetInformationJobObject(job, 9, limits.as_ptr(), size_of_val(&limits) as u32) != 0 && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        if !confined {
            CloseHandle(job);
        }
        confined
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    fn cmd(script: &str, timeout_ms: u64, max_output: usize) -> Isolated {
        let arguments = ["cmd", "/c", script].map(String::from);
        run_isolated(&arguments, Duration::from_millis(timeout_ms), max_output, None, 0, None)
    }
    #[test]
    #[cfg(windows)]
    fn a_helper_ends_in_each_way_on_windows() {
        let run = cmd("echo out& echo one>&2& echo two>&2", 20_000, 100);
        assert_eq!((run.outcome, run.output.as_slice(), run.stderr_tail.as_str()), (Outcome::Exited, &b"out\r\n"[..], "one  two"));
        assert_eq!(cmd("exit 3", 20_000, 100).outcome, Outcome::Failed);
        assert_eq!(cmd("for /L %i in (0,0,1) do @echo yyyyyyyyyyyyyyyyyyyyyyyyyyyy", 20_000, 1000).outcome, Outcome::Oversized);
        let start = Instant::now();
        assert_eq!(cmd("pause", 300, 1000).outcome, Outcome::TimedOut); // it waits on stdin, which stays open
        assert!(start.elapsed() < Duration::from_secs(10));
        let arguments = ["cmd", "/c", "pause"].map(String::from);
        let heavy = |_: u32| 1 << 30;
        assert_eq!(run_isolated(&arguments, Duration::from_secs(20), 1000, None, 1 << 20, Some(&heavy)).outcome, Outcome::OverMemory);
        let canceled = AtomicBool::new(true);
        assert_eq!(run_isolated(&arguments, Duration::from_secs(20), 1000, Some(&canceled), 0, None).outcome, Outcome::Canceled);
        assert_eq!(run_isolated(&["C:/nonexistent/helper".into()], Duration::from_secs(1), 100, None, 0, None).outcome, Outcome::NoLaunch);
    }
    /// The helper's side of a_confined_helper_takes_what_it_started_with_it, run by it as a process of its own.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn confined_helper() {
        watch_parent_pipe();
        assert!(confine(256 << 20));
        assert!(Vec::<u8>::new().try_reserve_exact(1 << 30).is_err(), "no more than its limit");
        let mut started =
            Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        println!("started={};", started.id());
        let _ = started.wait();
    }
    #[test]
    #[cfg(windows)]
    fn a_confined_helper_takes_what_it_started_with_it() {
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Raw;
            fn WaitForSingleObject(handle: Raw, milliseconds: u32) -> u32;
        }
        let program = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let arguments = [program.as_str(), "isolated::tests::confined_helper", "--exact", "--ignored", "--nocapture"].map(String::from);
        let run = run_isolated(&arguments, Duration::from_secs(8), 4096, None, 0, None);
        let output = String::from_utf8_lossy(&run.output);
        assert_eq!(run.outcome, Outcome::TimedOut, "{output} {}", run.stderr_tail);
        let pid: u32 = output.split_once("started=").and_then(|(_, rest)| rest.split_once(';')).expect("its pid").0.parse().unwrap();
        // SAFETY: plain calls; SYNCHRONIZE. No such process, or one that has ended.
        unsafe {
            let started = OpenProcess(0x0010_0000, 0, pid);
            assert!(started.is_null() || WaitForSingleObject(started, 5000) == 0, "what it started has ended");
        }
    }
    #[cfg(unix)]
    fn sh(script: &str, timeout_ms: u64, max_output: usize) -> Isolated {
        let arguments = ["/bin/sh", "-c", script].map(String::from);
        run_isolated(&arguments, Duration::from_millis(timeout_ms), max_output, None, 0, None)
    }
    #[test]
    #[cfg(unix)]
    fn exited_with_output_and_errors() {
        let run = sh("printf out; printf 'one\\ntwo\\n' >&2", 5000, 100);
        assert_eq!((run.outcome, run.output.as_slice(), run.stderr_tail.as_str()), (Outcome::Exited, &b"out"[..], "one two"));
        assert_eq!(sh("exit 3", 5000, 100).outcome, Outcome::Failed);
    }
    #[test]
    #[cfg(unix)]
    fn stopped_by_time_size_memory_or_request() {
        let start = Instant::now();
        assert_eq!(sh("sleep 5 & wait", 100, 100).outcome, Outcome::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(3), "the group killed, its child too");
        assert_eq!(sh("yes", 5000, 1000).outcome, Outcome::Oversized);
        let arguments = ["/bin/sh", "-c", "sleep 5"].map(String::from);
        let heavy = |_: u32| 1 << 30;
        assert_eq!(run_isolated(&arguments, Duration::from_secs(5), 100, None, 1 << 20, Some(&heavy)).outcome, Outcome::OverMemory);
        let canceled = AtomicBool::new(true);
        assert_eq!(run_isolated(&arguments, Duration::from_secs(5), 100, Some(&canceled), 0, None).outcome, Outcome::Canceled);
        assert_eq!(run_isolated(&["/nonexistent/helper".into()], Duration::from_secs(1), 100, None, 0, None).outcome, Outcome::NoLaunch);
    }
}
