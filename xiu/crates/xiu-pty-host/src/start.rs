//! The pty host's own profiles, on its own system (design §4.4: "it resolves the profile itself, on its own system,
//! from its own list"); the client names a profile, never a program or a command line.
//!
//! - **Linux** (WSL Ubuntu included): `login`, the account's login shell (§10.1) in a Unix pty, with Xiu's own
//!   environment (§4.3), in the passwd entry's home or the hello's folder ("New tab here").
//! - **Windows** (for a browser's terminal later, §13): the profiles of `xiu_pty::resolve` through Windows' own ConPTY,
//!   each by its full path, with allowlisted settings from the account.

use crate::stream::{Started, Starter};
use xiu_pty::Size;

/// A folder from a hello, used only when it is absolute and is a folder here; otherwise the profile's own.
fn usable_folder(folder: Option<&str>) -> Option<std::path::PathBuf> {
    let f = std::path::PathBuf::from(folder?);
    (f.is_absolute() && f.is_dir()).then_some(f)
}

/// A start's failure in words. std changes to the start folder before the shell's own `exec`, and a folder gone by
/// then fails as "not found", which would name the shell (review m8): the folder is checked again and named.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn start_failed(
    e: &std::io::Error,
    cwd: &std::path::Path,
    is_dir: impl Fn(&std::path::Path) -> bool,
) -> String {
    if e.kind() == std::io::ErrorKind::NotFound && !is_dir(cwd) {
        format!("the start folder {} is not there", cwd.display())
    } else {
        e.to_string()
    }
}

/// What still runs besides the idle shell, for `busy`.
fn busy_of(pty: std::sync::Arc<dyn xiu_pty::Pty>) -> Box<dyn Fn() -> Option<Vec<String>> + Send> {
    let pid = pty.pid();
    Box::new(move || xiu_pty::running::besides_shell(pty.running().as_deref(), pid))
}

#[cfg(target_os = "linux")]
pub struct System {
    pub version: String,
}

#[cfg(target_os = "linux")]
impl Starter for System {
    fn profile(&self, name: &str) -> Option<String> {
        xiu_pty::shell::linux_profile(name).map(String::from)
    }

    fn start(&self, name: &str, size: Size, folder: Option<&str>) -> Result<Started, String> {
        xiu_core::Deployment::current()
            .require_desktop()
            .map_err(|e| e.to_string())?;
        self.profile(name).ok_or("an unknown profile")?;
        let sh = xiu_pty::shell::login_shell(&xiu_pty::shell::SystemAccount, None);
        let source = xiu_pty::env::unix_source();
        let add = xiu_pty::env::Additions {
            version: self.version.clone(),
            socket: None,
            tab: None,
        };
        let cwd: std::path::PathBuf =
            usable_folder(folder).unwrap_or_else(|| sh.home.clone().into());
        let start = xiu_pty::linux::Start {
            program: sh.program.clone(),
            arg0: sh.arg0,
            args: Vec::new(),
            cwd: Some(cwd.clone()),
            env: xiu_pty::env::unix_vars(&source, &add),
            size,
        };
        let spawned = xiu_pty::linux::spawn(&start)
            .map_err(|e| start_failed(&e, &cwd, |p: &std::path::Path| p.is_dir()))?;
        Ok(Started {
            busy: busy_of(spawned.pty().clone()),
            spawned,
            program: sh.program,
            arg_count: 0,
        })
    }
}

#[cfg(windows)]
pub struct System {
    pub version: String,
}

#[cfg(windows)]
fn display_name(p: xiu_pty::resolve::Profile) -> &'static str {
    use xiu_pty::resolve::Profile;
    match p {
        Profile::WindowsPowerShell => "Windows PowerShell",
        Profile::Cmd => "Command Prompt",
        Profile::Pwsh => "PowerShell 7",
        Profile::Wsl => "WSL",
        Profile::Ssh => "ssh",
    }
}

#[cfg(windows)]
impl Starter for System {
    fn profile(&self, name: &str) -> Option<String> {
        xiu_pty::resolve::Profile::named(name).map(|p| display_name(p).to_string())
    }

    fn start(&self, name: &str, size: Size, folder: Option<&str>) -> Result<Started, String> {
        use xiu_pty::windows::{self as conpty, Api, Flags, Start, SystemProbe};
        xiu_core::Deployment::current()
            .require_desktop()
            .map_err(|e| e.to_string())?;
        let profile = xiu_pty::resolve::Profile::named(name).ok_or("an unknown profile")?;
        let program =
            xiu_pty::resolve::program(profile, &SystemProbe).map_err(|e| format!("{name}: {e}"))?;
        let source =
            conpty::account_environment().map_err(|e| format!("the account's environment: {e}"))?;
        let add = xiu_pty::env::Additions {
            version: self.version.clone(),
            socket: None,
            tab: None,
        };
        let vars = xiu_pty::env::child_vars(&source, &add);
        let home = xiu_pty::env::lookup(&vars, "USERPROFILE").map(std::path::PathBuf::from);
        let start = Start {
            program: program.clone(),
            args: Vec::new(),
            cwd: usable_folder(folder).or(home),
            env: xiu_pty::env::windows_block(&vars),
            size,
            flags: Flags::tab(),
        };
        let spawned = conpty::spawn(&Api::inbox(), &start).map_err(|e| format!("{name}: {e}"))?;
        Ok(Started {
            busy: busy_of(spawned.pty().clone()),
            spawned,
            program,
            arg_count: 0,
        })
    }
}

/// Elsewhere (no pty layer yet): no profile at all.
#[cfg(not(any(windows, target_os = "linux")))]
pub struct System {
    pub version: String,
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Starter for System {
    fn profile(&self, _: &str) -> Option<String> {
        None
    }
    fn start(&self, _: &str, _: Size, _: Option<&str>) -> Result<Started, String> {
        Err("no pty on this system".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review m8: a start that fails as "not found" while its folder is gone names the folder, not the shell.
    #[test]
    fn a_missing_start_folder_is_named() {
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        let here = std::path::Path::new("/home/someone/gone");
        let words = start_failed(&gone, here, |_| false);
        assert!(
            words.contains("start folder") && words.contains("gone"),
            "{words}"
        );
        let words = start_failed(&gone, here, |_| true);
        assert!(!words.contains("start folder"), "{words}");
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(!start_failed(&denied, here, |_| false).contains("start folder"));
    }
}
