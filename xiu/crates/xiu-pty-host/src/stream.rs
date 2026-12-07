//! The stream's mode (design §4.4; 0.23.2): the pty host's side of `xiu-stream`, over any reader and writer, with
//! the pty's start behind [`Starter`], so the whole order is tested with stand-ins and starts nothing.
//!
//! - **The order:** the host says hello at once; the client's hello must come within 5 s, naming protocol 1 and a
//!   profile; the host resolves the profile itself, from its own list, starts the shell and says `started`, or
//!   `ended` with the reason (an unknown profile, another protocol, no hello) and starts nothing.
//! - **The host only carries bytes:** output goes out exactly as read, in frames of at most 64 KiB; the client's
//!   emulator answers every query.
//! - **Flow control:** at most 2 MiB of output unacknowledged; past it the host stops reading the pty, whose buffer
//!   then fills, and the program waits. The wait ends with an ack or the close, so a close never hangs on it.
//!   Input has a credit of its own (review B1): the client keeps at most 256 KiB the host has not handed to the pty,
//!   and the host says what it took (`input taken`); a client past its credit is refused. The loop never stops
//!   hearing its client, so a close, an ack or the stream's end is heard whatever input waits.
//! - **The close (§14):** "interrupt then close" drops the input not yet written and sends Ctrl+C next; the hang-up
//!   once the job ends. A job still running 10 s later is said unasked (`busy`), and the window asks again: close
//!   now, or cancel (the job keeps running). A shutdown never asks.
//! - **Its end:** once the shell has ended and its output is sent (`ended`, then exit); or when its standard input
//!   ends (whoever started it is gone): the hang-up, a wait of up to 5 s for the exit status, `ended` if it still
//!   can, then exit. A refused message is said in words (a notice), and ends the stream the same way. It is never
//!   left running.
//! - **Logging:** records only, as `log` frames (design §15): never a frame's bytes, what was typed, a title or an
//!   argument.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use xiu_pty::rules::{Admit, Clock, FairLock};
use xiu_pty::session::{Event, Feed, Notify, Session};
use xiu_pty::{Ended, Size, Spawned};
use xiu_stream::hello::{CLIENT_HELLO_WAIT, check_protocol};
use xiu_stream::msg::output_frames;
use xiu_stream::{
    Agreed, Client, CloseMode, EndKind, Host, InputCredit, PROTOCOL, Reader, Refused, Window,
};

/// How long the host waits for the shell's exit status after the hang-up, before it says `ended` and exits.
pub const EXIT_WAIT: Duration = Duration::from_secs(5);
/// How long "interrupt then close" waits for the job to end after Ctrl+C (design §14).
pub const INTERRUPT_WAIT: Duration = Duration::from_secs(10);
/// The console's close, sign-out or shutdown leave Windows' handler about 4.5 s (review m9): Ctrl+C, this wait, the
/// hang-up, then [`CONSOLE_EXIT_WAIT`] for the exit status.
pub const CONSOLE_INTERRUPT_WAIT: Duration = Duration::from_secs(3);
pub const CONSOLE_EXIT_WAIT: Duration = Duration::from_secs(1);
/// How often the main loop looks at its clock while nothing comes.
const TICK: Duration = Duration::from_millis(20);
/// How often a close under way reads what still runs (review m14: a scan of `/proc` or the job each time).
pub const LOOK_EVERY: Duration = Duration::from_millis(200);
/// The longest version or profile name a hello may carry, in printable ASCII (review m6).
pub const HELLO_NAME_MAX: usize = 64;

/// A started shell.
pub struct Started {
    pub spawned: Spawned,
    /// The program's full path (logged: a path is not an argument) and its argument count.
    pub program: String,
    pub arg_count: usize,
    /// What still runs besides the idle shell, by name; `None` when it cannot be read.
    pub busy: Box<dyn Fn() -> Option<Vec<String>> + Send>,
}

/// How a shell is started on this host's system, from a profile's name.
pub trait Starter {
    /// The profile's display name, or `None` for a name this host does not know.
    fn profile(&self, name: &str) -> Option<String>;
    /// Starts the profile at `size` (clamped), in `folder` when one was given ("New tab here"); an error's words.
    fn start(&self, name: &str, size: Size, folder: Option<&str>) -> Result<Started, String>;
}

/// The outgoing side, shared by the main loop, the pty's reader (output) and the logger. Once a write fails (the
/// client is gone) nothing more is written.
#[derive(Clone)]
pub struct Out {
    inner: Arc<Mutex<Box<dyn Write + Send>>>,
    gone: Arc<AtomicBool>,
}

impl Out {
    pub fn new(w: Box<dyn Write + Send>) -> Out {
        Out {
            inner: Arc::new(Mutex::new(w)),
            gone: Arc::new(AtomicBool::new(false)),
        }
    }

    /// One frame's bytes, whole.
    pub fn frame(&self, frame: &[u8]) -> bool {
        if self.gone.load(Ordering::Acquire) {
            return false;
        }
        let mut w = self.inner.lock();
        let ok = w.write_all(frame).and_then(|_| w.flush()).is_ok();
        if !ok {
            self.gone.store(true, Ordering::Release);
        }
        ok
    }

    pub fn send(&self, m: &Host) -> bool {
        self.frame(&m.encode())
    }

    #[cfg(test)]
    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }
}

/// The window of unacknowledged output, and the pty reader's wait on it.
#[derive(Default)]
pub struct Gate {
    state: Mutex<(Window, bool)>,
    changed: Condvar,
}

impl Gate {
    fn sent(&self, n: usize) {
        self.state.lock().0.sent_output(n);
    }
    fn ack(&self, n: u32) {
        self.state.lock().0.ack(n);
        self.changed.notify_all();
    }
    /// The close opens the gate for good: the reader must reach its read to see the close.
    fn close(&self) {
        self.state.lock().1 = true;
        self.changed.notify_all();
    }
    /// Waits until the window has room (or the tab is closing): how much a read may take (review m11), `None` once
    /// closing (a read then takes anything, to reach the close).
    fn wait_room(&self) -> Option<usize> {
        let mut st = self.state.lock();
        while !st.0.open() && !st.1 {
            self.changed.wait(&mut st);
        }
        if st.1 {
            None
        } else {
            Some(usize::try_from(st.0.room()).unwrap_or(usize::MAX))
        }
    }
    #[cfg(test)]
    pub fn ack_for_test(&self, n: u32) {
        self.ack(n);
    }
    #[cfg(test)]
    pub fn unacked(&self) -> u64 {
        self.state.lock().0.unacked()
    }
}

/// The pty's reader behind the window: it reads only while the window is open (or the tab is closing), and at most
/// what the window has left.
struct Gated {
    inner: Box<dyn Read + Send>,
    gate: Arc<Gate>,
}

impl Read for Gated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = match self.gate.wait_room() {
            Some(room) => buf.len().min(room),
            None => buf.len(),
        };
        self.inner.read(&mut buf[..n])
    }
}

/// The host's [`Feed`]: output forwarded exactly as read, counted against the window.
struct Forward {
    out: Out,
    gate: Arc<Gate>,
}

impl Feed for Forward {
    fn feed(&mut self, chunk: &[u8], _replies: &mut Vec<Vec<u8>>) {
        forward(&self.out, &self.gate, chunk);
    }
}

/// Output as frames, counted against the window before they go (review m11: an ack of them can come at once): the
/// only place the window moves (objects' 2.3).
fn forward(out: &Out, gate: &Gate, chunk: &[u8]) {
    gate.sent(chunk.len());
    for f in output_frames(chunk) {
        out.frame(&f);
    }
}

#[cfg(test)]
pub fn forward_for_test(out: &Out, gate: &Gate, chunk: &[u8]) {
    forward(out, gate, chunk);
}

/// What the main loop hears.
enum Heard {
    Client(Client),
    Refused(Refused),
    InputEnded,
    Session(Event),
}

/// Reads the stream's frames from `input` on a thread of its own and hands each message to the main loop. The
/// hello's capabilities are agreed here, before the next frame is read, so a reserved type that was agreed is never
/// refused by a race. Input past the client's credit (against what the loop has taken, in `taken`) is refused here,
/// so the host never holds more than the credit (review B1).
fn read_input(mut input: Box<dyn Read + Send>, tx: Sender<Heard>, taken: Arc<AtomicU64>) {
    let mut reader = Reader::new();
    let mut agreed = Agreed::none();
    let mut credit = InputCredit::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match input.read(&mut buf) {
            Ok(0) | Err(_) => {
                let _ = tx.send(Heard::InputEnded);
                return;
            }
            Ok(n) => n,
        };
        reader.push(&buf[..n]);
        loop {
            match reader.next_frame() {
                Ok(None) => break,
                Ok(Some((ty, payload))) => match Client::decode(ty, &payload, &agreed) {
                    Ok(m) => {
                        if let Client::Hello { caps, .. } = &m {
                            agreed = Agreed::with(caps);
                        }
                        if let Client::Input(b) = &m {
                            credit.taken_total(taken.load(Ordering::Acquire));
                            if !credit.received(b.len()) {
                                let _ = tx.send(Heard::Refused(Refused::PastCredit(credit.held())));
                                return;
                            }
                        }
                        if tx.send(Heard::Client(m)).is_err() {
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Heard::Refused(e));
                        return;
                    }
                },
                Err(e) => {
                    let _ = tx.send(Heard::Refused(e));
                    return;
                }
            }
        }
    }
}

/// How the host's run ended, for its `pty.host` record and the tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEnd {
    /// The shell ended and `ended` was sent.
    ShellEnded(Ended),
    /// No shell started: the reason, sent as `ended` (not started).
    NotStarted(String),
    /// The client went away (its input ended) or was refused: the shell was hung up; its end, if it came in time.
    Hungup(Option<Ended>),
    /// Asked to stop (SIGTERM, the console's shutdown): interrupted, then closed.
    Shutdown(Option<Ended>),
}

/// A run's parts beside the stream: the starter, the clock, and a flag the signal handlers raise.
pub struct Ctx {
    pub starter: Box<dyn Starter + Send>,
    pub clock: Arc<dyn Clock>,
    /// Raised when the host is asked to stop ([`crate::signals::STOP`]): one of its `STOP_*` kinds.
    pub shutdown: &'static AtomicU8,
    pub version: String,
    /// The tests' view of the loop: each session event once the loop has handled it, so a test orders itself after
    /// it rather than racing the host's threads (review m2).
    #[cfg(test)]
    pub handled: Option<Sender<Event>>,
}

fn end_of(e: Ended) -> (i32, EndKind) {
    match e {
        Ended::Exit(c) => (c, EndKind::Exit),
        Ended::Signal(s) => (s, EndKind::Signal),
        Ended::Status(c) => (c as i32, EndKind::NtStatus),
        Ended::Unknown => (0, EndKind::Unknown),
    }
}

fn not_started(out: &Out, why: String) -> HostEnd {
    out.send(&Host::Ended {
        status: 0,
        kind: EndKind::NotStarted,
        text: why.clone(),
    });
    HostEnd::NotStarted(why)
}

/// A hello's version or profile name: 1 to [`HELLO_NAME_MAX`] bytes of printable ASCII (review m6), so a record or
/// an `ended` naming it can never be forged into another record, nor pass the frame's limit.
fn hello_name_ok(name: &str) -> bool {
    (1..=HELLO_NAME_MAX).contains(&name.len()) && name.bytes().all(|b| (0x20..0x7F).contains(&b))
}

/// Serves one tab: the stream on `input` and `out` until the shell ends or the client goes.
pub fn serve(input: Box<dyn Read + Send>, out: Out, ctx: Ctx) -> HostEnd {
    let (tx, rx) = mpsc::channel::<Heard>();
    let reader_tx = tx.clone();
    let taken = Arc::new(AtomicU64::new(0));
    let reader_taken = taken.clone();
    let reading = std::thread::Builder::new()
        .name("xiu-host-input".into())
        .spawn(move || read_input(input, reader_tx, reader_taken));
    if let Err(e) = reading {
        log::error!("pty.host: its input's thread could not start ({e})");
        return not_started(&out, "the host could not start its input's thread".into());
    }
    // the client's hello, within 5 s on the host's clock: the deadline is taken before the host's own hello goes, so
    // it never falls later than 5 s after a hello the client has seen (review m2)
    let deadline = xiu_stream::Deadline::after(ctx.clock.now(), CLIENT_HELLO_WAIT);
    out.send(&Host::Hello {
        protocol: PROTOCOL,
        version: ctx.version.clone(),
        caps: xiu_stream::hello::offered(),
    });
    let (profile, size, folder) = loop {
        if ctx.shutdown.load(Ordering::Acquire) != crate::signals::RUN {
            // asked to stop before the client's hello: nothing starts (review m3)
            return not_started(&out, "the host was asked to stop".into());
        }
        if deadline.passed(ctx.clock.now()) {
            return not_started(&out, "no hello from the client within 5 s".into());
        }
        match rx.recv_timeout(TICK) {
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Heard::InputEnded) => {
                return HostEnd::NotStarted("the client went away before its hello".into());
            }
            Ok(Heard::Refused(e)) => return not_started(&out, e.words()),
            Ok(Heard::Client(Client::Hello {
                protocol,
                version,
                size,
                profile,
                folder,
                caps,
            })) => {
                if let Err(e) = check_protocol(protocol) {
                    return not_started(&out, e.words());
                }
                if !hello_name_ok(&version) || !hello_name_ok(&profile) {
                    return not_started(
                        &out,
                        format!(
                            "a hello whose version or profile is not 1 to {HELLO_NAME_MAX} printable characters"
                        ),
                    );
                }
                log::info!(
                    "pty.host: client {version:?}, {} capabilities offered, {} agreed",
                    caps.len(),
                    Agreed::with(&caps).names().len()
                );
                break (profile, size, folder);
            }
            Ok(Heard::Client(m)) => {
                return not_started(&out, Refused::OutOfOrder(m.ty()).words());
            }
            Ok(Heard::Session(_)) => continue,
        }
    };
    let Some(display) = ctx.starter.profile(&profile) else {
        return not_started(&out, format!("this host has no profile named {profile:?}"));
    };
    let size = Size {
        cols: size.cols,
        rows: size.rows,
        px_width: size.px_width,
        px_height: size.px_height,
    }
    .clamped();
    let spawn_at = ctx.clock.now();
    let started = match ctx.starter.start(&profile, size, folder.as_deref()) {
        Ok(s) => s,
        Err(why) => return not_started(&out, why),
    };
    let Started {
        spawned,
        program,
        arg_count,
        busy,
    } = started;
    let pid = spawned.pid();
    let gate = Arc::new(Gate::default());
    let (reader, writer, pty) = spawned.into_parts();
    let spawned = Spawned::new(
        Box::new(Gated {
            inner: reader,
            gate: gate.clone(),
        }),
        writer,
        pty,
    );
    let state = Arc::new(FairLock::new(Forward {
        out: out.clone(),
        gate: gate.clone(),
    }));
    let session_tx = Mutex::new(tx.clone());
    let notify: Notify = Arc::new(move |e| {
        let _ = session_tx.lock().send(Heard::Session(e));
    });
    let session = match Session::start(spawned, state, notify, ctx.clock.clone()) {
        Ok(s) => s,
        Err(e) => return not_started(&out, format!("the tab's threads could not start ({e})")),
    };
    log::info!(
        "term.open: profile {profile:?}, program {program}, {arg_count} arguments, pid {pid}, {}x{}, {} ms to spawn",
        size.cols,
        size.rows,
        ctx.clock.now().saturating_sub(spawn_at).as_millis()
    );
    out.send(&Host::Started {
        cols: size.cols,
        rows: size.rows,
        name: display,
    });
    drop(tx);
    let mut tab = Tab {
        out: &out,
        ctx: &ctx,
        session: &session,
        gate: &gate,
        busy: busy.as_ref(),
        taken: &taken,
        pending: Default::default(),
        pending_bytes: 0,
        dropped: 0,
        credit: InputCredit::new(),
        closing: None,
        hung_up_at: None,
        exit_wait: EXIT_WAIT,
    };
    tab.run(&rx)
}

/// A close under way.
#[derive(Clone, Copy, Debug)]
struct Close {
    /// When it began (or was given more time).
    since: Duration,
    /// Whether Ctrl+C went first.
    interrupted: bool,
    why: Closing,
    /// Whether the job outliving Ctrl+C was said (`busy`, unasked): the window then asks again.
    told: bool,
    /// When what still runs was last read, and whether it was idle then (review m14).
    looked: Option<(Duration, bool)>,
}

impl Close {
    fn new(now: Duration, interrupted: bool, why: Closing) -> Close {
        Close {
            since: now,
            interrupted,
            why,
            told: false,
            looked: None,
        }
    }
}

/// The tab's loop, once the shell runs, and what it keeps.
struct Tab<'a> {
    out: &'a Out,
    ctx: &'a Ctx,
    session: &'a Session,
    gate: &'a Gate,
    busy: &'a (dyn Fn() -> Option<Vec<String>> + Send),
    /// What the loop has taken of the client's input, for the input thread's check of its credit.
    taken: &'a AtomicU64,
    /// Input the pty's queue could not take yet, in order (at most the client's credit).
    pending: std::collections::VecDeque<Vec<u8>>,
    pending_bytes: usize,
    /// Input the host dropped (at a close): taken, as far as the credit goes.
    dropped: u64,
    credit: InputCredit,
    closing: Option<Close>,
    hung_up_at: Option<Duration>,
    exit_wait: Duration,
}

impl Tab<'_> {
    fn run(&mut self, rx: &Receiver<Heard>) -> HostEnd {
        let mut exit: Option<Ended> = None;
        let mut output_ended = false;
        let mut input_open = true;
        loop {
            self.feed_pending();
            self.tell_taken();
            let now = self.ctx.clock.now();
            if exit.is_some() && output_ended {
                let e = exit.unwrap_or(Ended::Unknown);
                let (status, kind) = end_of(e);
                self.out.send(&Host::Ended {
                    status,
                    kind,
                    text: e.words(),
                });
                return match self.closing.map(|c| c.why) {
                    Some(Closing::Shutdown { .. }) => HostEnd::Shutdown(Some(e)),
                    Some(Closing::Gone) => HostEnd::Hungup(Some(e)),
                    _ => HostEnd::ShellEnded(e),
                };
            }
            let stop = self.ctx.shutdown.load(Ordering::Acquire);
            if stop != crate::signals::RUN
                && !matches!(self.closing.map(|c| c.why), Some(Closing::Shutdown { .. }))
            {
                // signing out or shutting down (§14): Ctrl+C, then the close when the job ends or the time is up
                log::info!("term.close: the host is asked to stop; interrupt, then close");
                let console = stop == crate::signals::STOP_CONSOLE;
                if console {
                    self.exit_wait = CONSOLE_EXIT_WAIT;
                }
                if self.hung_up_at.is_none() {
                    self.interrupt();
                }
                self.closing = Some(Close::new(now, true, Closing::Shutdown { console }));
            }
            self.step_close(now);
            if let Some(at) = self.hung_up_at
                && now.saturating_sub(at) >= self.exit_wait
            {
                // the exit status did not come in time: said as unknown, and the host goes
                log::warn!(
                    "term.close: pid {} still runs {} ms after the hang-up; the host ends",
                    self.session.pid(),
                    self.exit_wait.as_millis()
                );
                self.out.send(&Host::Ended {
                    status: 0,
                    kind: EndKind::Unknown,
                    text: format!(
                        "the shell did not end within {} s of the hang-up",
                        self.exit_wait.as_secs()
                    ),
                });
                return match self.closing.map(|c| c.why) {
                    Some(Closing::Shutdown { .. }) => HostEnd::Shutdown(exit),
                    _ => HostEnd::Hungup(exit),
                };
            }
            // the loop always hears its client: input waits within its credit, never in front of a close (B1)
            let heard = match rx.recv_timeout(TICK) {
                Ok(h) => h,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => Heard::InputEnded,
            };
            match heard {
                Heard::Client(Client::Input(bytes)) => {
                    self.credit.received(bytes.len());
                    if self.closing.is_none() {
                        self.pending_bytes += bytes.len();
                        self.pending.push_back(bytes);
                    } else {
                        // a close is under way: no more input reaches the job
                        self.dropped += bytes.len() as u64;
                    }
                }
                Heard::Client(Client::Resize(c)) => self.session.resize(
                    Size {
                        cols: c.cols,
                        rows: c.rows,
                        px_width: c.px_width,
                        px_height: c.px_height,
                    }
                    .clamped(),
                ),
                Heard::Client(Client::Ack(n)) => self.gate.ack(n),
                Heard::Client(Client::Close(mode)) => self.close_asked(mode, now),
                Heard::Client(Client::BusyQuery) => {
                    let names = (self.busy)().unwrap_or_else(|| vec!["?".into()]);
                    self.out.send(&Host::Busy(names));
                }
                // the `xiu` relay comes with 0.23.3; nothing is agreed in 0.23
                Heard::Client(Client::CommandResult { .. })
                | Heard::Client(Client::Agreed { .. }) => {}
                Heard::Client(m @ Client::Hello { .. }) => {
                    self.out
                        .send(&Host::Notice(Refused::OutOfOrder(m.ty()).words()));
                    self.gone(now);
                }
                Heard::Refused(e) => {
                    log::warn!("pty.host: the stream was refused: {}", e.words());
                    self.out.send(&Host::Notice(e.words()));
                    self.gone(now);
                    input_open = false;
                }
                Heard::InputEnded => {
                    if input_open {
                        log::info!("pty.host: the client's stream ended; the shell is hung up");
                    }
                    input_open = false;
                    // whoever started the host is gone: the hang-up now, as a closed terminal does
                    self.gone(now);
                    if self.hung_up_at.is_none() {
                        self.hang_up(now);
                    }
                }
                Heard::Session(e) => {
                    match e {
                        Event::Exited(e) => exit = Some(e),
                        Event::OutputEnded => output_ended = true,
                        Event::FeedFailed => {
                            log::error!(
                                "term.read: the host's forwarding failed; its output is discarded"
                            );
                        }
                        Event::WriteFailed => log::warn!("term.write: the pty took no more input"),
                        Event::CloseIgnored => {
                            log::warn!("term.close: the shell outlived its close")
                        }
                        Event::Output | Event::Closed => self.session.frame_taken(),
                    }
                    #[cfg(test)]
                    if let Some(h) = &self.ctx.handled {
                        let _ = h.send(e);
                    }
                }
            }
        }
    }

    /// The input the pty's queue could not take yet, in order.
    fn feed_pending(&mut self) {
        while let Some(front) = self.pending.front() {
            match self.session.input(front) {
                Admit::Wait => break,
                Admit::Queued => {}
                // the session is closing: the input is dropped, and taken as far as the credit goes
                Admit::Dropped | Admit::Refused => self.dropped += front.len() as u64,
            }
            self.pending_bytes -= front.len();
            self.pending.pop_front();
        }
    }

    /// What the host has taken of the client's input (handed to the pty, or dropped), said once (B1's credit).
    fn tell_taken(&mut self) {
        let total = self.session.input_taken() + self.dropped;
        self.taken.store(total, Ordering::Release);
        self.credit.taken_total(total);
        if let Some(n) = self.credit.tell() {
            self.out.send(&Host::InputTaken(n));
        }
    }

    /// The host's own Ctrl+C (review M1): the input not yet written is dropped (its own and the pty queue's), and
    /// 0x03 goes next, never behind it nor lost to a full queue.
    fn interrupt(&mut self) {
        let held = self.pending_bytes;
        self.dropped += held as u64;
        self.pending.clear();
        self.pending_bytes = 0;
        let queued = self.session.interrupt_input();
        if held + queued > 0 {
            log::info!(
                "term.close: Ctrl+C; {} bytes of input not yet written dropped",
                held + queued
            );
        }
    }

    /// The client went away, or its stream was refused: the close goes on as the hang-up.
    fn gone(&mut self, now: Duration) {
        match &mut self.closing {
            Some(c) => {
                if !matches!(c.why, Closing::Shutdown { .. }) {
                    c.why = Closing::Gone;
                    c.interrupted = false;
                }
            }
            None => self.closing = Some(Close::new(now, false, Closing::Gone)),
        }
    }

    /// The client's close (§14): interrupt then close (again: more time), close now, or the close called off.
    fn close_asked(&mut self, mode: CloseMode, now: Duration) {
        if self.hung_up_at.is_some() {
            return; // hung up already: nothing to interrupt, nothing to call off
        }
        if !matches!(self.closing.map(|c| c.why), None | Some(Closing::Asked)) {
            return; // a shutdown or a client gone decides the close
        }
        match mode {
            CloseMode::InterruptThenClose => {
                // a first close, or more time after the job outlived Ctrl+C: Ctrl+C again, the wait again
                self.interrupt();
                self.closing = Some(Close::new(now, true, Closing::Asked));
            }
            CloseMode::Now => self.closing = Some(Close::new(now, false, Closing::Asked)),
            CloseMode::Cancel => {
                if self.closing.take().is_some() {
                    log::info!("term.close: called off; the job keeps running");
                }
            }
        }
    }

    /// A close under way, on the clock: the hang-up once the job is idle (or at once without Ctrl+C); a job still
    /// running after the wait is said unasked, for the window to ask again (§14), or hung up when shutting down.
    fn step_close(&mut self, now: Duration) {
        if self.hung_up_at.is_some() {
            return;
        }
        let Some(mut c) = self.closing else { return };
        if !c.interrupted {
            self.hang_up(now);
            log::info!("term.close: hung up ({})", c.why.words());
            return;
        }
        // what still runs, read every LOOK_EVERY at most; an unreadable list is never idle (§14)
        let idle = match c.looked {
            Some((at, idle)) if now.saturating_sub(at) < LOOK_EVERY => idle,
            _ => {
                let idle = (self.busy)().is_some_and(|b| b.is_empty());
                c.looked = Some((now, idle));
                idle
            }
        };
        let wait = match c.why {
            Closing::Shutdown { console: true } => CONSOLE_INTERRUPT_WAIT,
            _ => INTERRUPT_WAIT,
        };
        let waited = now.saturating_sub(c.since) >= wait;
        self.closing = Some(c);
        if idle || (waited && matches!(c.why, Closing::Shutdown { .. })) {
            self.hang_up(now);
            log::info!("term.close: hung up ({})", c.why.words());
            return;
        }
        if waited && !c.told {
            // still running after Ctrl+C: the window asks again (close now, or cancel); the host waits for it
            let names = (self.busy)().unwrap_or_else(|| vec!["?".into()]);
            log::info!(
                "term.close: {} processes still run {} s after Ctrl+C; the window asks again",
                names.len(),
                wait.as_secs()
            );
            self.out.send(&Host::Busy(names));
            if let Some(c) = &mut self.closing {
                c.told = true;
            }
        }
    }

    /// The hang-up: the gate opens for good (the reader must reach its read to see the close), then the session's
    /// close.
    fn hang_up(&mut self, now: Duration) {
        self.hung_up_at = Some(now);
        self.gate.close();
        if let Err(e) = self.session.close() {
            log::error!("term.close: the closer could not start ({e})");
        }
    }
}

/// Why a close is under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    /// The client asked (§14's answer, made in the window).
    Asked,
    /// The client went away, or its stream was refused.
    Gone,
    /// SIGTERM, or the console's close, sign-out or shutdown (`console`, with less time).
    Shutdown { console: bool },
}

impl Closing {
    fn words(self) -> &'static str {
        match self {
            Closing::Asked => "the client asked",
            Closing::Gone => "the client went away",
            Closing::Shutdown { .. } => "the host was asked to stop",
        }
    }
}
