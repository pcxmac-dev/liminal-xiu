//! liminal-xiu-pty: Xiu's small pty host (design §4.4), a console program for Windows and Linux. It holds a tab's
//! pseudo-terminal where the window cannot open one itself (inside WSL now, for a browser later) and speaks Xiu's
//! stream over its standard input and output, which must be pipes, so a terminal never receives raw frames.
//!
//! 0.23.0 brought its hidden C1 modes (§16.2): `--record SCRIPT --out FILE [--conpty inbox|DLL]` and
//! `--pipe-check [--distro NAME] [--out FILE]`. 0.23.2 brings the stream ([`stream`]): with no argument it speaks
//! `xiu-stream` on its standard input and output, holding one tab's pty, and refuses a terminal.
//! Protocol 2 also reserves the standard error slot for the private parent pipe ([`parent`]).

mod args;
// the recorder's parts are Windows' in 0.23.0 (ConPTY); they build and are tested everywhere
#[cfg(windows)]
mod digest;
#[cfg_attr(not(windows), allow(dead_code))]
mod form;
mod framelog;
mod parent;
#[cfg_attr(not(windows), allow(dead_code))]
mod pipecheck;
#[cfg_attr(not(windows), allow(dead_code))]
mod queries;
#[cfg(windows)]
mod record;
#[cfg_attr(not(windows), allow(dead_code))]
mod script;
mod signals;
mod start;
mod stream;
#[cfg(test)]
mod stream_tests;
#[cfg_attr(not(windows), allow(dead_code))]
mod winlist;

use args::Mode;
use xiu_core::Deployment;

/// The command line could not be read (sysexits' `EX_USAGE`).
const EXIT_USAGE: i32 = 64;
/// Its standard input or output is not a pipe.
const EXIT_NOT_PIPES: i32 = 65;
/// A mode this build does not have (the recorder off Windows).
#[cfg_attr(windows, allow(dead_code))]
const EXIT_NOT_YET: i32 = 69;

fn main() {
    // no DLL from the current folder or PATH, before anything else loads one (§4.1, "at its start")
    let hardened = harden();
    let deployment = Deployment::current();
    if deployment.refuse_root_when_serving().is_err() {
        eprintln!("liminal-xiu-pty: a hosted (serving) process never runs as root");
        std::process::exit(1);
    }
    let version = env!("CARGO_PKG_VERSION");
    let code = match args::parse(std::env::args().skip(1))
        .and_then(|mode| allowed_mode(mode, deployment))
    {
        Ok(Mode::Version) => {
            println!("liminal-xiu-pty {version}");
            0
        }
        Ok(Mode::Help) => {
            print!("{}", args::help(version));
            0
        }
        Ok(Mode::Stream) => stream(deployment),
        Ok(Mode::Record {
            script,
            out,
            conpty,
        }) => {
            Stamped::install();
            say_if_not(hardened);
            record(&script, &out, conpty.as_deref())
        }
        Ok(Mode::PipeCheck { distro, out }) => {
            Stamped::install();
            say_if_not(hardened);
            pipe_check(&distro, out.as_deref())
        }
        Err(why) => usage(&why),
    };
    std::process::exit(code);
}

fn allowed_mode(mode: Mode, deployment: Deployment) -> Result<Mode, String> {
    match mode {
        Mode::Record { .. } | Mode::PipeCheck { .. } if deployment == Deployment::Hosted => {
            Err("local checks are disabled when hosted".into())
        }
        _ => Ok(mode),
    }
}

/// A command line that cannot be read: said, and its own exit code (not the one for "not pipes").
fn usage(why: &str) -> i32 {
    eprintln!("liminal-xiu-pty: {why}");
    EXIT_USAGE
}

/// The stream's mode: nothing but pipes on both standard handles, then one tab's stream until its shell ends or
/// its client goes ([`stream::serve`]). It writes nothing to its standard error once it runs (an undrained pipe could
/// stall it): its records go out as `log` frames.
fn stream(deployment: Deployment) -> i32 {
    if !std_handles_are_pipes() {
        // The private pipe is read-only. Keep the desktop diagnostic when run by hand.
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "liminal-xiu-pty speaks Xiu's stream over pipes only. Xiu starts it."
        );
        return EXIT_NOT_PIPES;
    }
    let Some(parent) = parent::inherited(deployment) else {
        return EXIT_NOT_PIPES;
    };
    let version = env!("CARGO_PKG_VERSION").to_string();
    let out = stream::Out::new(Box::new(std::io::stdout()));
    framelog::FrameLog::install(out.clone());
    signals::install();
    let began = std::time::Instant::now();
    let end = stream::serve(
        Box::new(std::io::stdin()),
        out,
        parent,
        stream::Ctx {
            starter: Box::new(start::System {
                version: version.clone(),
            }),
            clock: std::sync::Arc::new(xiu_pty::rules::SystemClock::new()),
            shutdown: &signals::STOP,
            version: version.clone(),
            #[cfg(test)]
            handled: None,
        },
    );
    log::info!(
        "pty.host: {version}, pid {}, ran {} ms, how it ended: {end:?}",
        std::process::id(),
        began.elapsed().as_millis()
    );
    signals::done();
    0
}

#[cfg(windows)]
fn std_handles_are_pipes() -> bool {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    // SAFETY: reading this process's standard handles and their type.
    unsafe {
        GetFileType(GetStdHandle(STD_INPUT_HANDLE)) == FILE_TYPE_PIPE
            && GetFileType(GetStdHandle(STD_OUTPUT_HANDLE)) == FILE_TYPE_PIPE
    }
}

#[cfg(unix)]
fn std_handles_are_pipes() -> bool {
    use std::os::unix::fs::FileTypeExt;
    let is_pipe = |fd: &str| {
        std::fs::metadata(format!("/proc/self/fd/{fd}"))
            .map(|m| m.file_type().is_fifo() || m.file_type().is_socket())
            .unwrap_or(false)
    };
    is_pipe("0") && is_pipe("1")
}

/// No DLL from the current folder or PATH (§4.1, "at its start"): the first thing `main` does, in every mode.
/// False when it did not take; the hidden modes log that once their log is installed (the stream's mode writes
/// nothing on standard error).
fn harden() -> bool {
    #[cfg(windows)]
    return xiu_pty::windows::default_dll_directories();
    #[cfg(not(windows))]
    true
}

fn say_if_not(hardened: bool) {
    if !hardened {
        log::warn!(
            "SetDefaultDllDirectories failed: DLLs may still be searched for in the current folder"
        );
    }
}

#[cfg(windows)]
fn record(
    script: &std::path::Path,
    out: &std::path::Path,
    conpty: Option<&std::path::Path>,
) -> i32 {
    record::run(script, out, conpty)
}

#[cfg(not(windows))]
fn record(_: &std::path::Path, _: &std::path::Path, _: Option<&std::path::Path>) -> i32 {
    log::error!(
        "--record records ConPTY, which is Windows'; the Unix pty's recordings come with C3 (0.23.5)"
    );
    EXIT_NOT_YET
}

#[cfg(windows)]
fn pipe_check(distro: &str, out: Option<&std::path::Path>) -> i32 {
    log::info!("pipe-check: wsl.exe over pipes");
    match pipecheck::run_wsl(distro) {
        Ok((report, how)) => {
            let summary = format!("pipe-check: {}; {how}", report.lines());
            log::info!("{summary}");
            if let Some(out) = out {
                let _ = std::fs::write(out, format!("{} {summary}\n", xiu_core::stamp::now()));
            }
            if report.passes() { 0 } else { 1 }
        }
        Err(e) => {
            log::error!("pipe-check: {e}");
            2
        }
    }
}

#[cfg(not(windows))]
fn pipe_check(_: &str, _: Option<&std::path::Path>) -> i32 {
    log::error!("--pipe-check checks wsl.exe's pipes from Windows");
    EXIT_NOT_YET
}

/// The hidden modes' log: each record a stamped line on standard output (`<ISO time> [pid N xiu-pty] LEVEL target:
/// message`, xiu_core::stamp), at info unless RUST_LOG says debug or trace.
struct Stamped(log::LevelFilter);

impl Stamped {
    fn install() {
        let level = match std::env::var("RUST_LOG").as_deref() {
            Ok("trace") => log::LevelFilter::Trace,
            Ok("debug") => log::LevelFilter::Debug,
            _ => log::LevelFilter::Info,
        };
        if log::set_logger(Box::leak(Box::new(Stamped(level)))).is_ok() {
            log::set_max_level(level);
        }
    }
}

impl log::Log for Stamped {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        m.level() <= self.0
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let mut out = std::io::stdout().lock();
            let _ = xiu_core::stamp::write_record(&mut out, "xiu-pty", record);
        }
    }
    fn flush(&self) {
        use std::io::Write;
        let _ = std::io::stdout().flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_refuses_both_local_checks() {
        for args in [
            vec!["--record", "script", "--out", "out"],
            vec!["--pipe-check"],
        ] {
            let mode = args::parse(args.into_iter().map(String::from)).unwrap();
            assert!(allowed_mode(mode.clone(), Deployment::Hosted).is_err());
            assert_eq!(allowed_mode(mode.clone(), Deployment::Desktop), Ok(mode));
        }
    }

    /// n3: a bad command line and standard handles that are not pipes end with different codes.
    #[test]
    fn a_bad_command_line_has_its_own_exit_code() {
        assert_eq!(usage("unknown argument: --x"), EXIT_USAGE);
        assert_ne!(EXIT_USAGE, EXIT_NOT_PIPES);
        assert_ne!(EXIT_NOT_PIPES, EXIT_NOT_YET);
    }

    /// n4: `SetDefaultDllDirectories` comes first, in every mode (the stream's included).
    #[test]
    fn the_dll_search_is_hardened_first_in_every_mode() {
        const SOURCE: &str = include_str!("main.rs");
        let main = SOURCE.split("fn main() {").nth(1).unwrap();
        let first = main
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("//"))
            .unwrap();
        assert_eq!(first, "let hardened = harden();");
        assert_eq!(
            main.split("fn usage(")
                .next()
                .unwrap()
                .matches("harden()")
                .count(),
            1
        );
    }
}
