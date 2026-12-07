//! The stream mode's log (design §4.4, §15): the host writes nothing on its standard error, so an undrained pipe can
//! never stall it; its records travel as `log` frames (0x07) to whoever started it, which records them under the
//! source `xiu-pty`. Its own warnings and errors, and a panic's place, go this way. Records carry what the code wrote,
//! pinned by `xiu_pty`'s log test: never a frame's bytes, typed text, a title or an argument.

use crate::stream::Out;
use xiu_stream::{Host, LogLevel};

/// The logger: each record a `log` frame on the stream.
pub struct FrameLog {
    out: Out,
    level: log::LevelFilter,
}

impl FrameLog {
    /// Installs it as the process's logger, at info unless `RUST_LOG` says debug or trace; and a panic's place (never
    /// its message, which could quote data) as an error record.
    pub fn install(out: Out) {
        let level = match std::env::var("RUST_LOG").as_deref() {
            Ok("trace") => log::LevelFilter::Trace,
            Ok("debug") => log::LevelFilter::Debug,
            _ => log::LevelFilter::Info,
        };
        if log::set_logger(Box::leak(Box::new(FrameLog { out, level }))).is_ok() {
            log::set_max_level(level);
        }
        std::panic::set_hook(Box::new(|info| {
            let place = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_else(|| "an unknown place".into());
            log::error!("pty.host: a panic at {place}");
        }));
    }

    /// A record as its frame's message.
    pub fn message(record: &log::Record<'_>) -> Host {
        Host::Log {
            level: match record.level() {
                log::Level::Error => LogLevel::Error,
                log::Level::Warn => LogLevel::Warn,
                log::Level::Info => LogLevel::Info,
                log::Level::Debug => LogLevel::Debug,
                log::Level::Trace => LogLevel::Trace,
            },
            target: record.target().to_string(),
            message: record.args().to_string(),
            fields: vec![("pid".into(), std::process::id().to_string())],
        }
    }
}

impl log::Log for FrameLog {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        m.level() <= self.level
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            self.out.send(&FrameLog::message(record));
        }
    }
    fn flush(&self) {}
}
