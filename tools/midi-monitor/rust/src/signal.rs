// SPDX-License-Identifier: AGPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(any(windows, test))]
/// Whether a Ctrl-C/CTRL_BREAK handler has requested the wait to end.
pub fn stopped() -> bool {
    STOP.load(Ordering::SeqCst)
}

pub fn install() {
    STOP.store(false, Ordering::SeqCst);
    imp::install();
}

#[cfg(unix)]
mod imp {
    extern "C" fn stop(_: libc::c_int) {
        super::STOP.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn install() {
        // SAFETY: `sigaction` is a C POD structure, zero is a valid initial
        // value, and the process keeps this handler alive. No SA_RESTART is
        // set, matching the C++ monitor's interruptible Enter wait.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = stop as *const () as usize;
            action.sa_flags = 0;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
        }
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::System::Console::{
        SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT,
    };

    unsafe extern "system" fn stop(event: u32) -> i32 {
        if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
            super::STOP.store(true, std::sync::atomic::Ordering::SeqCst);
            1
        } else {
            0
        }
    }

    pub fn install() {
        // SAFETY: `stop` has the console handler ABI and remains valid for the
        // process lifetime; the handler takes no console locks.
        unsafe {
            SetConsoleCtrlHandler(Some(stop), 1);
        }
    }
}
