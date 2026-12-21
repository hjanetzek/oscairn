// SPDX-License-Identifier: AGPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

pub fn install() {
    imp::install();
}

pub fn stopped() -> bool {
    STOP.load(Ordering::Acquire)
}

#[cfg(unix)]
mod imp {
    use super::STOP;
    use std::sync::atomic::Ordering;

    extern "C" fn stop(_: libc::c_int) {
        STOP.store(true, Ordering::Release);
    }

    pub fn install() {
        // SAFETY: `sigaction` is a C POD structure, zero is a valid initial
        // value, and the process keeps this handler and its static flag alive.
        // No SA_RESTART is set, matching the C++ monitor's interruptible wait.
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
    use super::STOP;
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT};

    unsafe extern "system" fn stop(event: u32) -> i32 {
        if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
            STOP.store(true, Ordering::Release);
            1
        } else {
            0
        }
    }

    pub fn install() {
        // SAFETY: `stop` has the console handler ABI and remains valid for the
        // process lifetime; the atomic flag needs no console locks.
        unsafe {
            SetConsoleCtrlHandler(Some(stop), 1);
        }
    }
}
