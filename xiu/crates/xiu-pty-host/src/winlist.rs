//! The visible top-level windows, by class and process, before and after each session: C1 passes only if no
//! console window appeared (design §16.2, against "Windows Terminal pops a window for a console child of a
//! console-less process"). Titles are never read.

/// A visible top-level window.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Window {
    pub handle: isize,
    pub pid: u32,
    pub class: String,
}

/// The windows in `after` that were not in `before`.
pub fn appeared(before: &[Window], after: &[Window]) -> Vec<Window> {
    after
        .iter()
        .filter(|w| !before.iter().any(|b| b.handle == w.handle))
        .cloned()
        .collect()
}

/// Whether a window's class is a console's: conhost's, OpenConsole's or the pseudoconsole's own.
pub fn is_console_class(class: &str) -> bool {
    matches!(
        class,
        "ConsoleWindowClass" | "PseudoConsoleWindow" | "CASCADIA_HOSTING_WINDOW_CLASS"
    )
}

/// The visible top-level windows now.
#[cfg(windows)]
pub fn visible() -> Vec<Window> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible,
    };

    unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> i32 {
        // SAFETY: `list` is the Vec passed below, alive for the enumeration; `hwnd` is the window enumerated.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let mut buf = [0u16; 256];
            let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            let list = &mut *(list as *mut Vec<Window>);
            list.push(Window {
                handle: hwnd as isize,
                pid,
                class: String::from_utf16_lossy(&buf[..n]),
            });
        }
        1
    }

    let mut list: Vec<Window> = Vec::new();
    // SAFETY: the callback only pushes onto `list`, which outlives the call.
    unsafe { EnumWindows(Some(each), &mut list as *mut Vec<Window> as LPARAM) };
    list.sort();
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(handle: isize, class: &str) -> Window {
        Window {
            handle,
            pid: 1,
            class: class.into(),
        }
    }

    #[test]
    fn only_new_windows_are_listed_and_consoles_are_told_by_their_class() {
        let before = [w(1, "Chrome_WidgetWin_1"), w(2, "Shell_TrayWnd")];
        let after = [
            w(2, "Shell_TrayWnd"),
            w(3, "ConsoleWindowClass"),
            w(1, "Chrome_WidgetWin_1"),
        ];
        let new = appeared(&before, &after);
        assert_eq!(new, [w(3, "ConsoleWindowClass")]);
        assert!(is_console_class(&new[0].class));
        assert!(is_console_class("PseudoConsoleWindow") && !is_console_class("#32770"));
    }

    #[cfg(windows)]
    #[test]
    fn listing_the_windows_reads_without_starting_anything() {
        // a desktop session has at least the taskbar; a service session (CI) may have none: either reads cleanly
        let list = visible();
        assert!(list.windows(2).all(|p| p[0] <= p[1]));
    }
}
