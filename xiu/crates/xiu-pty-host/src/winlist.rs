//! The visible top-level windows, by class and process, before, during and after each session: C1 passes only if
//! no console window appeared (design §16.2, against "Windows Terminal pops a window for a console child of a
//! console-less process"). A [`Watch`] lists them every 50 ms while the session runs, so a window that lives only
//! as long as the session (a console of its own, a hand-off to Windows Terminal, an error dialog) is seen; one that
//! shows for less than 50 ms can still be missed. Titles are never read.

/// A visible top-level window.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Window {
    pub handle: isize,
    pub pid: u32,
    pub class: String,
}

/// Adds to `seen` each window of `now` that was in neither `before` nor `seen`: what appeared at any listing stays
/// seen, even when it was gone by the next.
pub fn note_new(seen: &mut Vec<Window>, before: &[Window], now: &[Window]) {
    for w in now {
        let known = |list: &[Window]| list.iter().any(|b| b.handle == w.handle);
        if !known(before) && !known(seen) {
            seen.push(w.clone());
        }
    }
}

/// The windows listed every [`WATCH_EVERY`] while a session runs, on a thread of its own that reads only.
#[cfg(windows)]
pub struct Watch {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<Vec<Window>>>,
}

/// How often a [`Watch`] lists the windows.
pub const WATCH_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

#[cfg(windows)]
impl Watch {
    /// Starts listing; `before` is the listing made before the session started.
    pub fn start(before: Vec<Window>) -> std::io::Result<Watch> {
        use std::sync::atomic::Ordering;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("xiu-pty-windows".into())
            .spawn(move || {
                let mut seen = Vec::new();
                while !s.load(Ordering::Acquire) {
                    note_new(&mut seen, &before, &visible());
                    std::thread::sleep(WATCH_EVERY);
                }
                note_new(&mut seen, &before, &visible());
                seen
            })?;
        Ok(Watch {
            stop,
            thread: Some(thread),
        })
    }

    /// Stops listing (after one last listing): every window that appeared while it watched.
    pub fn stop(mut self) -> Vec<Window> {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        let thread = self.thread.take();
        thread.and_then(|t| t.join().ok()).unwrap_or_default()
    }
}

#[cfg(windows)]
impl Drop for Watch {
    /// A watch left behind (a session that ended in an error) stops listing.
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
    }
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
        let mut new = Vec::new();
        note_new(&mut new, &before, &after);
        assert_eq!(new, [w(3, "ConsoleWindowClass")]);
        assert!(is_console_class(&new[0].class));
        assert!(is_console_class("PseudoConsoleWindow") && !is_console_class("#32770"));
    }

    /// M7: a window that showed while the session ran and was gone by its end is still counted.
    #[test]
    fn a_window_seen_during_the_session_stays_seen_after_it_closes() {
        let before = [w(1, "Shell_TrayWnd")];
        let mut seen = Vec::new();
        note_new(
            &mut seen,
            &before,
            &[w(1, "Shell_TrayWnd"), w(5, "ConsoleWindowClass")],
        );
        note_new(&mut seen, &before, &[w(1, "Shell_TrayWnd")]); // gone again
        note_new(&mut seen, &before, &[w(1, "Shell_TrayWnd")]); // the session's end
        assert_eq!(seen, [w(5, "ConsoleWindowClass")]);
    }

    #[cfg(windows)]
    #[test]
    fn a_watch_lists_and_stops_without_starting_anything_but_its_thread() {
        let watch = Watch::start(visible()).unwrap();
        let _ = watch.stop();
    }

    #[cfg(windows)]
    #[test]
    fn listing_the_windows_reads_without_starting_anything() {
        // a desktop session has at least the taskbar; a service session (CI) may have none: either reads cleanly
        let list = visible();
        assert!(list.windows(2).all(|p| p[0] <= p[1]));
    }
}
