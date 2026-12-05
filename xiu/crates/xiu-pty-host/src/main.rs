//! liminal-xiu-pty: Xiu's small pty host (design §4.4), a console program for Windows and Linux. It holds a tab's
//! pseudo-terminal where the window cannot open one itself (inside WSL now, for a browser later) and speaks Xiu's
//! stream over its standard input and output, which must be pipes, so a terminal never receives raw frames.
//!
//! 0.23.0 brings its hidden C1 modes (§16.2): `--record SCRIPT --out FILE [--conpty inbox|DLL]` and
//! `--pipe-check [--distro NAME] [--out FILE]`. The stream itself comes with 0.23.2; until then the program refuses
//! a terminal and ends.

mod args;
// the recorder's parts are Windows' in 0.23.0 (ConPTY); they build and are tested everywhere
#[cfg_attr(not(windows), allow(dead_code))]
mod form;
#[cfg_attr(not(windows), allow(dead_code))]
mod pipecheck;
#[cfg_attr(not(windows), allow(dead_code))]
mod queries;
#[cfg(windows)]
mod record;
#[cfg_attr(not(windows), allow(dead_code))]
mod script;
#[cfg_attr(not(windows), allow(dead_code))]
mod winlist;

use args::Mode;

/// Its standard input or output is not a pipe.
const EXIT_NOT_PIPES: i32 = 64;
/// A mode this build does not have yet (the stream before 0.23.2; the recorder off Windows).
const EXIT_NOT_YET: i32 = 69;

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let code = match args::parse(std::env::args().skip(1)) {
        Ok(Mode::Version) => {
            println!("liminal-xiu-pty {version}");
            0
        }
        Ok(Mode::Help) => {
            print!("{}", args::help(version));
            0
        }
        Ok(Mode::Stream) => stream(),
        Ok(Mode::Record {
            script,
            out,
            conpty,
        }) => {
            Stamped::install();
            harden();
            record(&script, &out, conpty.as_deref())
        }
        Ok(Mode::PipeCheck { distro, out }) => {
            Stamped::install();
            harden();
            pipe_check(&distro, out.as_deref())
        }
        Err(why) => {
            eprintln!("liminal-xiu-pty: {why}");
            EXIT_NOT_PIPES
        }
    };
    std::process::exit(code);
}

/// The stream's mode: nothing but pipes on both standard handles; the stream itself arrives in 0.23.2. It writes
/// nothing to its standard error when started by Xiu (an undrained pipe could stall it).
fn stream() -> i32 {
    if !std_handles_are_pipes() {
        eprintln!(
            "liminal-xiu-pty speaks Xiu's stream over pipes only (its standard input and output); \
             a terminal never receives its frames. Xiu starts it."
        );
        return EXIT_NOT_PIPES;
    }
    EXIT_NOT_YET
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

/// No DLL from the current folder or PATH (§4.1, "at its start").
fn harden() {
    #[cfg(windows)]
    if !xiu_pty::windows::default_dll_directories() {
        log::warn!(
            "SetDefaultDllDirectories failed: {}",
            std::io::Error::last_os_error()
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
        "--record records ConPTY, which is Windows'; the Unix pty's recordings come with 0.23.2 (C2, C3)"
    );
    EXIT_NOT_YET
}

#[cfg(windows)]
fn pipe_check(distro: &str, out: Option<&std::path::Path>) -> i32 {
    log::info!("pipe-check: wsl.exe -d {distro} --exec /bin/cat over pipes");
    match pipecheck::run_wsl(distro) {
        Ok((report, how)) => {
            let line = format!("pipe-check: {}; {how}", report.lines());
            log::info!("{line}");
            if let Some(out) = out {
                let _ = std::fs::write(out, format!("{} {line}\n", xiu_core::stamp::now()));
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
