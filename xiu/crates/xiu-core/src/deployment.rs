//! D61. The process owner chooses the mode before startup. A session cannot change it.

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
        *MODE.get_or_init(|| {
            #[cfg(target_os = "linux")]
            // SAFETY: geteuid takes no pointers and has no preconditions.
            let root = unsafe { libc::geteuid() } == 0;
            #[cfg(not(target_os = "linux"))]
            let root = false;
            Self::detect(std::env::var_os("LIMINAL_DEPLOYMENT").as_deref(), root)
        })
    }

    fn detect(setting: Option<&OsStr>, root: bool) -> Self {
        if !root && setting.is_none_or(|s| s == "desktop") {
            Self::Desktop
        } else {
            Self::Hosted
        }
    }

    /// Until the broker exists, no profile or signed hello can authorize
    /// launching a local process with the service account's privileges.
    pub fn require_desktop(self) -> std::io::Result<()> {
        match self {
            Self::Desktop => Ok(()),
            Self::Hosted => Err(std::io::ErrorKind::PermissionDenied.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Deployment::{self, *};

    #[test]
    fn only_absent_or_exact_desktop_for_nonroot() {
        assert_eq!(Deployment::detect(None, false), Desktop);
        assert_eq!(Deployment::detect(Some("desktop".as_ref()), false), Desktop);
        for value in ["", "hosted", "desktop ", "Desktop", "local"] {
            assert_eq!(Deployment::detect(Some(value.as_ref()), false), Hosted);
        }
        assert_eq!(Deployment::detect(None, true), Hosted);
        assert_eq!(Deployment::detect(Some("desktop".as_ref()), true), Hosted);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn malformed_os_string_fails_closed() {
        #[cfg(unix)]
        let value: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0xff]);
        #[cfg(windows)]
        let value: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xd800]);
        assert_eq!(Deployment::detect(Some(&value), false), Hosted);
    }

    #[test]
    fn current_uses_the_process_setting() {
        #[cfg(target_os = "linux")]
        // SAFETY: geteuid has no preconditions.
        let root = unsafe { libc::geteuid() } == 0;
        #[cfg(not(target_os = "linux"))]
        let root = false;
        assert_eq!(
            Deployment::current(),
            Deployment::detect(std::env::var_os("LIMINAL_DEPLOYMENT").as_deref(), root)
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

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_euid_zero_overrides_desktop() {
        // Run this test as root with LIMINAL_DEPLOYMENT=desktop as well as in CI.
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            assert_eq!(Deployment::current(), Hosted);
        }
    }
}
