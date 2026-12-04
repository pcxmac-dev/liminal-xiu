//! A message the user sees without a console: a native message box on Windows; on Linux (next
//! week's window) standard error for now.

#[cfg(windows)]
pub fn error(caption: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let (text, caption) = (wide(text), wide(caption));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call; no owner window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
pub fn error(caption: &str, text: &str) {
    eprintln!("{} {caption}: {text}", xiu_core::stamp::prefix("xiu")); // stamped, as the log's lines (0.22.9)
}
