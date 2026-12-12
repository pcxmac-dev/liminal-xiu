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
