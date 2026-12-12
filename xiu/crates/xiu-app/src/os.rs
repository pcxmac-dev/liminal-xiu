//! What the window asks of the OS beyond winit: the OS's frame at a monitor's DPI, keeping the
//! window off the screen while it is shown to the OS (Windows' DWM cloak), and what a double click
//! is (0.22.7). Elsewhere the first two are not there: the frame is scaled from the one measured,
//! and the window stays hidden instead; a double click is Windows' default.

use winit::window::Window;
use xiu_core::Frame;
use xiu_core::controls::DoubleClick;

/// The identity of the foreground job. A lost or newly readable snapshot is a
/// change too. Tests supply a sequence of identities without touching a process.
pub(crate) trait ForegroundProbe {
    fn sample(&self, session: &xiu_pty::session::Session) -> Option<Vec<u32>>;
}

pub(crate) struct SystemForeground;

#[cfg(any(target_os = "linux", test))]
fn foreground_group(read: impl FnOnce() -> std::io::Result<Vec<u8>>) -> Option<Vec<u32>> {
    let stat = xiu_pty::procs::stat_of(&read().ok()?)?;
    u32::try_from(stat.tpgid)
        .ok()
        .filter(|&id| id > 0)
        .map(|id| vec![id])
}

impl ForegroundProbe for SystemForeground {
    #[cfg(target_os = "linux")]
    fn sample(&self, session: &xiu_pty::session::Session) -> Option<Vec<u32>> {
        let pid = session.pid();
        foreground_group(|| std::fs::read(format!("/proc/{pid}/stat")))
    }

    #[cfg(windows)]
    fn sample(&self, session: &xiu_pty::session::Session) -> Option<Vec<u32>> {
        let mut ids: Vec<_> = session.running()?.into_iter().map(|p| p.pid).collect();
        ids.sort_unstable();
        ids.dedup();
        Some(ids)
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn sample(&self, _: &xiu_pty::session::Session) -> Option<Vec<u32>> {
        None
    }
}

pub(crate) fn bell_attention(window: &Window) {
    window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
}

#[cfg(test)]
#[test]
fn the_linux_probe_reads_the_foreground_group_from_the_shell_stat() {
    let read = || Ok(b"71 (name with ) here) S 12 71 71 7 89".to_vec());
    assert_eq!(foreground_group(read), Some(vec![89]));
    assert_eq!(
        foreground_group(|| Ok(b"71 (sh) S 12 71 71 7 -1".to_vec())),
        None
    );
    assert_eq!(
        foreground_group(|| Err(std::io::ErrorKind::NotFound.into())),
        None
    );
}

#[cfg(windows)]
fn hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as windows_sys::Win32::Foundation::HWND),
        _ => None,
    }
}

/// The frame (outer less inner size) this window has at `scale`, as Windows computes it for its
/// styles at that DPI (AdjustWindowRectExForDpi). `None` when it cannot be asked.
#[cfg(windows)]
pub fn frame_at(window: &Window, scale: f64) -> Option<Frame> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GWL_STYLE, GetWindowLongW};

    let hwnd = hwnd(window)?;
    // SAFETY: `hwnd` is this window's, alive while `window` is.
    let (style, ex_style) = unsafe {
        (
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        )
    };
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let dpi = xiu_core::geometry::dpi_of(scale);
    // SAFETY: `rect` is valid for reads and writes of a RECT.
    let ok = unsafe { AdjustWindowRectExForDpi(&mut rect, style, 0, ex_style, dpi) };
    (ok != 0).then(|| Frame {
        w: (rect.right - rect.left).max(0) as u32,
        h: (rect.bottom - rect.top).max(0) as u32,
    })
}

#[cfg(not(windows))]
pub fn frame_at(_window: &Window, _scale: f64) -> Option<Frame> {
    None
}

/// Cloaks the window (shown to the OS, not drawn on the screen) or uncloaks it. Whether it worked.
#[cfg(windows)]
pub fn set_cloaked(window: &Window, cloaked: bool) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};

    let Some(hwnd) = hwnd(window) else {
        return false;
    };
    let value: i32 = cloaked.into();
    // SAFETY: `hwnd` is this window's; the attribute's value is a BOOL, four bytes.
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK as u32,
            (&value as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    };
    if result < 0 {
        log::warn!(
            "the window could not be {}cloaked (0x{result:08x})",
            if cloaked { "" } else { "un" }
        );
    }
    result >= 0
}

#[cfg(not(windows))]
pub fn set_cloaked(_window: &Window, _cloaked: bool) -> bool {
    false
}

/// Whether the window is maximised now, as the OS has it. On Windows winit's own flag follows
/// WM_SIZE, which comes after the move to the maximised place (WM_WINDOWPOSCHANGED, winit's
/// Moved): read then, it would take the maximised rectangle for a normal place. IsZoomed reads
/// the window's style, set before it moves.
#[cfg(windows)]
pub fn is_maximised(window: &Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;
    match hwnd(window) {
        // SAFETY: `hwnd` is this window's, alive while `window` is.
        Some(hwnd) => unsafe { IsZoomed(hwnd) != 0 },
        None => window.is_maximized(),
    }
}

#[cfg(not(windows))]
pub fn is_maximised(window: &Window) -> bool {
    window.is_maximized()
}

/// The CPU time this process has used so far, in user and kernel mode, all its threads (for
/// `--bench`): GetProcessTimes.
#[cfg(windows)]
pub fn process_cpu_time() -> Option<std::time::Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let zero = || FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    // SAFETY: the current process's pseudo handle, and four FILETIMEs valid for writes.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    // FILETIMEs count 100 ns
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(std::time::Duration::from_nanos(
        (ticks(kernel) + ticks(user)) * 100,
    ))
}

/// Not asked elsewhere yet: a bench there gives frame times only.
#[cfg(not(windows))]
pub fn process_cpu_time() -> Option<std::time::Duration> {
    None
}

/// What a double click is on this computer (0.22.7, the top strip): Windows' own setting
/// (GetDoubleClickTime, and SM_CXDOUBLECLK and SM_CYDOUBLECLK at 96 DPI, logical pixels); Xiu's
/// defaults for what cannot be read (`DoubleClick::from_os`).
#[cfg(windows)]
pub fn double_click() -> DoubleClick {
    use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SM_CXDOUBLECLK, SM_CYDOUBLECLK};

    // SAFETY: each reads a system setting and takes no pointer.
    let (ms, width, height) = unsafe {
        (
            GetDoubleClickTime(),
            GetSystemMetricsForDpi(SM_CXDOUBLECLK, 96),
            GetSystemMetricsForDpi(SM_CYDOUBLECLK, 96),
        )
    };
    DoubleClick::from_os(ms, width, height)
}

/// Xiu's defaults elsewhere (Windows' own).
#[cfg(not(windows))]
pub fn double_click() -> DoubleClick {
    DoubleClick::default()
}

#[cfg(all(test, windows))]
mod tests {
    use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SM_CXDOUBLECLK, SM_CYDOUBLECLK};

    /// The double click on the top strip is this computer's: its time, and its rectangle's width
    /// and height each from its own setting (read here the same way, at 96 DPI).
    #[test]
    fn a_double_click_is_windows_own_setting() {
        let d = super::double_click();
        // SAFETY: each reads a system setting and takes no pointer.
        let (ms, cx, cy) = unsafe {
            (
                GetDoubleClickTime(),
                GetSystemMetricsForDpi(SM_CXDOUBLECLK, 96),
                GetSystemMetricsForDpi(SM_CYDOUBLECLK, 96),
            )
        };
        assert!(ms > 0 && cx > 0 && cy > 0, "{ms} {cx} {cy}");
        assert_eq!(
            (d.ms, d.px, d.py),
            (f64::from(ms), f64::from(cx), f64::from(cy))
        );
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum EndMsg {
    Allow,
    Finish,
    Ignore,
    Forward,
}

#[cfg(any(windows, test))]
fn end_session_message(msg: u32, wparam: usize) -> EndMsg {
    match (msg, wparam) {
        (0x11, _) => EndMsg::Allow, // WM_QUERYENDSESSION never interrupts or vetoes
        (0x16, 0) => EndMsg::Ignore,
        (0x16, _) => EndMsg::Finish, // WM_ENDSESSION, after every query was accepted
        _ => EndMsg::Forward,
    }
}

#[cfg(windows)]
pub(crate) use subclass::EndSubclass;

#[cfg(windows)]
mod subclass {
    use super::{EndMsg, end_session_message, hwnd};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use winit::window::Window;

    // Each instance owns a window on this UI thread. The callback never borrows
    // the application handler, including if a message nests during placement IO.
    type Hook = Rc<dyn Fn()>;
    thread_local! { static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) }; }

    unsafe extern "system" fn procedure(
        window: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        match end_session_message(msg, wparam) {
            EndMsg::Allow => 1,
            EndMsg::Ignore => 0,
            EndMsg::Finish => {
                if let Some(hook) = HOOK.with(|h| h.borrow().clone()) {
                    hook();
                }
                0
            }
            // SAFETY: unhandled messages must pass down the window's subclass chain.
            EndMsg::Forward => unsafe { DefSubclassProc(window, msg, wparam, lparam) },
        }
    }

    pub(crate) struct EndSubclass(Arc<Window>);
    impl EndSubclass {
        pub(crate) fn install(
            window: &Arc<Window>,
            hook: impl Fn() + 'static,
        ) -> std::io::Result<Self> {
            let handle = hwnd(window).ok_or(std::io::ErrorKind::NotFound)?;
            // SAFETY: installed and removed on the window's thread. The hook owns
            // its state; Windows receives no borrowed Rust pointers.
            if unsafe { SetWindowSubclass(handle, Some(procedure), 1, 0) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            HOOK.with(|h| h.replace(Some(Rc::new(hook))));
            Ok(Self(window.clone()))
        }
    }

    impl Drop for EndSubclass {
        fn drop(&mut self) {
            if let Some(window) = hwnd(&self.0) {
                // SAFETY: this guard still owns the window and uses the install's id/procedure.
                unsafe { RemoveWindowSubclass(window, Some(procedure), 1) };
            }
            HOOK.with(|h| h.replace(None));
        }
    }
}

#[cfg(any(test, unix))]
fn pipe_to_wake(mut reader: impl std::io::Read, send: impl FnOnce(xiu_core::wake::UserEvent)) {
    let mut byte = [0];
    loop {
        match reader.read(&mut byte) {
            Ok(1) if byte == [1] => return send(xiu_core::wake::UserEvent::EndSession),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            _ => return,
        }
    }
}

#[cfg(unix)]
pub(crate) mod sigterm {
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    use xiu_core::wake::WakeSender;

    // An already-dispatched handler may run during teardown. Keep the two
    // endpoints valid until process exit: a recycled fd must never be written.
    static PIPE: OnceLock<(File, File)> = OnceLock::new();
    static WRITE: AtomicI32 = AtomicI32::new(-1);
    static RECEIVED: AtomicBool = AtomicBool::new(false);

    extern "C" fn on_term(_: libc::c_int) {
        RECEIVED.store(true, Ordering::Release);
        // SAFETY: the fd is retained for process lifetime; write end is nonblocking.
        unsafe { libc::write(WRITE.load(Ordering::Relaxed), [1_u8].as_ptr().cast(), 1) };
    }

    fn pipe() -> io::Result<(File, File)> {
        let mut fds: [RawFd; 2] = [-1; 2];
        #[cfg(target_os = "linux")]
        // SAFETY: room for both descriptors.
        let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
        #[cfg(not(target_os = "linux"))]
        // SAFETY: platforms without pipe2 must set CLOEXEC separately.
        let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: ownership of both newly created descriptors transfers once.
        let pair = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
        #[cfg(not(target_os = "linux"))]
        for fd in fds {
            if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        // Only the signal handler writes; a full pipe already has a wake pending.
        if unsafe { libc::fcntl(fds[1], libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pair)
    }

    pub(crate) struct Bridge {
        old: libc::sigaction,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    pub(crate) fn install<P: Send + Sync + 'static>(wakes: WakeSender<P>) -> io::Result<Bridge> {
        if PIPE.get().is_none() {
            let pair = pipe()?;
            let _ = PIPE.set(pair);
        }
        let (reader, writer) = PIPE.get().unwrap();
        WRITE.store(writer.as_raw_fd(), Ordering::Relaxed);
        RECEIVED.store(false, Ordering::Relaxed);
        // SAFETY: initialise the entire struct including its otherwise unused fields.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = on_term as extern "C" fn(libc::c_int) as libc::sighandler_t;
        unsafe { libc::sigemptyset(&mut action.sa_mask) };
        let mut old = std::mem::MaybeUninit::uninit();
        if unsafe { libc::sigaction(libc::SIGTERM, &action, old.as_mut_ptr()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful sigaction wrote the previous handler.
        let mut bridge = Bridge {
            old: unsafe { old.assume_init() },
            worker: None,
        };
        bridge.worker = Some(
            std::thread::Builder::new()
                .name("xiu-signals".into())
                .spawn(move || {
                    super::pipe_to_wake(reader, |event| {
                        if RECEIVED.load(Ordering::Acquire) {
                            wakes.send(event);
                        }
                    });
                })?,
        );
        Ok(bridge)
    }

    impl Drop for Bridge {
        fn drop(&mut self) {
            // SAFETY: restore exactly the previous action, with no changes to the
            // signal mask. Wake a reader that would otherwise outlive the loop.
            unsafe { libc::sigaction(libc::SIGTERM, &self.old, std::ptr::null_mut()) };
            if let Some(worker) = self.worker.take() {
                unsafe { libc::write(WRITE.load(Ordering::Relaxed), [0_u8].as_ptr().cast(), 1) };
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
#[test]
fn query_always_allows_only_a_committed_end_runs_the_planner() {
    use EndMsg::*;
    for (msg, w, expected) in [
        (0x11, 0, Allow),
        (0x11, 1, Allow),
        (0x16, 0, Ignore),
        (0x16, 1, Finish),
        (0x10, 1, Forward),
    ] {
        assert_eq!(end_session_message(msg, w), expected);
    }
}

#[cfg(test)]
#[test]
fn pipe_bytes_wake_the_event_loop_without_installing_a_signal_handler() {
    use std::io::Write;
    for byte in [0, 1] {
        let (read, mut write) = std::io::pipe().unwrap();
        write.write_all(&[byte]).unwrap();
        let mut got = None;
        pipe_to_wake(read, |event| got = Some(event));
        assert_eq!(
            got,
            (byte == 1).then_some(xiu_core::wake::UserEvent::EndSession)
        );
    }
}
