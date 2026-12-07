//! Liminal Xiu's pseudo-terminals (O7·T10, design §3 and §4). 0.23.0 brought the Windows half, the ConPTY spike;
//! 0.23.2 the Unix half and the rest:
//!
//! - [`Pty`]: what a tab holds of its pty: resize, the child's identity, what still runs, the wait for its exit, a
//!   graceful close and a forced end that only you can order. A fake stands in for it in the tests;
//! - [`session`]: a tab's reader, writer, waiter and closer threads and §3.2's eight rules, whose decisions are
//!   [`rules`]'s, each testable by its order without a thread or a process;
//! - [`env`]: the child's environment block (§4.3), [`cmdline`]: Windows' command-line quoting, [`resolve`]: a
//!   profile's program by its full path (§4.1, step 1), [`status`]: how a child's end is said, [`running`]: "what
//!   still runs" read from a process list, [`size`]: the console's size and its clamp;
//! - `windows` (Windows only): ConPTY (inbox, or Microsoft's `conpty.dll` loaded by its full path), the pipes, the
//!   job object per tab, the environment from the account, the program's folder and `SetDefaultDllDirectories`;
//! - `linux` (Linux only, WSL included; 0.23.2): the Unix pty on rustix 1.1 (`IUTF8`, the size with its pixels,
//!   the reader's and writer's wake), [`preexec`]: the child's steps between fork and exec, [`procs`]: what still
//!   runs, from `/proc`, [`shell`]: the account's login shell (§10.1), and `env::unix_vars` (§4.3);
//! - [`lifecycle`]: a session's states (§4.6) and [`close`]: a tab's close and its questions (§14), both on the
//!   caller's clock.
//!
//! Nothing here logs what a program writes, what you type, a title or a program's arguments (§15).

pub mod close;
pub mod cmdline;
pub mod env;
pub mod lifecycle;
pub mod preexec;
pub mod procs;
pub mod resolve;
pub mod rules;
pub mod running;
pub mod session;
pub mod shell;
pub mod size;
pub mod status;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

pub use running::Proc;
pub use size::Size;
pub use status::Ended;

/// What a tab holds of its pty once the child runs, shared by its threads (design §4: "read, write, resize, the
/// child's identity, what still runs in this tab, a graceful close, and a forced end that only you can order"). The
/// bytes themselves move through the reader and writer handed out beside it ([`Spawned`]).
pub trait Pty: Send + Sync {
    /// The child's process id.
    fn pid(&self) -> u32;
    /// A new size: `ResizePseudoConsole` on Windows. Called by the writer thread only, between writes (§3.2).
    fn resize(&self, size: Size) -> std::io::Result<()>;
    /// Blocks until the child has ended, and says how (the waiter thread's call).
    fn wait(&self) -> Ended;
    /// The graceful close: `ClosePseudoConsole` on Windows. Called once, by the closer thread only (§3.2, rule 6),
    /// never while a resize is in flight: [`Spawned`] keeps the pty to the session's threads.
    fn close(&self);
    /// The processes of this tab (the job's on Windows), or `None` when they cannot be told: no job, or the job
    /// could not be read. Unknown is never "nothing runs" (§14 asks before closing such a tab).
    fn running(&self) -> Option<Vec<Proc>>;
    /// Ends every process of the tab (`TerminateJobObject`, or SIGKILL to the session's processes). Only ever at your
    /// order, never by Xiu itself (§14).
    fn end_forcibly(&self) -> std::io::Result<()>;
    /// Whether the close waits for rule 6's gate (output, or [`rules::CLOSE_AFTER`]): ConPTY's, whose console host
    /// must not be closed while its child starts. A Unix pty's close is the hang-up at once.
    fn close_gated(&self) -> bool {
        true
    }
}

/// A child started in a pty: its output to read, its input to write, and the pty itself, which only the session's
/// threads use ([`session::Session::start`]), so its close and its resizes keep rule 6's order.
pub struct Spawned {
    pub(crate) reader: Box<dyn std::io::Read + Send>,
    pub(crate) writer: Box<dyn std::io::Write + Send>,
    pub(crate) pty: std::sync::Arc<dyn Pty>,
}

impl Spawned {
    /// A child's ends and its pty, as a pty layer makes them (or a stand-in, in another crate's tests).
    pub fn new(
        reader: Box<dyn std::io::Read + Send>,
        writer: Box<dyn std::io::Write + Send>,
        pty: std::sync::Arc<dyn Pty>,
    ) -> Spawned {
        Spawned {
            reader,
            writer,
            pty,
        }
    }

    /// Its parts, to wrap one (a pty host puts its reader behind the stream's window) and make it again with
    /// [`Spawned::new`].
    #[allow(clippy::type_complexity)]
    pub fn into_parts(
        self,
    ) -> (
        Box<dyn std::io::Read + Send>,
        Box<dyn std::io::Write + Send>,
        std::sync::Arc<dyn Pty>,
    ) {
        (self.reader, self.writer, self.pty)
    }

    /// The pty, for what the session does not carry (a Unix pty's foreground group).
    pub fn pty(&self) -> &std::sync::Arc<dyn Pty> {
        &self.pty
    }

    /// The child's process id.
    pub fn pid(&self) -> u32 {
        self.pty.pid()
    }
}

/// §15's source pin (n13): no log macro in xiu-pty or xiu-pty-host carries what a program writes, what you type, a
/// title, an OSC string or a program's arguments. Each macro's interpolated names and its code outside the string
/// are read; only counts and identities may appear.
#[cfg(test)]
mod log_pin {
    const SOURCES: &[(&str, &str)] = &[
        ("close.rs", include_str!("close.rs")),
        ("cmdline.rs", include_str!("cmdline.rs")),
        ("env.rs", include_str!("env.rs")),
        ("lifecycle.rs", include_str!("lifecycle.rs")),
        ("linux.rs", include_str!("linux.rs")),
        ("preexec.rs", include_str!("preexec.rs")),
        ("procs.rs", include_str!("procs.rs")),
        ("resolve.rs", include_str!("resolve.rs")),
        ("rules.rs", include_str!("rules.rs")),
        ("running.rs", include_str!("running.rs")),
        ("session.rs", include_str!("session.rs")),
        ("shell.rs", include_str!("shell.rs")),
        ("size.rs", include_str!("size.rs")),
        ("status.rs", include_str!("status.rs")),
        ("windows.rs", include_str!("windows.rs")),
        (
            "host args.rs",
            include_str!("../../xiu-pty-host/src/args.rs"),
        ),
        (
            "host digest.rs",
            include_str!("../../xiu-pty-host/src/digest.rs"),
        ),
        (
            "host form.rs",
            include_str!("../../xiu-pty-host/src/form.rs"),
        ),
        (
            "host framelog.rs",
            include_str!("../../xiu-pty-host/src/framelog.rs"),
        ),
        (
            "host main.rs",
            include_str!("../../xiu-pty-host/src/main.rs"),
        ),
        (
            "host pipecheck.rs",
            include_str!("../../xiu-pty-host/src/pipecheck.rs"),
        ),
        (
            "host queries.rs",
            include_str!("../../xiu-pty-host/src/queries.rs"),
        ),
        (
            "host record.rs",
            include_str!("../../xiu-pty-host/src/record.rs"),
        ),
        (
            "host script.rs",
            include_str!("../../xiu-pty-host/src/script.rs"),
        ),
        (
            "host signals.rs",
            include_str!("../../xiu-pty-host/src/signals.rs"),
        ),
        (
            "host start.rs",
            include_str!("../../xiu-pty-host/src/start.rs"),
        ),
        (
            "host stream.rs",
            include_str!("../../xiu-pty-host/src/stream.rs"),
        ),
        (
            "host winlist.rs",
            include_str!("../../xiu-pty-host/src/winlist.rs"),
        ),
    ];

    /// Names that hold what a program wrote or what you typed, a title, an OSC string or arguments.
    const NEVER: &[&str] = &[
        "chunk", "buf", "bytes", "data", "text", "seen", "title", "osc", "paste", "reply",
        "replies", "answer", "args", "line",
    ];

    /// Each log macro's text, from its name to its closing parenthesis.
    fn macros(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        let levels = ["error", "warn", "info", "debug", "trace"];
        let mut rest = source;
        while let Some(at) = rest.find(concat!("log", "::")) {
            let tail = &rest[at..];
            let named = levels
                .iter()
                .find(|l| tail[5..].starts_with(&format!("{l}!(")));
            let Some(level) = named else {
                rest = &rest[at + 5..];
                continue;
            };
            let start = 5 + level.len() + 2;
            let (mut depth, mut quoted, mut end) = (1, false, start);
            let bytes = tail.as_bytes();
            while depth > 0 && end < bytes.len() {
                match bytes[end] {
                    b'\\' if quoted => end += 1,
                    b'"' => quoted = !quoted,
                    b'(' if !quoted => depth += 1,
                    b')' if !quoted => depth -= 1,
                    _ => {}
                }
                end += 1;
            }
            out.push(tail[..end].to_string());
            rest = &tail[end..];
        }
        out
    }

    /// The names a macro reads: its code outside strings, and the names inside `{...}` within them.
    fn names(text: &str) -> Vec<String> {
        let (mut code, mut quoted, mut chars) = (String::new(), false, text.chars().peekable());
        while let Some(ch) = chars.next() {
            match ch {
                '\\' if quoted => {
                    chars.next();
                }
                '"' => {
                    quoted = !quoted;
                    code.push(' ');
                }
                '{' if quoted => {
                    if chars.peek() == Some(&'{') {
                        chars.next();
                        continue;
                    }
                    code.push(' ');
                    for inner in chars.by_ref() {
                        if inner == '}' {
                            break;
                        }
                        code.push(inner);
                    }
                    code.push(' ');
                }
                _ if !quoted => code.push(ch),
                _ => {}
            }
        }
        let mut found = Vec::new();
        let words: Vec<&str> = code
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .collect();
        for (i, word) in words.iter().enumerate() {
            // a count is no content: `args.len()`
            let counted = words.get(i + 1) == Some(&"len");
            if NEVER.contains(word) && !counted {
                found.push(word.to_string());
            }
        }
        found
    }

    #[test]
    fn no_log_macro_carries_output_input_titles_or_arguments() {
        let mut bad = Vec::new();
        let mut seen = 0;
        for (file, source) in SOURCES {
            for m in macros(source) {
                seen += 1;
                let names = names(&m);
                if !names.is_empty() {
                    bad.push(format!("{file}: {names:?} in {m}"));
                }
            }
        }
        assert!(seen >= 20, "the pin found only {seen} log macros");
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn the_pin_catches_a_chunk_logged() {
        let source = concat!(
            "x; log",
            "::debug!(\"read {}\", String::from_utf8_lossy(&chunk)); y"
        );
        let found = macros(source);
        assert_eq!(found.len(), 1);
        assert_eq!(names(&found[0]), ["chunk"]);
        let inline = concat!("log", "::info!(\"typed {text}\");");
        assert_eq!(names(&macros(inline)[0]), ["text"]);
        let counted = concat!("log", "::info!(\"{} arguments\", s.args.len());");
        assert!(names(&macros(counted)[0]).is_empty());
    }
}
