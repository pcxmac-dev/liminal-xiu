//! Asked to stop (design §14: "a pty host does the same on `CTRL_SHUTDOWN_EVENT` or SIGTERM"): the handler only
//! raises a flag; the stream's loop interrupts the shell and closes it as far as the time allows, never blocking the
//! system's shutdown.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Not asked to stop.
pub const RUN: u8 = 0;
/// SIGTERM (Linux): the close takes its usual time (§14's 10 s after Ctrl+C).
#[cfg_attr(not(any(unix, test)), allow(dead_code))]
pub const STOP_TERM: u8 = 1;
/// The console's close, sign-out or shutdown (Windows): about 4.5 s before Windows ends the process, so a shorter
/// wait after Ctrl+C (review m9).
pub const STOP_CONSOLE: u8 = 2;

/// Raised by SIGTERM (Linux) or the console's close, sign-out or shutdown (Windows): [`STOP_TERM`] or
/// [`STOP_CONSOLE`].
pub static STOP: AtomicU8 = AtomicU8::new(RUN);
/// Raised once the stream's loop has finished, so a Windows handler can return.
pub static DONE: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_term(_: libc::c_int) {
    // async-signal-safe: one atomic store
    STOP.store(STOP_TERM, Ordering::Release);
}

/// Installs the handlers.
pub fn install() {
    #[cfg(unix)]
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            on_term as extern "C" fn(libc::c_int) as libc::sighandler_t,
        );
    }
    #[cfg(windows)]
    // SAFETY: a handler with the signature Windows calls.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1);
    }
}

#[cfg(windows)]
unsafe extern "system" fn on_ctrl(kind: u32) -> windows_sys::core::BOOL {
    use windows_sys::Win32::System::Console::{
        CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
    };
    if matches!(
        kind,
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        STOP.store(STOP_CONSOLE, Ordering::Release);
        // Windows ends the process when this returns: wait for the loop, a little under its 5 s
        for _ in 0..90 {
            if DONE.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    1 // handled: Ctrl+C and Ctrl+Break are the shell's, not the host's
}

/// The loop is done.
pub fn done() {
    DONE.store(true, Ordering::Release);
}
