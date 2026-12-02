//! Where the window's place is kept, per OS account, before anyone signs in (D10): the registry
//! on Windows (HKCU\Software\Liminal\Xiu: x, y, w, h, maximised), the XDG state folder on Linux
//! (liminal-xiu/window.toml). `LIMINAL_XIU_STATE` names a folder that is used instead, on either
//! OS, for checks and tests. Everything is behind [`PlaceStore`], with [`MemoryStore`] standing in
//! for tests, so no test writes the user's registry or folders.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::WindowPlace;

/// The environment variable naming a folder that keeps the window's place instead of the OS's
/// own place.
pub const STATE_ENV: &str = "LIMINAL_XIU_STATE";

/// The file the place is kept in, inside a state folder.
pub const STATE_FILE: &str = "window.toml";

/// The registry key (under HKEY_CURRENT_USER) the place is kept in on Windows.
pub const REGISTRY_KEY: &str = r"Software\Liminal\Xiu";

/// Something that keeps the window's place between runs.
pub trait PlaceStore {
    /// The place kept last, or `None` when nothing (readable) is kept.
    fn load(&self) -> io::Result<Option<WindowPlace>>;
    /// Keeps `place`, replacing what was kept.
    fn save(&self, place: &WindowPlace) -> io::Result<()>;
}

/// A store in memory: what tests use, and what Xiu falls back to with nowhere to keep it.
#[derive(Debug, Default)]
pub struct MemoryStore {
    kept: Mutex<Option<WindowPlace>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl PlaceStore for MemoryStore {
    fn load(&self) -> io::Result<Option<WindowPlace>> {
        Ok(*self.kept.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn save(&self, place: &WindowPlace) -> io::Result<()> {
        *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(*place);
        Ok(())
    }
}

/// A store in a folder: `window.toml` there, a few `key = value` lines.
#[derive(Debug, Clone)]
pub struct FolderStore {
    folder: PathBuf,
}

impl FolderStore {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        FolderStore {
            folder: folder.into(),
        }
    }

    pub fn file(&self) -> PathBuf {
        self.folder.join(STATE_FILE)
    }
}

/// The file's text for a place.
pub fn place_to_text(place: &WindowPlace) -> String {
    format!(
        "# Liminal Xiu: where its window was last left (this OS account's)\n\
         x = {}\ny = {}\nw = {}\nh = {}\nmaximised = {}\n",
        place.x, place.y, place.w, place.h, place.maximised
    )
}

/// A place from the file's text; `None` when any of its values is missing or unreadable.
pub fn place_from_text(text: &str) -> Option<WindowPlace> {
    let (mut x, mut y, mut w, mut h, mut maximised) = (None, None, None, None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once('=')?;
        let value = value.trim();
        match key.trim() {
            "x" => x = value.parse::<i32>().ok(),
            "y" => y = value.parse::<i32>().ok(),
            "w" => w = value.parse::<u32>().ok(),
            "h" => h = value.parse::<u32>().ok(),
            "maximised" => maximised = value.parse::<bool>().ok(),
            _ => {}
        }
    }
    Some(WindowPlace {
        x: x?,
        y: y?,
        w: w?,
        h: h?,
        maximised: maximised?,
    })
}

impl PlaceStore for FolderStore {
    fn load(&self) -> io::Result<Option<WindowPlace>> {
        match fs::read_to_string(self.file()) {
            Ok(text) => {
                let place = place_from_text(&text);
                if place.is_none() {
                    log::warn!("{} is unreadable: opening afresh", self.file().display());
                }
                Ok(place)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn save(&self, place: &WindowPlace) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        // written beside, then renamed over: a crash mid-write leaves the old place, not half a file
        let file = self.file();
        let fresh = self.folder.join(format!("{STATE_FILE}.new"));
        fs::write(&fresh, place_to_text(place))?;
        fs::rename(&fresh, &file)
    }
}

/// Where the window's place is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateLocation {
    /// A folder (`LIMINAL_XIU_STATE`, or the XDG state folder's `liminal-xiu`).
    Folder(PathBuf),
    /// HKCU\Software\Liminal\Xiu (Windows).
    Registry,
}

/// Where the place is kept, from the environment (`env` looks a variable up). `None` when there
/// is nowhere (no LIMINAL_XIU_STATE, not Windows, and neither XDG_STATE_HOME nor HOME).
pub fn state_location(env: impl Fn(&str) -> Option<OsString>) -> Option<StateLocation> {
    if let Some(folder) = env(STATE_ENV).filter(|v| !v.is_empty()) {
        return Some(StateLocation::Folder(PathBuf::from(folder)));
    }
    if cfg!(windows) {
        return Some(StateLocation::Registry);
    }
    xdg_state_folder(&env).map(StateLocation::Folder)
}

/// `$XDG_STATE_HOME/liminal-xiu`, or `$HOME/.local/state/liminal-xiu` when XDG_STATE_HOME is
/// unset or not absolute (as the XDG base directory specification says).
pub fn xdg_state_folder(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(xdg) = env("XDG_STATE_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        return Some(xdg.join("liminal-xiu"));
    }
    let home = env("HOME").filter(|v| !v.is_empty())?;
    Some(Path::new(&home).join(".local/state/liminal-xiu"))
}

/// The store for a location (`None`: in memory, so nothing is kept).
pub fn open_store(location: Option<StateLocation>) -> Box<dyn PlaceStore> {
    match location {
        Some(StateLocation::Folder(folder)) => Box::new(FolderStore::new(folder)),
        #[cfg(windows)]
        Some(StateLocation::Registry) => Box::new(registry::RegistryStore),
        #[cfg(not(windows))]
        Some(StateLocation::Registry) => Box::new(MemoryStore::new()),
        None => Box::new(MemoryStore::new()),
    }
}

/// A position (which may be negative) as the DWORD the registry keeps, and back.
pub fn to_dword(value: i32) -> u32 {
    value as u32
}

pub fn from_dword(value: u32) -> i32 {
    value as i32
}

#[cfg(windows)]
mod registry {
    //! HKCU\Software\Liminal\Xiu, one REG_DWORD per value. Never used by tests.
    use super::{PlaceStore, REGISTRY_KEY, from_dword, to_dword};
    use crate::WindowPlace;
    use std::io;
    use std::ptr;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        RRF_RT_REG_DWORD, RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
    };

    pub struct RegistryStore;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn check(code: WIN32_ERROR) -> io::Result<()> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    fn read(name: &str) -> io::Result<Option<u32>> {
        let key = wide(REGISTRY_KEY);
        let name = wide(name);
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: the strings are NUL-terminated UTF-16 and live across the call; `value` and
        // `size` are valid for writes of a DWORD.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&mut value as *mut u32).cast(),
                &mut size,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(code).map(|()| Some(value))
    }

    impl PlaceStore for RegistryStore {
        fn load(&self) -> io::Result<Option<WindowPlace>> {
            let (Some(x), Some(y), Some(w), Some(h), Some(m)) = (
                read("x")?,
                read("y")?,
                read("w")?,
                read("h")?,
                read("maximised")?,
            ) else {
                return Ok(None);
            };
            Ok(Some(WindowPlace {
                x: from_dword(x),
                y: from_dword(y),
                w,
                h,
                maximised: m != 0,
            }))
        }

        fn save(&self, place: &WindowPlace) -> io::Result<()> {
            let key_name = wide(REGISTRY_KEY);
            let mut key: HKEY = ptr::null_mut();
            // SAFETY: the key name is NUL-terminated UTF-16; `key` receives the opened handle.
            check(unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    key_name.as_ptr(),
                    0,
                    ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_READ | KEY_WRITE,
                    ptr::null(),
                    &mut key,
                    ptr::null_mut(),
                )
            })?;
            let values = [
                ("x", to_dword(place.x)),
                ("y", to_dword(place.y)),
                ("w", place.w),
                ("h", place.h),
                ("maximised", u32::from(place.maximised)),
            ];
            let mut result = Ok(());
            for (name, value) in values {
                let name = wide(name);
                let bytes = value.to_le_bytes();
                // SAFETY: `key` is open for writing; the name is NUL-terminated; the data is the
                // four bytes of a DWORD.
                let code = unsafe {
                    RegSetValueExW(
                        key,
                        name.as_ptr(),
                        0,
                        REG_DWORD,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                    )
                };
                if let Err(e) = check(code) {
                    result = Err(e);
                    break;
                }
            }
            // SAFETY: `key` was opened above and is closed once.
            unsafe { RegCloseKey(key) };
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn place() -> WindowPlace {
        WindowPlace {
            x: -1500,
            y: 42,
            w: 1280,
            h: 800,
            maximised: true,
        }
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |k| map.get(k).cloned()
    }

    /// A fresh folder under the system's temp folder, removed when dropped.
    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "xiu-state-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&path);
            TempFolder(path)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_memory_store_keeps_a_place_and_gives_it_back() {
        let store = MemoryStore::new();
        assert_eq!(store.load().unwrap(), None);
        store.save(&place()).unwrap();
        assert_eq!(store.load().unwrap(), Some(place()));
        let moved = WindowPlace {
            x: 3,
            maximised: false,
            ..place()
        };
        store.save(&moved).unwrap();
        assert_eq!(store.load().unwrap(), Some(moved));
    }

    #[test]
    fn liminal_xiu_state_names_the_folder_the_place_is_kept_in() {
        let temp = TempFolder::new();
        let env = env_of(&[
            (STATE_ENV, temp.0.to_str().unwrap()),
            ("XDG_STATE_HOME", "/elsewhere"),
            ("HOME", "/home/someone"),
        ]);
        let location = state_location(env);
        assert_eq!(location, Some(StateLocation::Folder(temp.0.clone())));
        let store = open_store(location);
        assert_eq!(store.load().unwrap(), None, "nothing kept yet");
        store.save(&place()).unwrap();
        assert!(temp.0.join(STATE_FILE).is_file());
        // a new store on the same folder (the next run) finds it
        let again = open_store(state_location(env_of(&[(
            STATE_ENV,
            temp.0.to_str().unwrap(),
        )])));
        assert_eq!(again.load().unwrap(), Some(place()));
        assert!(!temp.0.join("window.toml.new").exists());
    }

    #[test]
    fn without_liminal_xiu_state_the_os_place_is_used() {
        let env = env_of(&[("XDG_STATE_HOME", "/xdg/state"), ("HOME", "/home/someone")]);
        if cfg!(windows) {
            assert_eq!(state_location(env), Some(StateLocation::Registry));
        } else {
            assert_eq!(
                state_location(env),
                Some(StateLocation::Folder(PathBuf::from(
                    "/xdg/state/liminal-xiu"
                )))
            );
        }
        // an empty LIMINAL_XIU_STATE is as good as none
        let empty = env_of(&[(STATE_ENV, ""), ("HOME", "/home/someone")]);
        assert_ne!(
            state_location(empty),
            Some(StateLocation::Folder("".into()))
        );
    }

    #[cfg(unix)] // "/xdg/state" is not an absolute path on Windows, where XDG is not used
    #[test]
    fn the_xdg_state_folder_follows_the_specification() {
        let xdg = env_of(&[("XDG_STATE_HOME", "/xdg/state"), ("HOME", "/home/someone")]);
        assert_eq!(
            xdg_state_folder(&xdg),
            Some(PathBuf::from("/xdg/state/liminal-xiu"))
        );
        // a relative XDG_STATE_HOME is ignored
        let relative = env_of(&[("XDG_STATE_HOME", "state"), ("HOME", "/home/someone")]);
        assert_eq!(
            xdg_state_folder(&relative),
            Some(Path::new("/home/someone").join(".local/state/liminal-xiu"))
        );
        assert_eq!(xdg_state_folder(&env_of(&[])), None);
    }

    #[test]
    fn the_file_round_trips_and_refuses_a_half_written_one() {
        let text = place_to_text(&place());
        assert!(text.contains("x = -1500") && text.contains("maximised = true"));
        assert_eq!(place_from_text(&text), Some(place()));
        assert_eq!(place_from_text("x = 1\ny = 2\nw = 3\n"), None);
        assert_eq!(
            place_from_text("x = 1\ny = 2\nw = -3\nh = 4\nmaximised = false"),
            None
        );
    }

    #[test]
    fn an_unreadable_file_opens_afresh() {
        let temp = TempFolder::new();
        fs::create_dir_all(&temp.0).unwrap();
        fs::write(temp.0.join(STATE_FILE), "garbage").unwrap();
        assert_eq!(FolderStore::new(&temp.0).load().unwrap(), None);
    }

    #[test]
    fn a_negative_position_survives_the_registrys_dword() {
        for v in [-32000, -1, 0, 1, 1920, i32::MIN, i32::MAX] {
            assert_eq!(from_dword(to_dword(v)), v);
        }
    }

    #[test]
    fn nowhere_to_keep_it_falls_back_to_memory() {
        let store = open_store(None);
        store.save(&place()).unwrap();
        assert_eq!(store.load().unwrap(), Some(place()));
    }
}
