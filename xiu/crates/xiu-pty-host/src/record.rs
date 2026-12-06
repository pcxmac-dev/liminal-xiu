//! `liminal-xiu-pty --record` (hidden; design §16.2's C1): a script's sessions run in ConPTY, Windows' own or
//! Microsoft's `conpty.dll`, and what the console host writes is recorded exactly, with times, beside a readable
//! form. Each session runs under the tab's real code (xiu-pty's ConPTY, its job and its threads); each ends
//! cleanly (the shell's own exit, then the graceful close), and only a session whose child outlives its close by
//! the session's own watch (10 s, [`Event::CloseIgnored`]) is ended forcibly, which the recording and the log say.
//! The visible windows are listed before, every 50 ms during, and after each session. Each recording's header names
//! the recorder's own SHA-256 and whether the recorder has a console (the C1 addendum runs it without one, as
//! `liminal-xiu.exe` is).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use xiu_pty::Ended;
use xiu_pty::resolve::{Profile, program};
use xiu_pty::rules::{CLOSE_AFTER, CLOSE_WATCH, FairLock, SystemClock};
use xiu_pty::session::{Event, Feed, Notify, Session};
use xiu_pty::windows::{self as conpty, Api, Flags, Start, SystemProbe};

use crate::form::{json_bytes, json_text, readable};
use crate::queries::Scanner;
use crate::script::Step;
use crate::winlist;

/// The recording's two files.
struct Rec {
    exact: BufWriter<File>,
    text: BufWriter<File>,
    t0: Instant,
}

impl Rec {
    fn ms(&self) -> f64 {
        self.t0.elapsed().as_secs_f64() * 1000.0
    }

    fn bytes(&mut self, kind: &str, data: &[u8]) {
        let t = self.ms();
        let _ = writeln!(
            self.exact,
            "{{\"t\":{t:.3},\"k\":\"{kind}\",\"d\":\"{}\"}}",
            json_bytes(data)
        );
        let _ = writeln!(self.text, "[{t:10.3} {kind}] {}", readable(data));
    }

    fn note(&mut self, kind: &str, text: &str) {
        let t = self.ms();
        let _ = writeln!(
            self.exact,
            "{{\"t\":{t:.3},\"k\":\"{kind}\",\"d\":\"{}\"}}",
            json_text(text)
        );
        let _ = writeln!(self.text, "[{t:10.3} {kind}] {text}");
    }

    fn flush(&mut self) {
        let _ = self.exact.flush();
        let _ = self.text.flush();
    }
}

type Shared = Arc<parking_lot::Mutex<Rec>>;

/// The tab's state while recording: each chunk recorded as read; the queries answered as Xiu will, when asked to.
struct Recorder {
    rec: Shared,
    scanner: Scanner,
    reply: bool,
    cursor: (u16, u16),
    last_output: Instant,
    /// When the reader's first chunk came in (`close-at-first-output`).
    first_output: Option<Instant>,
    bytes: usize,
    /// The output so far, for `expect` (at most 4 MiB kept).
    seen: Vec<u8>,
}

impl Feed for Recorder {
    fn feed(&mut self, chunk: &[u8], replies: &mut Vec<Vec<u8>>) {
        self.last_output = Instant::now();
        self.first_output.get_or_insert(self.last_output);
        self.bytes += chunk.len();
        if self.seen.len() < 4 << 20 {
            self.seen.extend_from_slice(chunk);
        }
        let queries = self.scanner.scan(chunk);
        let mut rec = self.rec.lock();
        rec.bytes("o", chunk);
        for q in queries {
            if self.reply {
                let answer = q.answer(self.cursor);
                rec.bytes("a", &answer);
                rec.note("q", &format!("{} reached the recorder; answered", q.name()));
                replies.push(answer);
            } else {
                rec.note(
                    "q",
                    &format!("{} reached the recorder; not answered", q.name()),
                );
            }
        }
    }
}

/// The settings the script has given so far.
struct Settings {
    profile: Profile,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    size: xiu_pty::Size,
    flags: u32,
    cursor: (u16, u16),
    reply: bool,
}

struct Live {
    session: Session,
    state: Arc<FairLock<Recorder>>,
    events: mpsc::Receiver<Event>,
    exited: Option<Ended>,
    output_ended: bool,
    closed: bool,
    close_ignored: bool,
    feed_failed: bool,
    before: Vec<winlist::Window>,
    watch: Option<winlist::Watch>,
    started: Instant,
}

impl Live {
    fn pump(&mut self, wait: Duration) {
        if let Ok(e) = self.events.recv_timeout(wait) {
            self.take(e);
        }
        while let Ok(e) = self.events.try_recv() {
            self.take(e);
        }
    }

    fn take(&mut self, e: Event) {
        match e {
            Event::Exited(end) => self.exited = Some(end),
            Event::OutputEnded => self.output_ended = true,
            Event::Closed => self.closed = true,
            Event::CloseIgnored => self.close_ignored = true,
            Event::FeedFailed => self.feed_failed = true,
            Event::Output => self.session.frame_taken(),
            Event::WriteFailed => {}
        }
    }

    fn wait_until(&mut self, limit: Duration, done: impl Fn(&Live) -> bool) -> bool {
        let until = Instant::now() + limit;
        while !done(self) {
            if Instant::now() >= until {
                return false;
            }
            self.pump(Duration::from_millis(20));
        }
        true
    }
}

/// Runs `script` and writes its recording to `out` (exact) and `out` with `.txt` (readable). Returns the exit code.
pub fn run(script: &Path, out: &Path, dll: Option<&Path>) -> i32 {
    match run_inner(script, out, dll) {
        Ok(forced) => {
            if forced {
                3
            } else {
                0
            }
        }
        Err(e) => {
            log::error!("record: {e}");
            2
        }
    }
}

fn run_inner(script: &Path, out: &Path, dll: Option<&Path>) -> Result<bool, String> {
    let text = std::fs::read_to_string(script).map_err(|e| format!("{}: {e}", script.display()))?;
    let steps = crate::script::parse(&text)?;
    let base = script.parent().map(Path::to_path_buf).unwrap_or_default();
    let api = match dll {
        None => Api::inbox(),
        Some(p) => Api::dll(p).map_err(|e| format!("{}: {e}", p.display()))?,
    };
    let system = xiu_pty::resolve::Probe::system_dir(&SystemProbe).ok_or("no system folder")?;
    let host = match dll {
        None => format!(
            "conhost {}",
            conpty::file_version(&Path::new(&system).join("conhost.exe")).unwrap_or_default()
        ),
        Some(p) => format!(
            "OpenConsole {}",
            p.parent()
                .and_then(|d| conpty::file_version(&d.join("OpenConsole.exe")))
                .unwrap_or_default()
        ),
    };
    let os = conpty::file_version(&Path::new(&system).join("kernel32.dll")).unwrap_or_default();
    let mut text_path = out.as_os_str().to_owned();
    text_path.push(".txt");
    let rec: Shared = Arc::new(parking_lot::Mutex::new(Rec {
        exact: BufWriter::new(File::create(out).map_err(|e| format!("{}: {e}", out.display()))?),
        text: BufWriter::new(File::create(&text_path).map_err(|e| format!("{e}"))?),
        t0: Instant::now(),
    }));
    let env_vars =
        conpty::account_environment().map_err(|e| format!("the account's environment: {e}"))?;
    let additions = xiu_pty::env::Additions {
        version: env!("CARGO_PKG_VERSION").to_string(),
        socket: None,
        tab: None,
    };
    let block = xiu_pty::env::windows_block(&xiu_pty::env::child_vars(&env_vars, &additions));
    let console = console_words(has_console());
    log::info!(
        "record: {} with {} ({host}, Windows {os}), {} environment variables, recorder pid {}; {console}",
        script.display(),
        api.name,
        env_vars.len(),
        std::process::id()
    );
    rec.lock().note(
        "h",
        &format!(
            "recording by liminal-xiu-pty {} (sha256 {}) at {}: conpty {} ({host}); Windows {os}; script {}; \
             {console}",
            env!("CARGO_PKG_VERSION"),
            crate::digest::own_executable(),
            xiu_core::stamp::now(),
            api.name,
            script
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default()
        ),
    );

    let mut s = Settings {
        profile: Profile::Cmd,
        args: Vec::new(),
        cwd: None,
        size: xiu_pty::Size::cells(120, 30),
        flags: 0,
        cursor: (7, 7),
        reply: true,
    };
    let mut live: Option<Live> = None;
    let mut forced = false;
    for step in steps {
        match step {
            Step::Profile(name) => {
                s.profile = Profile::named(&name).ok_or(format!("unknown profile {name}"))?;
                s.args.clear();
            }
            Step::Arg(a) => s.args.push(a),
            Step::Cwd(c) => s.cwd = Some(base.join(c)),
            Step::Size(c, r) => s.size = xiu_pty::Size::cells(c, r),
            Step::Flags(f) => {
                Flags::spike(f)?;
                s.flags = f;
            }
            Step::Cursor(r, c) => s.cursor = (r, c),
            Step::Reply(on) => s.reply = on,
            Step::QuietErrors => {
                quiet_errors();
                rec.lock().note(
                    "n",
                    "children inherit SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX",
                );
            }
            Step::Start => {
                if let Some(l) = live.take() {
                    forced |= finish(l, &rec);
                }
                live = Some(start(&api, &s, &block, &rec, &host)?);
            }
            Step::Send(bytes) => {
                let l = live.as_mut().ok_or("send before start")?;
                rec.lock().bytes("i", &bytes);
                let admitted = l.session.key(&bytes);
                if admitted != xiu_pty::rules::Admit::Queued {
                    rec.lock().note("n", &format!("input {admitted:?}"));
                }
            }
            Step::Quiet { ms, max_ms } => {
                let l = live.as_mut().ok_or("quiet before start")?;
                let quiet = Duration::from_millis(ms);
                let began = Instant::now();
                let until = began + Duration::from_millis(max_ms);
                loop {
                    l.pump(Duration::from_millis(20));
                    let last = l.state.with(|st| st.last_output);
                    let now = Instant::now();
                    if l.output_ended || quiet_enough(last, began, now, quiet) {
                        break;
                    }
                    if now >= until {
                        rec.lock()
                            .note("n", &format!("still writing after {max_ms} ms"));
                        break;
                    }
                }
            }
            Step::Expect { max_ms, text } => {
                let l = live.as_mut().ok_or("expect before start")?;
                let want = text.into_bytes();
                let found = l.wait_until(Duration::from_millis(max_ms), |l| {
                    l.output_ended
                        || l.state
                            .with(|st| st.seen.windows(want.len()).any(|w| w == want))
                });
                if !found {
                    rec.lock()
                        .note("n", &format!("expected text not seen in {max_ms} ms"));
                }
            }
            Step::Sleep(ms) => {
                if let Some(l) = live.as_mut() {
                    let until = Instant::now() + Duration::from_millis(ms);
                    while Instant::now() < until {
                        l.pump(until.saturating_duration_since(Instant::now()));
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(ms));
                }
            }
            Step::Resize(c, r) => {
                let l = live.as_mut().ok_or("resize before start")?;
                rec.lock().note("r", &format!("{c}x{r}"));
                l.session.resize(xiu_pty::Size::cells(c, r));
            }
            Step::Mark(text) => rec.lock().note("n", &text),
            Step::Close => {
                let l = live.as_mut().ok_or("close before start")?;
                rec.lock().note("n", "close (rule 6's gate)");
                l.session.close().map_err(|e| e.to_string())?;
                l.wait_until(CLOSE_AFTER + Duration::from_secs(5), |l| l.closed);
            }
            Step::CloseAtOnce => {
                let l = live.as_mut().ok_or("close-at-once before start")?;
                let since = l.started.elapsed().as_secs_f64() * 1000.0;
                let wrote = l.state.with(|st| st.bytes);
                rec.lock().note(
                    "n",
                    &format!("close without the gate, {since:.1} ms after the start, {wrote} bytes of output so far"),
                );
                l.session
                    .close_without_its_gate_for_c1()
                    .map_err(|e| e.to_string())?;
                l.wait_until(CLOSE_AFTER + Duration::from_secs(5), |l| l.closed);
            }
            Step::CloseAtFirstOutput { max_ms } => {
                let l = live.as_mut().ok_or("close-at-first-output before start")?;
                l.wait_until(Duration::from_millis(max_ms), |l| {
                    l.output_ended || l.state.with(|st| st.first_output.is_some())
                });
                let (first, wrote) = l.state.with(|st| (st.first_output, st.bytes));
                let note = first_output_close(l.started, first, wrote, Instant::now(), max_ms);
                rec.lock().note("n", &note);
                l.session.close().map_err(|e| e.to_string())?;
                l.wait_until(CLOSE_AFTER + Duration::from_secs(5), |l| l.closed);
            }
            Step::End => {
                if let Some(l) = live.take() {
                    forced |= finish(l, &rec);
                }
            }
        }
        rec.lock().flush();
    }
    if let Some(l) = live.take() {
        forced |= finish(l, &rec);
    }
    rec.lock().flush();
    Ok(forced)
}

fn start(
    api: &Arc<Api>,
    s: &Settings,
    block: &[u16],
    rec: &Shared,
    host: &str,
) -> Result<Live, String> {
    let before = winlist::visible();
    let watch =
        winlist::Watch::start(before.clone()).map_err(|e| format!("the window watch: {e}"))?;
    let path =
        program(s.profile, &SystemProbe).map_err(|e| format!("{}: {e}", s.profile.name()))?;
    let flags = Flags::spike(s.flags)?;
    let start = Start {
        program: path.clone(),
        args: s.args.clone(),
        cwd: s.cwd.clone(),
        env: block.to_vec(),
        size: s.size,
        flags,
    };
    let t = Instant::now();
    let spawned =
        conpty::spawn(api, &start).map_err(|e| format!("start {}: {e}", s.profile.name()))?;
    let spawn_ms = t.elapsed().as_secs_f64() * 1000.0;
    let pid = spawned.pid();
    rec.lock().note(
        "s",
        &format!(
            "session: profile {} ({path}), {} arguments, {}x{}, flags 0x{:X}, {host}, pid {pid}, spawned in \
             {spawn_ms:.1} ms, {} visible windows before",
            s.profile.name(),
            s.args.len(),
            s.size.cols,
            s.size.rows,
            flags.raw(),
            before.len()
        ),
    );
    log::info!(
        "term.open: profile {}, program {path}, {} arguments, pid {pid}, {}x{}, flags 0x{:X}, {spawn_ms:.1} ms",
        s.profile.name(),
        s.args.len(),
        s.size.cols,
        s.size.rows,
        flags.raw()
    );
    let state = Arc::new(FairLock::new(Recorder {
        rec: rec.clone(),
        scanner: Scanner::default(),
        reply: s.reply,
        cursor: s.cursor,
        last_output: Instant::now(),
        first_output: None,
        bytes: 0,
        seen: Vec::new(),
    }));
    let (tx, rx) = mpsc::channel();
    let tx = parking_lot::Mutex::new(tx);
    let notify: Notify = Arc::new(move |e| {
        let _ = tx.lock().send(e);
    });
    let session = Session::start(spawned, state.clone(), notify, Arc::new(SystemClock::new()))
        .map_err(|e| format!("threads: {e}"))?;
    Ok(Live {
        session,
        state,
        events: rx,
        exited: None,
        output_ended: false,
        closed: false,
        close_ignored: false,
        feed_failed: false,
        before,
        watch: Some(watch),
        started: Instant::now(),
    })
}

/// The tab's processes for the recording: their pids and names, or that they cannot be told.
fn listed(running: Option<Vec<xiu_pty::Proc>>) -> String {
    match running {
        Some(list) => format!(
            "{:?}",
            list.iter()
                .map(|p| format!("{} {}", p.pid, p.name))
                .collect::<Vec<_>>()
        ),
        None => "unknown (no job, or it could not be read)".into(),
    }
}

/// Ends a session cleanly: the close (if not asked yet), the child's end, the output's end. Only a child that
/// outlives its close by the session's watch ([`CLOSE_WATCH`], told by [`Event::CloseIgnored`]) is ended forcibly,
/// and that is said. True when something was forced.
fn finish(mut l: Live, rec: &Shared) -> bool {
    let mut forced = false;
    let pid = l.session.pid();
    // the shell's own exit first, if the script asked it to exit
    l.wait_until(Duration::from_secs(5), |l| l.exited.is_some());
    if !l.closed {
        let _ = l.session.close();
        l.wait_until(CLOSE_AFTER + Duration::from_secs(5), |l| l.closed);
    }
    l.wait_until(CLOSE_WATCH + Duration::from_secs(5), |l| {
        l.exited.is_some() || l.close_ignored
    });
    if l.exited.is_none() {
        let msg = format!(
            "pid {pid} still runs {} s after its close (processes {}): ended forcibly (TerminateJobObject, code 1)",
            CLOSE_WATCH.as_secs(),
            listed(l.session.running())
        );
        log::warn!("term.close: {msg}");
        rec.lock().note("n", &msg);
        if let Err(e) = l.session.end_forcibly() {
            log::error!("term.close: the forced end failed: {e}");
        }
        forced = true;
        l.wait_until(Duration::from_secs(5), |l| l.exited.is_some());
    }
    let output_done = l.wait_until(Duration::from_secs(10), |l| l.output_ended);
    let left = l.session.running();
    let ran = l.started.elapsed().as_secs_f64();
    let ended = l.exited.unwrap_or(Ended::Unknown);
    let how = if forced {
        "ended forcibly (TerminateJobObject, code 1)".to_string()
    } else {
        format!("{} ({})", ended.words(), ended.kind())
    };
    let mut appeared = l.watch.take().map(winlist::Watch::stop).unwrap_or_default();
    winlist::note_new(&mut appeared, &l.before, &winlist::visible());
    let consoles = appeared
        .iter()
        .filter(|w| winlist::is_console_class(&w.class))
        .count();
    let windows: Vec<String> = appeared
        .iter()
        .map(|w| {
            let name = conpty::process_name(w.pid).unwrap_or_else(|| "?".into());
            format!("{} ({name})", w.class)
        })
        .collect();
    {
        let mut r = rec.lock();
        if l.feed_failed {
            r.note(
                "n",
                "the recorder's state failed on a chunk: the rest of the output was discarded",
            );
        }
        r.note(
            "x",
            &format!(
                "ended: pid {pid} {how}, ran {ran:.2} s, output ended: {output_done}, processes left in the job: \
                 {}, forced: {forced}",
                listed(left.clone())
            ),
        );
        r.note(
            "w",
            &format!(
                "windows that appeared before, during (listed every {} ms) or after the session: {} ({consoles} of \
                 a console's class) {windows:?}",
                winlist::WATCH_EVERY.as_millis(),
                appeared.len()
            ),
        );
        r.flush();
    }
    log::info!(
        "term.exit: pid {pid}, {how}, ran {ran:.2} s; output ended {output_done}; {} left in the job; new windows \
         {} ({consoles} console); forced {forced}",
        left.map_or_else(|| "unknown".to_string(), |v| v.len().to_string()),
        appeared.len()
    );
    if output_done {
        l.session.join();
    } else {
        log::warn!(
            "term.close: pid {pid}'s output did not end; its threads are left to the process's end"
        );
    }
    forced
}

/// `quiet`'s test: `quiet` has passed with no output, counted from the later of the last output and the step's
/// start (a resize that brings no output still waits its full time).
fn quiet_enough(last_output: Instant, began: Instant, now: Instant, quiet: Duration) -> bool {
    now.duration_since(last_output.max(began)) >= quiet
}

/// `close-at-first-output`'s note: when the first chunk came, and when the close was asked after it; or that none
/// came within the wait, so the close goes through the gate's time half.
fn first_output_close(
    started: Instant,
    first: Option<Instant>,
    wrote: usize,
    now: Instant,
    max_ms: u64,
) -> String {
    let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64() * 1000.0;
    match first {
        Some(f) => format!(
            "close at the first output: the first chunk {:.2} ms after the start, the close asked {:.2} ms after it \
             ({:.2} ms after the start), {wrote} bytes of output so far",
            ms(started, f),
            ms(f, now),
            ms(started, now)
        ),
        None => format!(
            "close at the first output: no output in {max_ms} ms ({:.2} ms after the start): the graceful close \
             anyway, through the gate's time half",
            ms(started, now)
        ),
    }
}

/// Whether the recorder itself has a console (M7: the window check means most from a console-less recorder, as
/// `liminal-xiu.exe` is): named in each recording's header.
fn console_words(has_console: bool) -> &'static str {
    if has_console {
        "the recorder has a console"
    } else {
        "the recorder has no console (started detached, as a GUI program is)"
    }
}

fn has_console() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleProcessList;
    let mut pids = [0u32; 4];
    // SAFETY: a buffer of 4 process ids and its length; 0 means no console is attached.
    unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) != 0 }
}

fn quiet_errors() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
    };
    // SAFETY: a process-wide mode with fixed flags; children inherit it.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_counts_from_the_steps_start_when_the_last_output_is_older() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        // output long ago, the step just begun: not quiet yet
        assert!(!quiet_enough(t0, t0 + ms(1000), t0 + ms(1100), ms(800)));
        assert!(quiet_enough(t0, t0 + ms(1000), t0 + ms(1800), ms(800)));
        // output during the step: counted from it
        assert!(!quiet_enough(
            t0 + ms(1500),
            t0 + ms(1000),
            t0 + ms(1800),
            ms(800)
        ));
    }

    /// The C1 addendum (M6): the close at the first output says when the chunk came and how soon the close
    /// followed it; with no output it says so and names the gate's time half.
    #[test]
    fn the_first_outputs_close_says_when_and_how_soon() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let seen = first_output_close(t0, Some(t0 + ms(12)), 19, t0 + ms(13), 10_000);
        assert!(
            seen.contains("the first chunk 12.00 ms after the start")
                && seen.contains("the close asked 1.00 ms after it (13.00 ms after the start)")
                && seen.contains("19 bytes"),
            "{seen}"
        );
        let none = first_output_close(t0, None, 0, t0 + ms(10_000), 10_000);
        assert!(
            none.contains("no output in 10000 ms") && none.contains("the gate's time half"),
            "{none}"
        );
    }

    /// The C1 addendum (M6): the recorder keeps the time of the reader's first chunk, not a later one's. Its two
    /// files go to the system's temporary folder and are removed after.
    #[test]
    fn the_first_chunks_time_is_kept() {
        let dir = std::env::temp_dir();
        let name = format!("xiu-pty-host-first-output-{}", std::process::id());
        let (exact, text) = (
            dir.join(format!("{name}.jsonl")),
            dir.join(format!("{name}.txt")),
        );
        let rec: Shared = Arc::new(parking_lot::Mutex::new(Rec {
            exact: BufWriter::new(File::create(&exact).unwrap()),
            text: BufWriter::new(File::create(&text).unwrap()),
            t0: Instant::now(),
        }));
        let mut r = Recorder {
            rec,
            scanner: Scanner::default(),
            reply: false,
            cursor: (1, 1),
            last_output: Instant::now(),
            first_output: None,
            bytes: 0,
            seen: Vec::new(),
        };
        let before = Instant::now();
        r.feed(b"\x1b[?9001h", &mut Vec::new());
        let first = r.first_output.expect("the first chunk's time");
        std::thread::sleep(Duration::from_millis(5));
        r.feed(b"PS> ", &mut Vec::new());
        assert!(first >= before && r.first_output == Some(first) && r.last_output > first);
        assert_eq!(r.bytes, 12);
        drop(r);
        let _ = (std::fs::remove_file(exact), std::fs::remove_file(text));
    }

    /// The C1 addendum (M7): each header says whether the recorder had a console, and this test binary has one
    /// or not as cargo started it, so only the words are pinned, and that the header carries them.
    #[test]
    fn the_header_says_whether_the_recorder_has_a_console() {
        assert_eq!(console_words(true), "the recorder has a console");
        assert!(console_words(false).starts_with("the recorder has no console"));
        let source = include_str!("record.rs").replace("\r\n", "\n");
        let header = source
            .split("rec.lock().note(\n        \"h\",")
            .nth(1)
            .unwrap();
        let header = header.split(");\n").next().unwrap();
        assert!(header.contains("{console}"), "{header}");
        let _ = has_console();
    }
}
