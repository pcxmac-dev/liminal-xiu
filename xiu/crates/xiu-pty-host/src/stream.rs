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
//! - **Its end:** once the shell has ended and its output is sent (`ended`, then exit); or when its standard input
//!   ends (whoever started it is gone): the hang-up, a wait of up to 5 s for the exit status, `ended` if it still
//!   can, then exit. A refused message is said in words (a notice), and ends the stream the same way. It is never
//!   left running.
//! - **Logging:** records only, as `log` frames (design §15): never a frame's bytes, what was typed, a title or an
//!   argument.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use xiu_pty::rules::{Admit, Clock, FairLock};
use xiu_pty::session::{Event, Feed, Notify, Session};
use xiu_pty::{Ended, Size, Spawned};
use xiu_stream::hello::{CLIENT_HELLO_WAIT, check_protocol};
use xiu_stream::msg::output_frames;
use xiu_stream::{Agreed, Client, CloseMode, EndKind, Host, PROTOCOL, Reader, Refused, Window};

/// How long the host waits for the shell's exit status after the hang-up, before it says `ended` and exits.
pub const EXIT_WAIT: Duration = Duration::from_secs(5);
/// How long "interrupt then close" waits for the job to end after Ctrl+C (design §14).
pub const INTERRUPT_WAIT: Duration = Duration::from_secs(10);
/// How often the main loop looks at its clock while nothing comes.
const TICK: Duration = Duration::from_millis(20);
/// Input from the stream held while the pty's input queue is full; past it the host stops reading its stream.
const PENDING_CAP: usize = 2 * 1024 * 1024;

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
    fn wait_open(&self) {
        let mut st = self.state.lock();
        while !st.0.open() && !st.1 {
            self.changed.wait(&mut st);
        }
    }
    #[cfg(test)]
    pub fn unacked(&self) -> u64 {
        self.state.lock().0.unacked()
    }
}

/// The pty's reader behind the window: it reads only while the window is open (or the tab is closing).
struct Gated {
    inner: Box<dyn Read + Send>,
    gate: Arc<Gate>,
}

impl Read for Gated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.gate.wait_open();
        self.inner.read(buf)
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

/// Output as frames, counted against the window: the only place the window moves (objects' 2.3).
fn forward(out: &Out, gate: &Gate, chunk: &[u8]) {
    for f in output_frames(chunk) {
        out.frame(&f);
    }
    gate.sent(chunk.len());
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
/// refused by a race.
fn read_input(mut input: Box<dyn Read + Send>, tx: Sender<Heard>) {
    let mut reader = Reader::new();
    let mut agreed = Agreed::none();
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
    /// Raised when the host is asked to stop ([`crate::signals::STOP`]).
    pub shutdown: &'static AtomicBool,
    pub version: String,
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

/// Serves one tab: the stream on `input` and `out` until the shell ends or the client goes.
pub fn serve(input: Box<dyn Read + Send>, out: Out, ctx: Ctx) -> HostEnd {
    let (tx, rx) = mpsc::channel::<Heard>();
    let reader_tx = tx.clone();
    let reading = std::thread::Builder::new()
        .name("xiu-host-input".into())
        .spawn(move || read_input(input, reader_tx));
    if let Err(e) = reading {
        log::error!("pty.host: its input's thread could not start ({e})");
        return not_started(&out, "the host could not start its input's thread".into());
    }
    out.send(&Host::Hello {
        protocol: PROTOCOL,
        version: ctx.version.clone(),
        caps: xiu_stream::hello::offered(),
    });
    // the client's hello, within 5 s on the host's clock
    let deadline = xiu_stream::Deadline::after(ctx.clock.now(), CLIENT_HELLO_WAIT);
    let (profile, size, folder) = loop {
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
                log::info!(
                    "pty.host: client {version}, {} capabilities offered, {} agreed",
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
        "term.open: profile {profile}, program {program}, {arg_count} arguments, pid {pid}, {}x{}, {} ms to spawn",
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
    run_tab(&rx, &out, &ctx, &session, &gate, busy.as_ref())
}

/// The tab's loop, once the shell runs.
fn run_tab(
    rx: &Receiver<Heard>,
    out: &Out,
    ctx: &Ctx,
    session: &Session,
    gate: &Gate,
    busy: &(dyn Fn() -> Option<Vec<String>> + Send),
) -> HostEnd {
    let mut exit: Option<Ended> = None;
    let mut output_ended = false;
    let mut pending: std::collections::VecDeque<Vec<u8>> = Default::default();
    let mut pending_bytes = 0usize;
    // a close under way: when it began, whether Ctrl+C went first, why (for the end), and whether the hang-up went
    let mut closing: Option<(Duration, bool, Closing)> = None;
    let mut hung_up_at: Option<Duration> = None;
    let mut input_open = true;
    loop {
        // the input the pty's queue could not take yet, in order
        while let Some(front) = pending.front() {
            match session.input(front) {
                Admit::Wait => break,
                _ => {
                    pending_bytes -= front.len();
                    pending.pop_front();
                }
            }
        }
        let now = ctx.clock.now();
        if exit.is_some() && output_ended {
            let e = exit.unwrap_or(Ended::Unknown);
            let (status, kind) = end_of(e);
            out.send(&Host::Ended {
                status,
                kind,
                text: e.words(),
            });
            return match closing {
                Some((_, _, Closing::Shutdown)) => HostEnd::Shutdown(Some(e)),
                Some((_, _, Closing::Gone)) => HostEnd::Hungup(Some(e)),
                _ => HostEnd::ShellEnded(e),
            };
        }
        if ctx.shutdown.load(Ordering::Acquire)
            && !matches!(closing, Some((_, _, Closing::Shutdown)))
        {
            // signing out or shutting down (§14): Ctrl+C, then the close when the job ends or the time is up
            log::info!("term.close: the host is asked to stop; interrupt, then close");
            session.input(&[0x03]);
            closing = Some((now, true, Closing::Shutdown));
        }
        if let Some((since, interrupted, why)) = closing
            && hung_up_at.is_none()
        {
            let idle = busy().is_some_and(|b| b.is_empty());
            if !interrupted || idle || now.saturating_sub(since) >= INTERRUPT_WAIT {
                hang_up(session, gate);
                hung_up_at = Some(now);
                log::info!("term.close: hung up ({})", why.words());
            }
        }
        if let Some(at) = hung_up_at
            && now.saturating_sub(at) >= EXIT_WAIT
        {
            // the exit status did not come in time: said as unknown, and the host goes
            log::warn!(
                "term.close: pid {} still runs {} s after the hang-up; the host ends",
                session.pid(),
                EXIT_WAIT.as_secs()
            );
            out.send(&Host::Ended {
                status: 0,
                kind: EndKind::Unknown,
                text: format!(
                    "the shell did not end within {} s of the hang-up",
                    EXIT_WAIT.as_secs()
                ),
            });
            return match closing {
                Some((_, _, Closing::Shutdown)) => HostEnd::Shutdown(exit),
                _ => HostEnd::Hungup(exit),
            };
        }
        if pending_bytes > PENDING_CAP {
            // the stream waits: the pty's input is full
            std::thread::sleep(TICK);
            continue;
        }
        let heard = match rx.recv_timeout(TICK) {
            Ok(h) => h,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => Heard::InputEnded,
        };
        match heard {
            Heard::Client(Client::Input(bytes)) => {
                if closing.is_none() {
                    pending_bytes += bytes.len();
                    pending.push_back(bytes);
                }
            }
            Heard::Client(Client::Resize(c)) => session.resize(
                Size {
                    cols: c.cols,
                    rows: c.rows,
                    px_width: c.px_width,
                    px_height: c.px_height,
                }
                .clamped(),
            ),
            Heard::Client(Client::Ack(n)) => gate.ack(n),
            Heard::Client(Client::Close(mode)) => {
                if closing.is_none() {
                    let interrupt = mode == CloseMode::InterruptThenClose;
                    if interrupt {
                        pending.clear();
                        pending_bytes = 0;
                        session.input(&[0x03]);
                    }
                    closing = Some((now, interrupt, Closing::Asked));
                }
            }
            Heard::Client(Client::BusyQuery) => {
                out.send(&Host::Busy(busy().unwrap_or_else(|| vec!["?".into()])));
            }
            // the `xiu` relay comes with 0.23.3; nothing is agreed in 0.23
            Heard::Client(Client::CommandResult { .. }) | Heard::Client(Client::Agreed { .. }) => {}
            Heard::Client(m @ Client::Hello { .. }) => {
                out.send(&Host::Notice(Refused::OutOfOrder(m.ty()).words()));
                closing.get_or_insert((now, false, Closing::Gone));
            }
            Heard::Refused(e) => {
                log::warn!("pty.host: the stream was refused: {}", e.words());
                out.send(&Host::Notice(e.words()));
                closing.get_or_insert((now, false, Closing::Gone));
                input_open = false;
            }
            Heard::InputEnded => {
                if input_open {
                    log::info!("pty.host: the client's stream ended; the shell is hung up");
                }
                input_open = false;
                // whoever started the host is gone: the hang-up now, as a closed terminal does
                match &mut closing {
                    Some((_, _, why)) => {
                        if *why != Closing::Shutdown {
                            *why = Closing::Gone
                        }
                    }
                    None => closing = Some((now, false, Closing::Gone)),
                }
                if hung_up_at.is_none() {
                    hang_up(session, gate);
                    hung_up_at = Some(now);
                }
            }
            Heard::Session(Event::Exited(e)) => exit = Some(e),
            Heard::Session(Event::OutputEnded) => output_ended = true,
            Heard::Session(Event::FeedFailed) => {
                log::error!("term.read: the host's forwarding failed; its output is discarded");
            }
            Heard::Session(Event::WriteFailed) => {
                log::warn!("term.write: the pty took no more input");
            }
            Heard::Session(Event::CloseIgnored) => {
                log::warn!("term.close: the shell outlived its close");
            }
            Heard::Session(Event::Output | Event::Closed) => session.frame_taken(),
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
    /// SIGTERM or the console's shutdown.
    Shutdown,
}

impl Closing {
    fn words(self) -> &'static str {
        match self {
            Closing::Asked => "the client asked",
            Closing::Gone => "the client went away",
            Closing::Shutdown => "the host was asked to stop",
        }
    }
}

/// The hang-up: the gate opens for good (the reader must reach its read to see the close), then the session's close.
fn hang_up(session: &Session, gate: &Gate) {
    gate.close();
    if let Err(e) = session.close() {
        log::error!("term.close: the closer could not start ({e})");
    }
}
