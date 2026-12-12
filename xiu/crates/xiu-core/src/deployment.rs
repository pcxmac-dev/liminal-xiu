//! D61. The process owner chooses the mode before startup. A session cannot change it.
//!
//! The user, 2026-12-12: "Running xiu as executable, the terminal, has access according to user."
//! A native window is the starting account's own terminal (root's when started as root), so euid
//! never selects the mode. Hosted is the operator's choice for a process serving other clients;
//! such a process refuses to run as root ([`Deployment::refuse_root_when_serving`]).

use std::ffi::OsStr;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Deployment {
    Desktop,
    Hosted,
}

impl Deployment {
    /// Snapshot once, including when the variable is absent. Existing desktop
    /// installations need no setting. An explicit value must match exactly.
    pub fn current() -> Self {
        static MODE: OnceLock<Deployment> = OnceLock::new();
        *MODE.get_or_init(|| Self::detect(std::env::var_os("LIMINAL_DEPLOYMENT").as_deref()))
    }

    fn detect(setting: Option<&OsStr>) -> Self {
        if setting.is_none_or(|s| s == "desktop") {
            Self::Desktop
        } else {
            Self::Hosted
        }
    }

    /// Until the broker exists, no profile or signed hello can authorize
    /// launching a local process with the service account's privileges.
    /// A Hosted (serving) process never runs as root: it refuses to start. Desktop is unaffected.
    pub fn refuse_root_when_serving(self) -> std::io::Result<()> {
        self.refuse_root(running_as_root())
    }

    fn refuse_root(self, root: bool) -> std::io::Result<()> {
        if self == Self::Hosted && root {
            Err(std::io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        }
    }

    pub fn require_desktop(self) -> std::io::Result<()> {
        match self {
            Self::Desktop => Ok(()),
            Self::Hosted => Err(std::io::ErrorKind::PermissionDenied.into()),
        }
    }
}

fn running_as_root() -> bool {
    #[cfg(target_os = "linux")]
    // SAFETY: geteuid takes no pointers and has no preconditions.
    return unsafe { libc::geteuid() } == 0;
    #[cfg(not(target_os = "linux"))]
    false
}

#[cfg(test)]
mod tests {
    use super::Deployment::{self, *};

    #[test]
    fn only_absent_or_exact_desktop_for_nonroot() {
        assert_eq!(Deployment::detect(None), Desktop);
        assert_eq!(Deployment::detect(Some("desktop".as_ref())), Desktop);
        for value in ["", "hosted", "desktop ", "Desktop", "local"] {
            assert_eq!(Deployment::detect(Some(value.as_ref())), Hosted);
        }
    }

    #[test]
    fn root_keeps_a_native_desktop_and_a_hosted_server_refuses_root() {
        // The native executable has its starting account's access, root included.
        assert!(Desktop.refuse_root(true).is_ok());
        assert!(Desktop.refuse_root(false).is_ok());
        assert!(Hosted.refuse_root(false).is_ok());
        assert_eq!(
            Hosted.refuse_root(true).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn malformed_os_string_fails_closed() {
        #[cfg(unix)]
        let value: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0xff]);
        #[cfg(windows)]
        let value: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xd800]);
        assert_eq!(Deployment::detect(Some(&value)), Hosted);
    }

    #[test]
    fn current_uses_the_process_setting() {
        assert_eq!(
            Deployment::current(),
            Deployment::detect(std::env::var_os("LIMINAL_DEPLOYMENT").as_deref())
        );
    }

    #[test]
    fn hosted_never_authorizes_a_local_start() {
        let start = |mode: Deployment| mode.require_desktop().map(|()| "started");
        assert_eq!(start(Desktop).unwrap(), "started");
        assert_eq!(
            start(Hosted).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
}
