//! Only the native starter crosses the child-process boundary. Its launch specifications can
//! be built with an account, program probe, and environment supplied by a test.

use std::io;
use xiu_pty::lifecycle::Kind;
use xiu_pty::{Size, Spawned};

pub(crate) struct Started {
    pub spawned: Spawned,
    pub profile: String,
    pub kind: Kind,
}

#[derive(Debug)]
pub(crate) enum StartError {
    Io {
        profile: String,
        kind: io::ErrorKind,
    },
    #[cfg(any(test, not(any(windows, target_os = "linux"))))]
    NoPty,
}

impl StartError {
    pub(super) fn io(profile: &str, error: io::Error) -> Self {
        Self::Io {
            profile: profile.to_owned(),
            kind: error.kind(),
        }
    }

    pub(crate) fn notice(&self) -> String {
        match self {
            Self::Io { profile, kind } => {
                log::warn!("term.open: {kind:?}");
                format!("{profile} could not start ({kind}).")
            }
            #[cfg(any(test, not(any(windows, target_os = "linux"))))]
            Self::NoPty => {
                log::warn!("term.open: no pty");
                "The login shell could not start (no pty on this system).".into()
            }
        }
    }
}

pub(crate) trait Starter {
    fn start(&self, size: Size) -> Result<Started, StartError>;

    /// Start the session's workers separately: a thread can fail to start even after the
    /// operating system has successfully created the pty and its child.
    fn connect(
        &self,
        spawned: Spawned,
        state: std::sync::Arc<xiu_pty::rules::FairLock<super::TabState>>,
        notify: xiu_pty::session::Notify,
    ) -> io::Result<xiu_pty::session::Session> {
        xiu_pty::session::Session::start(
            spawned,
            state,
            notify,
            std::sync::Arc::new(xiu_pty::rules::SystemClock::new()),
        )
    }
}

pub(crate) struct SystemStarter;

#[cfg(any(windows, target_os = "linux"))]
fn additions() -> xiu_pty::env::Additions {
    xiu_pty::env::Additions {
        version: env!("CARGO_PKG_VERSION").into(),
        socket: None,
        tab: None,
    }
}

#[cfg(windows)]
const POWERSHELL: &str = "Windows PowerShell";

#[cfg(windows)]
fn windows_start(
    mode: xiu_core::Deployment,
    size: Size,
    probe: &dyn xiu_pty::resolve::Probe,
    source: &[(xiu_pty::env::Wide, xiu_pty::env::Wide)],
) -> Result<xiu_pty::windows::Start, StartError> {
    use xiu_pty::{env, resolve, windows};
    let program = resolve::program(resolve::Profile::WindowsPowerShell, probe)
        .map_err(|_| StartError::io(POWERSHELL, io::ErrorKind::NotFound.into()))?;
    let vars = env::windows_vars(mode, source, &additions());
    Ok(windows::Start {
        program,
        args: Vec::new(),
        cwd: env::lookup(&vars, "USERPROFILE").map(Into::into),
        env: env::windows_block(&vars),
        size,
        flags: windows::Flags::tab(),
    })
}

#[cfg(windows)]
impl Starter for SystemStarter {
    fn start(&self, size: Size) -> Result<Started, StartError> {
        use xiu_pty::windows::{self, Api, SystemProbe};
        let mode = xiu_core::Deployment::current();
        mode.require_desktop()
            .map_err(|e| StartError::io(POWERSHELL, e))?;
        let source = windows::account_environment().map_err(|e| StartError::io(POWERSHELL, e))?;
        let start = windows_start(mode, size, &SystemProbe, &source)?;
        let spawned =
            windows::spawn(&Api::inbox(), &start).map_err(|e| StartError::io(POWERSHELL, e))?;
        Ok(Started {
            spawned,
            profile: POWERSHELL.to_owned(),
            kind: Kind::Conpty,
        })
    }
}

#[cfg(target_os = "linux")]
fn linux_start(
    size: Size,
    account: &dyn xiu_pty::shell::Account,
    source: &[(xiu_pty::env::Bytes, xiu_pty::env::Bytes)],
) -> (String, xiu_pty::linux::Start) {
    let shell = xiu_pty::shell::login_shell(account, None);
    let profile = shell
        .program
        .rsplit('/')
        .next()
        .unwrap_or("login shell")
        .to_owned();
    (
        profile,
        xiu_pty::linux::Start {
            program: shell.program,
            arg0: shell.arg0,
            args: Vec::new(),
            env: xiu_pty::env::unix_vars(source, &additions()),
            cwd: Some(shell.home.into()),
            size,
        },
    )
}

#[cfg(target_os = "linux")]
impl Starter for SystemStarter {
    fn start(&self, size: Size) -> Result<Started, StartError> {
        xiu_core::Deployment::current()
            .require_desktop()
            .map_err(|e| StartError::io("Login shell", e))?;
        let source = xiu_pty::env::unix_source();
        let (profile, start) = linux_start(size, &xiu_pty::shell::SystemAccount, &source);
        let spawned = xiu_pty::linux::spawn(&start).map_err(|e| StartError::io(&profile, e))?;
        Ok(Started {
            spawned,
            profile,
            kind: Kind::Linux,
        })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Starter for SystemStarter {
    fn start(&self, _: Size) -> Result<Started, StartError> {
        Err(StartError::NoPty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn powershell_spec_uses_the_system_profile_home_and_tab_flags() {
        use xiu_pty::{env, resolve::Probe};
        struct Files;
        impl Probe for Files {
            fn system_dir(&self) -> Option<String> {
                Some(r"C:\OS\System32".into())
            }
            fn is_file(&self, path: &str) -> bool {
                path == r"C:\OS\System32\WindowsPowerShell\v1.0\powershell.exe"
            }
            fn var(&self, _: &str) -> Option<String> {
                None
            }
            fn program_files(&self) -> Option<String> {
                None
            }
            fn own_dir(&self) -> Option<String> {
                None
            }
            fn current_dir(&self) -> Option<String> {
                None
            }
        }
        let size = Size::cells(75, 19);
        let source = [
            (env::wide("USERPROFILE"), env::wide(r"D:\account")),
            (env::wide("XIU_TAB"), env::wide("old")),
        ];
        let start = windows_start(xiu_core::Deployment::Desktop, size, &Files, &source).unwrap();
        assert!(Files.is_file(&start.program));
        assert_eq!(
            start.cwd.as_deref(),
            Some(std::path::Path::new(r"D:\account"))
        );
        assert!(start.args.is_empty());
        assert_eq!(start.size, size);
        assert_eq!(start.flags.raw(), 0);
        let vars = env::parse_windows_block(&start.env);
        assert_eq!(
            env::lookup(&vars, "TERM_PROGRAM_VERSION").as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(env::lookup(&vars, "XIU_TAB"), None);
        assert_eq!(env::lookup(&vars, "XIU_SOCKET"), None);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn login_spec_uses_the_accounts_shell_home_and_environment() {
        struct Account;
        impl xiu_pty::shell::Account for Account {
            fn passwd_shell(&self) -> Option<String> {
                Some("/bin/zsh".into())
            }
            fn passwd_home(&self) -> Option<String> {
                Some("/account".into())
            }
            fn var(&self, _: &str) -> Option<String> {
                None
            }
            fn is_executable(&self, path: &str) -> bool {
                path == "/bin/zsh"
            }
        }
        let size = Size::cells(75, 19);
        let (profile, start) =
            linux_start(size, &Account, &[(b"XIU_TAB".to_vec(), b"old".to_vec())]);
        assert_eq!(profile, "zsh");
        assert_eq!(start.program, "/bin/zsh");
        assert_eq!(start.arg0, "-zsh");
        assert!(start.args.is_empty());
        assert_eq!(start.cwd.as_deref(), Some(std::path::Path::new("/account")));
        assert_eq!(start.size, size);
        assert!(start.env.contains(&(
            b"TERM_PROGRAM_VERSION".to_vec(),
            env!("CARGO_PKG_VERSION").as_bytes().to_vec()
        )));
        assert!(
            !start
                .env
                .iter()
                .any(|(k, _)| k == b"XIU_TAB" || k == b"XIU_SOCKET")
        );
    }
}
