//! What the window asks of the OS beyond winit: the OS's frame at a monitor's DPI, and keeping
//! the window off the screen while it is shown to the OS (Windows' DWM cloak). Elsewhere neither
//! is there: the frame is scaled from the one measured, and the window stays hidden instead.

use winit::window::Window;
use xiu_core::Frame;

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
