//! The stream's mode by its order, with stand-ins for the pty, the pipes and the clock: no process, no pty and no
//! pipe of the system (design §16.1). The host runs on a thread of its own; each test plays the client.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use xiu_core::Deployment;
use xiu_pty::rules::Clock;
use xiu_pty::session::Event;
use xiu_pty::{Ended, Proc, Pty, Size, Spawned};
use xiu_stream::msg::RESERVED_HOST;
use xiu_stream::spawn::Grant;
use xiu_stream::{Agreed, Cells, Client, CloseMode, EndKind, Host, PROTOCOL, Reader};

use crate::parent::Parent;
use crate::signals::{STOP_CONSOLE, STOP_TERM};
use crate::stream::{
    CONSOLE_INTERRUPT_WAIT, Ctx, EXIT_WAIT, HostEnd, INTERRUPT_WAIT, LOOK_EVERY, Out, Started,
    Starter, serve,
};

/// A clock the test moves.
#[derive(Default)]
struct FakeClock(Mutex<Duration>);

impl FakeClock {
    fn advance(&self, by: Duration) {
        *self.0.lock() += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        *self.0.lock()
    }
}

/// Bytes handed over chunk by chunk; `None` (or the sender dropped) is the end.
struct ChanReader {
    rx: Receiver<Option<Vec<u8>>>,
    pending: Vec<u8>,
    ended: bool,
    reads: Arc<AtomicUsize>,
}

impl ChanReader {
    fn new(rx: Receiver<Option<Vec<u8>>>) -> (ChanReader, Arc<AtomicUsize>) {
        let reads = Arc::new(AtomicUsize::new(0));
        (
            ChanReader {
                rx,
                pending: Vec::new(),
                ended: false,
                reads: reads.clone(),
            },
            reads,
        )
    }
}

impl Read for ChanReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pending.is_empty() {
            if self.ended {
                return Ok(0);
            }
            match self.rx.recv() {
                Ok(Some(chunk)) => self.pending = chunk,
                Ok(None) | Err(_) => {
                    self.ended = true;
                    return Ok(0);
                }
            }
        }
        self.reads.fetch_add(1, Ordering::SeqCst);
        let n = self.pending.len().min(buf.len());
        buf[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

/// What the host writes, handed to the test.
struct ChanWriter(Sender<Vec<u8>>);

impl Write for ChanWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .send(buf.to_vec())
            .map_err(|_| std::io::Error::other("the client is gone"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A pty: its output's end and its child's end are the test's to give; its close ends the output (a hang-up) and,
/// when told, the child too.
struct FakePty {
    out_tx: Mutex<Sender<Option<Vec<u8>>>>,
    exit_tx: Mutex<Sender<Ended>>,
    exit_rx: Mutex<Option<Receiver<Ended>>>,
    exit_on_close: bool,
    closed: AtomicBool,
    sizes: Mutex<Vec<Size>>,
    running: Mutex<Vec<Proc>>,
    /// The process list cannot be read (`running()` is `None`).
    unreadable: AtomicBool,
    /// How often the process list was read.
    looks: AtomicUsize,
}

impl Pty for FakePty {
    fn pid(&self) -> u32 {
        42
    }
    fn resize(&self, size: Size) -> std::io::Result<()> {
        self.sizes.lock().push(size);
        Ok(())
    }
    fn wait(&self) -> Ended {
        let rx = self.exit_rx.lock().take();
        rx.and_then(|r| r.recv().ok()).unwrap_or(Ended::Unknown)
    }
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let _ = self.out_tx.lock().send(None);
        if self.exit_on_close {
            let _ = self.exit_tx.lock().send(Ended::Signal(1));
        }
    }
    fn close_gated(&self) -> bool {
        false
    }
    fn running(&self) -> Option<Vec<Proc>> {
        self.looks.fetch_add(1, Ordering::SeqCst);
        if self.unreadable.load(Ordering::SeqCst) {
            return None;
        }
        Some(self.running.lock().clone())
    }
    fn end_forcibly(&self) -> std::io::Result<()> {
        panic!("the host never forces");
    }
}

/// What the stand-in starter saw, and the test's ends of the pty it made.
#[derive(Default)]
struct Seen {
    lookups: usize,
    starts: Vec<(String, Size, Option<String>)>,
}

/// The pty's ends a stand-in start hands over once.
type Parts = (ChanReader, Box<dyn Write + Send>, Arc<FakePty>);

struct FakeStarter {
    seen: Arc<Mutex<Seen>>,
    parts: Mutex<Option<Parts>>,
}

impl Starter for FakeStarter {
    fn profile(&self, name: &str) -> Option<String> {
        self.seen.lock().lookups += 1;
        (name == "login").then(|| "login shell".to_string())
    }
    fn start(&self, name: &str, size: Size, folder: Option<&str>) -> Result<Started, String> {
        self.seen
            .lock()
            .starts
            .push((name.into(), size, folder.map(String::from)));
        let (reader, writer, pty) = self.parts.lock().take().ok_or("started twice")?;
        let p = pty.clone();
        Ok(Started {
            spawned: Spawned::new(Box::new(reader), writer, pty),
            program: "/bin/fake".into(),
            arg_count: 0,
            busy: Box::new(move || xiu_pty::running::besides_shell(p.running().as_deref(), 42)),
        })
    }
}

/// Input the pty received; while `held`, a write waits (a program that does not read its input).
#[derive(Clone, Default)]
struct Typed(Arc<Mutex<Vec<u8>>>, Arc<AtomicBool>);

impl Write for Typed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        while self.1.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(2));
        }
        self.0.lock().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Rig {
    to_host: Sender<Option<Vec<u8>>>,
    from_host: Receiver<Vec<u8>>,
    frames: Reader,
    host: Option<JoinHandle<HostEnd>>,
    clock: Arc<FakeClock>,
    pty: Arc<FakePty>,
    /// The pty's output, as the shell writes it.
    shell_out: Sender<Option<Vec<u8>>>,
    shell_exit: Sender<Ended>,
    pty_reads: Arc<AtomicUsize>,
    typed: Typed,
    seen: Arc<Mutex<Seen>>,
    stop: &'static AtomicU8,
    /// The session events the host's loop has handled, in its order.
    handled: Receiver<Event>,
    /// Messages the host said that the test has seen ([`Rig::wait_said`]) but not yet taken, in order.
    held: std::collections::VecDeque<Host>,
}

fn rig(exit_on_close: bool) -> Rig {
    rig_with(exit_on_close, false)
}

/// A rig whose pty takes no input until the test lets it (`typed.1`).
fn rig_with(exit_on_close: bool, held: bool) -> Rig {
    rig_for(
        exit_on_close,
        held,
        Parent {
            deployment: Deployment::Desktop,
            grant: desktop(),
        },
    )
}

fn desktop() -> Grant {
    Grant::new([1; 32], "").unwrap()
}

fn rig_for(exit_on_close: bool, held: bool, parent: Parent) -> Rig {
    let (to_host, host_in) = mpsc::channel();
    let (host_out, from_host) = mpsc::channel();
    let (shell_out, pty_out_rx) = mpsc::channel();
    let (shell_exit, exit_rx) = mpsc::channel();
    let pty = Arc::new(FakePty {
        out_tx: Mutex::new(shell_out.clone()),
        exit_tx: Mutex::new(shell_exit.clone()),
        exit_rx: Mutex::new(Some(exit_rx)),
        exit_on_close,
        closed: AtomicBool::new(false),
        sizes: Mutex::new(Vec::new()),
        running: Mutex::new(Vec::new()),
        unreadable: AtomicBool::new(false),
        looks: AtomicUsize::new(0),
    });
    let (pty_reader, pty_reads) = ChanReader::new(pty_out_rx);
    let typed = Typed::default();
    typed.1.store(held, Ordering::SeqCst);
    let (handled_tx, handled) = mpsc::channel();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let starter = FakeStarter {
        seen: seen.clone(),
        parts: Mutex::new(Some((pty_reader, Box::new(typed.clone()), pty.clone()))),
    };
    let clock = Arc::new(FakeClock::default());
    let stop: &'static AtomicU8 = Box::leak(Box::new(AtomicU8::new(0)));
    let (input, _) = ChanReader::new(host_in);
    let ctx = Ctx {
        starter: Box::new(starter),
        clock: clock.clone(),
        shutdown: stop,
        version: "0.23.2".into(),
        handled: Some(handled_tx),
    };
    let host = thread::spawn(move || {
        serve(
            Box::new(input),
            Out::new(Box::new(ChanWriter(host_out))),
            parent,
            ctx,
        )
    });
    Rig {
        to_host,
        from_host,
        frames: Reader::new(),
        host: Some(host),
        clock,
        pty,
        shell_out,
        shell_exit,
        pty_reads,
        typed,
        seen,
        stop,
        handled,
        held: std::collections::VecDeque::new(),
    }
}

impl Rig {
    fn send(&self, m: &Client) {
        self.to_host.send(Some(m.encode())).unwrap();
    }
    fn hello(&self, profile: &str, cols: u16, rows: u16) {
        self.send(
            &desktop()
                .hello(
                    "0.23.2".into(),
                    Cells {
                        cols,
                        rows,
                        px_width: 8 * cols,
                        px_height: 16 * rows,
                    },
                    profile.into(),
                    None,
                    vec!["from-a-later-version".into()],
                )
                .unwrap(),
        );
    }
    /// The host's next message, within 10 s of real time.
    fn next(&mut self) -> Host {
        match self.held.pop_front() {
            Some(m) => m,
            None => self.next_new(),
        }
    }
    /// Waits until the host has said a message `what` matches, keeping each for [`Rig::next`] in its order: what
    /// the host says after this comes after them.
    fn wait_said(&mut self, what: impl Fn(&Host) -> bool) {
        while !self.held.iter().any(&what) {
            let m = self.next_new();
            self.held.push_back(m);
        }
    }
    /// The next message the host says that the test has not seen yet.
    fn next_new(&mut self) -> Host {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some((ty, p)) = self.frames.next_frame().unwrap() {
                return Host::decode(ty, &p, &Agreed::none()).unwrap();
            }
            let left = until.saturating_duration_since(Instant::now());
            let bytes = self
                .from_host
                .recv_timeout(left)
                .expect("the host said nothing");
            self.frames.push(&bytes);
        }
    }
    /// The next message that is not a log record.
    fn next_said(&mut self) -> Host {
        loop {
            match self.next() {
                Host::Log { .. } => continue,
                m => return m,
            }
        }
    }
    /// The next message that is neither a log record nor an input credit.
    fn next_shown(&mut self) -> Host {
        loop {
            match self.next_said() {
                Host::InputTaken(_) => continue,
                m => return m,
            }
        }
    }
    /// A busy query's answer: every message before it is handled by the host's loop.
    fn round_trip(&mut self) -> Vec<String> {
        self.send(&Client::BusyQuery);
        loop {
            match self.next_shown() {
                Host::Busy(b) => return b,
                Host::Output(_) => continue,
                m => panic!("not busy's answer: {m:?}"),
            }
        }
    }
    /// Reads the host's messages until it has said it took `n` bytes of input in all.
    fn wait_taken(&mut self, n: u32) {
        let mut told = 0;
        while told < n {
            if let Host::InputTaken(k) = self.next_said() {
                told += k;
            }
        }
        assert_eq!(told, n);
    }
    /// Waits until the host's loop has handled `e`.
    fn handled(&self, e: Event) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if self.handled.recv_timeout(left).expect("never handled") == e {
                return;
            }
        }
    }
    /// Through the hellos to `started`.
    fn started(&mut self) -> Host {
        assert!(matches!(self.next_said(), Host::Hello { .. }));
        self.hello("login", 120, 30);
        self.next_said()
    }
    fn end(&mut self) -> HostEnd {
        let h = self.host.take().unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while !h.is_finished() {
            assert!(Instant::now() < until, "the host never ended");
            // the host's loop reads its clock: keep it moving past any wait it is in
            self.clock.advance(Duration::from_millis(500));
            thread::sleep(Duration::from_millis(5));
        }
        h.join().unwrap()
    }
}

fn wait_for(what: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !what() {
        assert!(Instant::now() < until, "timed out");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_host_says_hello_at_once_then_starts_the_named_profile_and_says_started() {
    let mut r = rig(true);
    let Host::Hello {
        protocol,
        version,
        caps,
    } = r.next()
    else {
        panic!("not a hello first")
    };
    assert_eq!((protocol, version.as_str()), (PROTOCOL, "0.23.2"));
    assert!(caps.is_empty());
    assert!(
        r.seen.lock().starts.is_empty(),
        "started before the client's hello"
    );
    // a hello naming an unknown capability is accepted, and the stream runs
    r.hello("login", 5000, 30);
    assert_eq!(
        r.next_said(),
        Host::Started {
            cols: 1000,
            rows: 30,
            name: "login shell".into()
        }
    );
    let starts = &r.seen.lock().starts;
    assert_eq!(starts.len(), 1);
    assert_eq!((starts[0].1.cols, starts[0].1.px_width), (1000, 40000));
}

#[test]
fn replaying_a_signed_hello_never_starts_a_second_shell() {
    let mut r = rig(true);
    assert!(matches!(r.started(), Host::Started { .. }));
    r.hello("login", 120, 30);
    assert!(matches!(r.next_said(), Host::Notice(words) if words.contains("out of its order")));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
    let seen = r.seen.lock();
    assert_eq!(seen.lookups, 1);
    assert_eq!(seen.starts.len(), 1);
}

#[test]
fn a_bad_signature_never_reaches_profile_lookup() {
    for (deployment, root) in [(Deployment::Desktop, ""), (Deployment::Hosted, "session")] {
        let caller = Grant::new([2; 32], root).unwrap();
        let hello = caller
            .hello("v".into(), Cells::default(), "login".into(), None, vec![])
            .unwrap();
        refused_before_lookup(deployment, root, &hello, "invalid spawn token");
    }
}

fn refused_before_lookup(deployment: Deployment, root: &str, hello: &Client, why: &str) {
    let mut r = rig_for(
        true,
        false,
        Parent {
            deployment,
            grant: Grant::new([1; 32], root).unwrap(),
        },
    );
    assert!(matches!(r.next_said(), Host::Hello { .. }));
    r.send(hello);
    let Host::Ended { kind, text, .. } = r.next_said() else {
        panic!("expected refusal before profile lookup");
    };
    assert_eq!(kind, EndKind::NotStarted);
    assert_eq!(text, why);
    assert_eq!(r.end(), HostEnd::NotStarted);
    let seen = r.seen.lock();
    assert_eq!(seen.lookups, 0);
    assert!(seen.starts.is_empty());
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_hosted_hello_needs_a_confined_directory_and_still_cannot_start_locally() {
    let root = std::env::current_dir().unwrap();
    let name = root.to_str().unwrap();
    let sign = |parent: &Grant, path: Option<&std::path::Path>| {
        parent
            .hello(
                "v".into(),
                Cells::default(),
                "login".into(),
                path.map(|p| p.to_str().unwrap().to_owned()),
                vec![],
            )
            .unwrap()
    };
    let hosted = Grant::new([1; 32], name).unwrap();
    for path in [
        None,
        Some(std::path::Path::new("src")),
        root.parent(),
        Some(&root.join("Cargo.toml")),
        Some(&root.join("src/..")),
    ] {
        refused_before_lookup(
            Deployment::Hosted,
            name,
            &sign(&hosted, path),
            "invalid session folder",
        );
    }
    let valid = sign(&hosted, Some(&root.join("src")));
    refused_before_lookup(
        Deployment::Hosted,
        name,
        &valid,
        "hosted sessions require a sandbox",
    );
    refused_before_lookup(
        Deployment::Hosted,
        "",
        &sign(&desktop(), None),
        "parent grant does not match deployment",
    );
    refused_before_lookup(
        Deployment::Desktop,
        name,
        &valid,
        "parent grant does not match deployment",
    );
}

#[test]
fn output_goes_out_exactly_as_read_and_input_and_sizes_reach_the_pty() {
    let mut r = rig(true);
    r.started();
    let bytes: Vec<u8> = (0..=255).collect();
    r.shell_out.send(Some(bytes.clone())).unwrap();
    assert_eq!(r.next_said(), Host::Output(bytes));
    r.send(&Client::Input(b"ls\r\x1b[1;1R".to_vec()));
    r.send(&Client::Resize(Cells {
        cols: 9999,
        rows: 0,
        px_width: 1,
        px_height: 2,
    }));
    wait_for(|| r.typed.0.lock().as_slice() == b"ls\r\x1b[1;1R");
    wait_for(|| !r.pty.sizes.lock().is_empty());
    assert_eq!(
        r.pty.sizes.lock()[0],
        Size {
            cols: 1000,
            rows: 1,
            px_width: 1,
            px_height: 2
        },
        "the host clamps a size"
    );
    r.to_host.send(None).unwrap();
    r.end();
}

#[test]
fn no_hello_within_five_seconds_starts_nothing_and_says_why() {
    let mut r = rig(true);
    assert!(matches!(r.next(), Host::Hello { .. }));
    r.clock.advance(Duration::from_millis(4_999));
    thread::sleep(Duration::from_millis(60));
    assert!(r.host.as_ref().is_some_and(|h| !h.is_finished()));
    r.clock.advance(Duration::from_millis(1));
    let Host::Ended { kind, text, .. } = r.next_said() else {
        panic!()
    };
    assert_eq!(kind, EndKind::NotStarted);
    assert!(text.contains("5 s"), "{text}");
    assert_eq!(r.end(), HostEnd::NotStarted);
    assert!(r.seen.lock().starts.is_empty());
}

#[test]
fn another_protocol_an_unknown_profile_or_a_message_before_the_hello_starts_nothing() {
    let mut r = rig(true);
    r.next();
    let mut hello = desktop()
        .hello("9".into(), Cells::default(), "login".into(), None, vec![])
        .unwrap();
    if let Client::Hello { protocol, .. } = &mut hello {
        *protocol = 1;
    }
    r.send(&hello);
    let Host::Ended { kind, text, .. } = r.next_said() else {
        panic!()
    };
    assert_eq!(kind, EndKind::NotStarted);
    assert!(text.contains("protocol 1"));
    r.end();
    let mut r = rig(true);
    r.next();
    r.hello("/bin/bash", 80, 24);
    let Host::Ended { text, .. } = r.next_said() else {
        panic!()
    };
    assert!(text.contains("no profile named"));
    r.end();
    let mut r = rig(true);
    r.next();
    r.send(&Client::Input(b"x".to_vec()));
    let Host::Ended { text, .. } = r.next_said() else {
        panic!()
    };
    assert!(text.contains("out of its order"));
    r.end();
    assert!(r.seen.lock().starts.is_empty());
}

#[test]
fn hello_and_start_failure_keep_client_strings_out_of_host_records() {
    let records = capture();
    let mut r = rig(true);
    assert!(matches!(r.next(), Host::Hello { .. }));
    let version = "client-version-private-71";
    let profile = "unknown-profile-private-38";
    r.send(
        &desktop()
            .hello(
                version.into(),
                Cells::default(),
                profile.into(),
                None,
                vec![],
            )
            .unwrap(),
    );
    let Host::Ended { kind, text, .. } = r.next_said() else {
        panic!("expected the client's start diagnostic");
    };
    assert_eq!(kind, EndKind::NotStarted);
    assert!(text.contains(profile));

    // main's final pty.host record formats the returned end with Debug.
    assert_eq!(format!("{:?}", r.end()), "NotStarted");
    let records = records.lock();
    assert!(records.iter().any(|s| s.contains("capabilities offered")));
    assert!(
        records
            .iter()
            .all(|s| !s.contains(version) && !s.contains(profile))
    );
}

/// Flow control: a client that never acknowledges gets 2 MiB, then the host stops reading the pty; an ack lets it
/// read again.
#[test]
fn past_two_mib_unacknowledged_the_host_stops_reading_the_pty() {
    let mut r = rig(true);
    r.started();
    let chunk = vec![b'o'; 64 * 1024];
    for _ in 0..40 {
        r.shell_out.send(Some(chunk.clone())).unwrap();
    }
    let mut got = 0;
    for _ in 0..32 {
        let Host::Output(b) = r.next_said() else {
            panic!()
        };
        got += b.len();
    }
    assert_eq!(got, 2 * 1024 * 1024);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        r.pty_reads.load(Ordering::SeqCst),
        32,
        "the host read past its window"
    );
    r.send(&Client::Ack(64 * 1024));
    assert!(matches!(r.next_said(), Host::Output(_)));
    wait_for(|| r.pty_reads.load(Ordering::SeqCst) == 33);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(r.pty_reads.load(Ordering::SeqCst), 33);
    // the client goes with the window full: the hang-up opens the gate, so the reader reaches its read and sees the
    // close, and the shell's own end is said (the clock stands still: no 5 s wait could end it instead)
    r.to_host.send(None).unwrap();
    loop {
        match r.next_shown() {
            Host::Output(_) => continue,
            m => {
                assert_eq!(
                    m,
                    Host::Ended {
                        status: 1,
                        kind: EndKind::Signal,
                        text: "ended by signal 1, HUP".into()
                    }
                );
                break;
            }
        }
    }
    assert_eq!(r.end(), HostEnd::Hungup(Some(Ended::Signal(1))));
    assert!(r.pty.closed.load(Ordering::SeqCst));
}

/// Review m11: a read takes at most what the window has left, so no more than 2 MiB is ever unacknowledged.
#[test]
fn never_more_than_two_mib_is_unacknowledged() {
    let mut r = rig(true);
    r.started();
    r.shell_out.send(Some(vec![b'a'; 100])).unwrap();
    for _ in 0..40 {
        r.shell_out.send(Some(vec![b'o'; 64 * 1024])).unwrap();
    }
    let mut got = 0;
    while got < 2 * 1024 * 1024 {
        let Host::Output(b) = r.next_shown() else {
            panic!()
        };
        got += b.len();
    }
    assert_eq!(got, 2 * 1024 * 1024, "past the window");
    r.to_host.send(None).unwrap();
    r.end();
}

/// The end of the host's input (whoever started it is gone): the hang-up, the shell's end, `ended`, then exit.
#[test]
fn the_end_of_input_hangs_up_the_shell_and_the_host_ends_with_its_status() {
    let mut r = rig(true);
    r.started();
    r.to_host.send(None).unwrap();
    assert_eq!(
        r.next_said(),
        Host::Ended {
            status: 1,
            kind: EndKind::Signal,
            text: "ended by signal 1, HUP".into()
        }
    );
    assert_eq!(r.end(), HostEnd::Hungup(Some(Ended::Signal(1))));
    assert!(r.pty.closed.load(Ordering::SeqCst));
}

/// A shell that ignores the hang-up: `ended` (unknown) after 5 s on the host's clock, then the host goes; it is
/// never left running, and it never forces.
#[test]
fn a_shell_that_outlives_the_hang_up_by_five_seconds_is_left_and_the_host_ends() {
    let mut r = rig(false);
    r.started();
    r.to_host.send(None).unwrap();
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.clock.advance(EXIT_WAIT - Duration::from_millis(1));
    thread::sleep(Duration::from_millis(60));
    assert!(r.host.as_ref().is_some_and(|h| !h.is_finished()));
    r.clock.advance(Duration::from_millis(1));
    let Host::Ended { kind, .. } = r.next_said() else {
        panic!()
    };
    assert_eq!(kind, EndKind::Unknown);
    assert_eq!(r.end(), HostEnd::Hungup(None));
}

/// By its order (review m2): the exit is handled first, and `ended` waits for the output's end the test holds.
#[test]
fn a_shell_that_ends_by_itself_is_told_once_its_output_has_ended() {
    let mut r = rig(true);
    r.started();
    r.shell_exit.send(Ended::Exit(3)).unwrap();
    r.handled(Event::Exited(Ended::Exit(3)));
    // the loop has handled the exit; its output has not ended: no `ended` comes before this answer
    assert_eq!(r.round_trip(), Vec::<String>::new());
    r.shell_out.send(Some(b"last".to_vec())).unwrap();
    assert_eq!(r.next_said(), Host::Output(b"last".to_vec()));
    r.shell_out.send(None).unwrap();
    assert_eq!(
        r.next_said(),
        Host::Ended {
            status: 3,
            kind: EndKind::Exit,
            text: "exit 3".into()
        }
    );
    assert_eq!(r.end(), HostEnd::ShellEnded(Ended::Exit(3)));
}

/// "Interrupt then close": Ctrl+C first, the hang-up once the job ends (or 10 s); "close now": the hang-up at once.
#[test]
fn interrupt_then_close_sends_ctrl_c_and_hangs_up_once_the_job_ends() {
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![
        Proc {
            pid: 42,
            name: "bash".into(),
        },
        Proc {
            pid: 50,
            name: "vim".into(),
        },
    ];
    r.send(&Client::BusyQuery);
    assert_eq!(r.next_said(), Host::Busy(vec!["vim".into()]));
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    thread::sleep(Duration::from_millis(60));
    assert!(
        !r.pty.closed.load(Ordering::SeqCst),
        "hung up while the job ran"
    );
    r.pty.running.lock().truncate(1);
    // what still runs is read every 200 ms of the host's clock (review m14)
    r.clock.advance(LOOK_EVERY);
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
    // still running after 10 s (review M2): said unasked, never hung up; the window asks again
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "vim".into(),
    }];
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    assert_eq!(r.round_trip(), ["vim"]);
    r.clock.advance(INTERRUPT_WAIT);
    assert_eq!(
        r.next_shown(),
        Host::Busy(vec!["vim".into()]),
        "not said unasked"
    );
    r.clock.advance(INTERRUPT_WAIT * 3);
    assert_eq!(r.round_trip(), ["vim"]);
    assert!(
        !r.pty.closed.load(Ordering::SeqCst),
        "hung up without asking again"
    );
    // Cancel: the job keeps running, and no close goes on
    r.send(&Client::Close(CloseMode::Cancel));
    r.round_trip();
    r.clock.advance(INTERRUPT_WAIT * 3);
    r.pty.running.lock().clear();
    r.round_trip();
    r.clock.advance(Duration::from_secs(1));
    r.round_trip();
    assert!(
        !r.pty.closed.load(Ordering::SeqCst),
        "a cancelled close went on"
    );
    // interrupt then close again, and close now when it still runs
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "vim".into(),
    }];
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03, 0x03]);
    r.round_trip();
    r.send(&Client::Close(CloseMode::Now));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
    let mut r = rig(true);
    r.started();
    r.send(&Client::Close(CloseMode::Now));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    assert!(r.typed.0.lock().is_empty());
    r.end();
}

#[test]
fn asked_to_stop_the_host_interrupts_then_closes_without_a_question() {
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "make".into(),
    }];
    r.stop.store(STOP_TERM, Ordering::SeqCst);
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.clock.advance(INTERRUPT_WAIT);
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    assert_eq!(r.end(), HostEnd::Shutdown(Some(Ended::Signal(1))));
}

/// Review m9: the console's close leaves Windows' handler about 4.5 s: the hang-up after 3 s, not 10.
#[test]
fn the_consoles_close_hangs_up_within_windows_time() {
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "make".into(),
    }];
    r.stop.store(STOP_CONSOLE, Ordering::SeqCst);
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.round_trip();
    r.clock
        .advance(CONSOLE_INTERRUPT_WAIT - Duration::from_millis(1));
    r.round_trip();
    assert!(!r.pty.closed.load(Ordering::SeqCst));
    r.clock.advance(Duration::from_millis(1));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    assert_eq!(r.end(), HostEnd::Shutdown(Some(Ended::Signal(1))));
}

/// Objects' 2.1: a reserved type the hellos did not agree is refused in words, and the stream closes.
#[test]
fn a_reserved_type_not_agreed_is_refused_in_words_and_the_tab_is_hung_up() {
    let mut r = rig(true);
    r.started();
    r.to_host
        .send(Some(xiu_stream::frame::encode(0x88, b"credit")))
        .unwrap();
    let Host::Notice(words) = r.next_said() else {
        panic!()
    };
    assert!(
        words.contains("0x88") && words.contains("not agreed"),
        "{words}"
    );
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
}

/// Objects' 2.3: only output moves the window; an agreed stand-in type sent beside it does not.
#[test]
fn only_output_moves_the_window() {
    use crate::stream::Gate;
    let gate = Gate::default();
    let table: &[(&str, &[u8])] = &[("test-objects", &[0x09])];
    let agreed = Agreed::between(&["test-objects"], &["test-objects".into()], table);
    let (tx, rx) = mpsc::channel();
    let out = Out::new(Box::new(ChanWriter(tx)));
    // what the host's forwarding does for output, and a stand-in object frame through the same writer
    crate::stream::forward_for_test(&out, &gate, b"0123456789");
    out.frame(&xiu_stream::frame::encode(
        *RESERVED_HOST.start(),
        &[0; 4096],
    ));
    assert_eq!(gate.unacked(), 10);
    let mut frames = Reader::new();
    for b in rx.try_iter() {
        frames.push(&b);
    }
    let (ty, p) = frames.next_frame().unwrap().unwrap();
    assert_eq!(
        Host::decode(ty, &p, &agreed),
        Ok(Host::Output(b"0123456789".to_vec()))
    );
    let (ty, p) = frames.next_frame().unwrap().unwrap();
    assert!(matches!(
        Host::decode(ty, &p, &agreed),
        Ok(Host::Agreed { ty: 0x09, .. })
    ));
    assert!(!out.is_gone());
}

/// Review m11: output is counted before it is written, so a client that acks it the moment it arrives is never
/// over-acked, and the window then holds nothing.
#[test]
fn output_is_counted_before_a_quick_client_can_ack_it() {
    use crate::stream::Gate;
    /// A client that acks each output frame's payload as soon as it is written.
    struct AckAtOnce(Arc<Gate>);
    impl Write for AckAtOnce {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.ack_for_test((buf.len() - 5) as u32); // a frame: a 4-byte length, a type, the payload
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let gate = Arc::new(Gate::default());
    let out = Out::new(Box::new(AckAtOnce(gate.clone())));
    for _ in 0..3 {
        crate::stream::forward_for_test(&out, &gate, &[b'x'; 1000]);
    }
    assert_eq!(
        gate.unacked(),
        0,
        "an ack that came before its output was counted was lost"
    );
}

/// Review m14: during a close, what still runs is read at most once every LOOK_EVERY of the host's clock, however
/// often the loop turns (a busy query still reads it each time).
#[test]
fn a_close_reads_what_still_runs_once_a_look() {
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "vim".into(),
    }];
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.round_trip();
    let before = r.pty.looks.load(Ordering::SeqCst);
    for _ in 0..5 {
        r.round_trip();
    }
    thread::sleep(Duration::from_millis(60));
    r.round_trip();
    assert_eq!(
        r.pty.looks.load(Ordering::SeqCst) - before,
        6,
        "the close read the list again on a frozen clock"
    );
    r.clock.advance(LOOK_EVERY);
    // the answer goes before its turn's look: a second query orders the test after that look
    r.round_trip();
    r.round_trip();
    assert_eq!(
        r.pty.looks.load(Ordering::SeqCst) - before,
        9,
        "one look more once the clock moved, and the two queries'"
    );
    r.pty.running.lock().clear();
    r.clock.advance(LOOK_EVERY);
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
}

/// Design §15: at trace level, typed text, a title, OSC 9, OSC 1337 and a DCS carrying marker strings reach no
/// record, the host's or the pty layer's.
#[test]
fn no_record_carries_what_was_typed_or_written() {
    let records = crate::stream_tests::capture();
    let mut r = rig(true);
    r.started();
    r.send(&Client::Input(b"MARKER-TYPED-1 password\r".to_vec()));
    // the order that raced (verify r1, blocker 1): the host's credit for the input (`InputTaken`) is said before
    // the shell writes, so the test takes the first message shown, never the first said
    wait_for(|| r.typed.0.lock().len() == 24);
    r.wait_said(|m| matches!(m, Host::InputTaken(_)));
    let written = concat!(
        "\x1b]0;MARKER-TITLE-2\x07",
        "\x1b]9;MARKER-OSC9-3\x07",
        "\x1b]1337;File=MARKER-1337-4\x07",
        "\x1bPq MARKER-DCS-5\x1b\\",
    );
    r.shell_out.send(Some(written.as_bytes().to_vec())).unwrap();
    assert!(matches!(r.next_shown(), Host::Output(_)));
    r.to_host.send(None).unwrap();
    r.end();
    let all = records.lock().clone();
    assert!(
        !all.is_empty(),
        "nothing was recorded: the capture is not running"
    );
    for rec in &all {
        assert!(!rec.contains("MARKER"), "a record carries a marker: {rec}");
    }
}

/// Every record of the test process, at trace level.
fn capture() -> Arc<Mutex<Vec<String>>> {
    static RECORDS: std::sync::OnceLock<Arc<Mutex<Vec<String>>>> = std::sync::OnceLock::new();
    struct Capture(Arc<Mutex<Vec<String>>>);
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, r: &log::Record<'_>) {
            self.0.lock().push(format!("{} {}", r.target(), r.args()));
        }
        fn flush(&self) {}
    }
    RECORDS
        .get_or_init(|| {
            let records = Arc::new(Mutex::new(Vec::new()));
            if log::set_logger(Box::leak(Box::new(Capture(records.clone())))).is_ok() {
                log::set_max_level(log::LevelFilter::Trace);
            }
            records
        })
        .clone()
}

/// Exercise the recorder's pure paths and the pty's queues, command line and child environment.
#[test]
fn private_recorder_and_pty_data_never_reaches_the_log() {
    use crate::{form, queries, script};
    use xiu_pty::{
        cmdline, env,
        rules::{Admit, Outbox},
    };

    let records = capture();
    log::trace!("recorder trace capture is active");
    let marker = "RecorderPrivacyMarker";
    let mut queue = Outbox::default();
    assert_eq!(queue.key(marker.as_bytes()), Admit::Queued);
    assert_eq!(queue.paste(marker.as_bytes(), true), Admit::Queued);
    let line = cmdline::command_line("program", &[marker.into()]);
    assert_eq!(cmdline::split(&line), ["program", marker]);
    let vars = env::child_vars(
        &[(env::wide("HOME"), env::wide(marker))],
        &Default::default(),
    );
    assert_eq!(
        env::lookup(
            &env::parse_windows_block(&env::windows_block(&vars)),
            "HOME"
        )
        .as_deref(),
        Some(marker)
    );

    let data = format!("\x1b]2;{marker}\x07\x1b[6n");
    assert_eq!(
        queries::Scanner::default().scan(data.as_bytes()),
        [queries::Query::Cursor]
    );
    assert!(form::readable(data.as_bytes()).contains(marker));
    assert!(form::json_bytes(data.as_bytes()).contains(marker));
    assert!(form::json_text(marker).contains(marker));

    // record::run logs parse diagnostics. Check the exact diagnostics, including short escapes
    // whose individual bytes would otherwise be exposed even without an entire line being logged.
    for (line, reason) in [
        (format!("expect {marker} text"), "expect MS TEXT"),
        (
            format!(r"send \u{{{marker}}}"),
            "a Unicode escape needs a scalar value",
        ),
        (r"send \xZZ".into(), "a hex escape needs two hex digits"),
        (r"send \V".into(), "unknown escape"),
    ] {
        let error = script::parse(&line).unwrap_err();
        assert_eq!(error, format!("line 1: {reason}"));
    }
    let all = records.lock();
    assert!(
        all.iter()
            .any(|r| r.ends_with("recorder trace capture is active"))
    );
    assert!(!all.iter().any(|r| r.contains(marker)));
}

#[cfg(windows)]
#[test]
fn recorder_startup_errors_keep_arguments_and_source_lines_out_of_the_log() {
    let records = capture();
    let marker = "RecorderArgumentMarker";
    let dir = std::env::temp_dir().join(format!("xiu-recorder-privacy-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join(marker);
    let out = dir.join("recording");
    let run = crate::record::run;
    // Missing file; invalid simulated keystrokes; rejected DLL argument. None reaches a start.
    assert_eq!(run(&source, &out, None), 2);
    std::fs::write(&source, format!(r"send \u{{{marker}}}")).unwrap();
    assert_eq!(run(&source, &out, None), 2);
    std::fs::write(&source, "").unwrap();
    assert_eq!(run(&source, &out, Some(std::path::Path::new(marker))), 2);
    std::fs::remove_file(source).unwrap();
    std::fs::remove_dir(dir).unwrap();
    let all = records.lock();
    assert!(all.iter().any(|r| r.contains("record:")));
    assert!(!all.iter().any(|r| r.contains(marker)));
}

/// Review B1: input the program does not read never stops the host hearing its client. The pty takes nothing; the
/// client sends its whole credit (with output asking for cursor reports meanwhile, a DSR flood), then an ack, a
/// resize, a busy query and the close: each is heard, and the close hangs up at once.
#[test]
fn input_the_program_does_not_read_never_deafens_the_host() {
    let mut r = rig_with(true, true);
    r.started();
    r.shell_out.send(Some(b"\x1b[6n".repeat(10_000))).unwrap();
    let mut window = xiu_stream::InputWindow::new();
    let reply = b"\x1b[24;80R".repeat(6_000);
    let mut sent = 0;
    while window.room() > 0 {
        let at = sent % reply.len();
        let n = (window.room() as usize)
            .min(reply.len() - at)
            .min(64 * 1024);
        r.send(&Client::Input(reply[at..at + n].to_vec()));
        window.sent(n);
        sent += n;
    }
    assert_eq!(sent as u64, xiu_stream::flow::INPUT_WINDOW);
    r.send(&Client::Ack(60_000));
    r.send(&Client::Resize(Cells {
        cols: 90,
        rows: 20,
        px_width: 0,
        px_height: 0,
    }));
    assert_eq!(r.round_trip(), Vec::<String>::new());
    r.send(&Client::Close(CloseMode::Now));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.typed.1.store(false, Ordering::SeqCst);
    r.end();
}

/// Review B1: the host says what it took, so the client's credit comes back; a client past its credit is refused
/// in words and the tab hung up, with what the host holds bounded.
#[test]
fn the_host_tells_what_it_took_and_refuses_a_client_past_its_credit() {
    let mut r = rig(true);
    r.started();
    r.send(&Client::Input(b"ls\r".to_vec()));
    let mut told = 0;
    while told < 3 {
        if let Host::InputTaken(n) = r.next_said() {
            told += n;
        }
    }
    assert_eq!(told, 3);
    r.to_host.send(None).unwrap();
    r.end();
    let mut r = rig_with(true, true);
    r.started();
    let frame = vec![b'p'; 1024 * 1024 - 64];
    for _ in 0..6 {
        // the host stops reading once it refuses: a send after that finds nobody
        let _ = r.to_host.send(Some(Client::Input(frame.clone()).encode()));
    }
    let words = loop {
        if let Host::Notice(w) = r.next_shown() {
            break w;
        }
    };
    assert!(words.contains("credit"), "{words}");
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.typed.1.store(false, Ordering::SeqCst);
    r.end();
}

/// Verify r2 B1f: a client that keeps within its credit is never refused, however much it sends over the tab's
/// life: the reader's credit learns what the loop took (`taken`). 1 MiB in frames of 64 KiB, four credits in all,
/// each `InputTaken` taken back into the client's window. Without the reader's `taken_total` the host refuses the
/// client once 256 KiB has gone through and stops reading.
#[test]
fn four_credits_in_all_within_the_window_are_never_refused() {
    let mut r = rig(true);
    r.started();
    let chunk = vec![b'k'; 64 * 1024];
    let mut window = xiu_stream::InputWindow::new();
    let total = 4 * xiu_stream::flow::INPUT_WINDOW;
    let mut sent = 0u64;
    while sent < total {
        if window.room() >= chunk.len() as u64 {
            // a send to a host that stopped reading finds nobody: say so rather than unwrap
            assert!(
                r.to_host
                    .send(Some(Client::Input(chunk.clone()).encode()))
                    .is_ok(),
                "the host stopped reading after {sent} bytes, all within the credit"
            );
            window.sent(chunk.len());
            sent += chunk.len() as u64;
            continue;
        }
        match r.next_said() {
            Host::InputTaken(n) => window.taken(n),
            m => panic!("a client within its credit was told {m:?} after {sent} bytes"),
        }
    }
    wait_for(|| r.typed.0.lock().len() as u64 == total);
    assert_eq!(r.round_trip(), Vec::<String>::new());
    r.to_host.send(None).unwrap();
    r.end();
}

/// Review M1: "interrupt then close" behind input the program has not read: the unsent input is dropped, and 0x03
/// follows only the part already handed to the pty, never lost; the same for a stop (SIGTERM).
#[test]
fn ctrl_c_of_a_close_or_a_stop_goes_before_the_input_not_yet_written() {
    for stop in [false, true] {
        let mut r = rig_with(true, true);
        r.started();
        *r.pty.running.lock() = vec![Proc {
            pid: 50,
            name: "cat".into(),
        }];
        for _ in 0..4 {
            r.send(&Client::Input(vec![b'p'; 64 * 1024]));
        }
        // the writer holds its first part, in a write the pty does not take
        r.wait_taken(xiu_pty::rules::WRITE_CHUNK as u32);
        if stop {
            r.stop.store(STOP_TERM, Ordering::SeqCst);
        } else {
            r.send(&Client::Close(CloseMode::InterruptThenClose));
        }
        r.round_trip();
        r.typed.1.store(false, Ordering::SeqCst);
        wait_for(|| r.typed.0.lock().contains(&0x03));
        r.round_trip();
        let typed = r.typed.0.lock().clone();
        assert_eq!(
            typed.iter().position(|&b| b == 0x03),
            Some(xiu_pty::rules::WRITE_CHUNK),
            "stop {stop}: 0x03 not right after the part in flight"
        );
        assert_eq!(typed.len(), xiu_pty::rules::WRITE_CHUNK + 1, "stop {stop}");
        r.pty.running.lock().clear();
        r.clock.advance(LOOK_EVERY);
        wait_for(|| r.pty.closed.load(Ordering::SeqCst));
        r.end();
    }
}

/// Review R4: a close with a process list that cannot be read never takes the tab for idle: after Ctrl+C it waits,
/// and says so unasked at 10 s.
#[test]
fn a_close_with_an_unreadable_process_list_waits_and_asks() {
    let mut r = rig(true);
    r.started();
    r.pty.unreadable.store(true, Ordering::SeqCst);
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    assert_eq!(r.round_trip(), ["?"]);
    r.clock.advance(INTERRUPT_WAIT);
    assert_eq!(r.next_shown(), Host::Busy(vec!["?".into()]));
    assert!(!r.pty.closed.load(Ordering::SeqCst));
    r.send(&Client::Close(CloseMode::Now));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
}

/// Verify r1 (B1e): input heard while a close is under way reaches no job, and is counted as taken: the client's
/// credit comes back, and a close called off (Cancel) leaves the tab's input whole.
#[test]
fn input_dropped_during_a_close_is_counted_as_taken() {
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "vim".into(),
    }];
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.round_trip();
    r.send(&Client::Input(b"abc".to_vec()));
    // the credit is said at the top of the turn after the input's, so before the busy query's answer
    r.send(&Client::BusyQuery);
    let mut told = 0;
    loop {
        match r.next_said() {
            Host::InputTaken(n) => told += n,
            Host::Busy(_) => break,
            m => panic!("not the credit nor busy's answer: {m:?}"),
        }
    }
    assert_eq!(
        told, 3,
        "the input dropped at the close was not counted as taken"
    );
    r.send(&Client::Close(CloseMode::Cancel));
    r.round_trip();
    r.send(&Client::Input(b"ls\r".to_vec()));
    r.wait_taken(3);
    wait_for(|| r.typed.0.lock().as_slice() == b"\x03ls\r");
    r.to_host.send(None).unwrap();
    r.end();
}

/// Verify r1 (M2c): the job outliving Ctrl+C is said unasked once a close: the turns after it neither say it again
/// nor read what still runs more than once a look.
#[test]
fn the_unasked_busy_is_said_once_a_close() {
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "vim".into(),
    }];
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.round_trip();
    r.clock.advance(INTERRUPT_WAIT);
    assert_eq!(r.next_shown(), Host::Busy(vec!["vim".into()]));
    // the names were read before the busy was sent: nothing of that turn is still to come
    let before = r.pty.looks.load(Ordering::SeqCst);
    // several of the loop's 20 ms turns on a frozen clock
    thread::sleep(Duration::from_millis(150));
    // two queries: each answer is read in its own turn, and the second orders the test after the first's turn
    assert_eq!(r.round_trip(), ["vim"]);
    assert_eq!(r.round_trip(), ["vim"]);
    assert_eq!(
        r.pty.looks.load(Ordering::SeqCst) - before,
        2,
        "the turns after the unasked busy read what still runs again: busy said unasked more than once"
    );
    assert!(!r.pty.closed.load(Ordering::SeqCst));
    r.send(&Client::Close(CloseMode::Now));
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
}

/// Review m3: asked to stop before the client's hello, the host starts nothing and says why.
#[test]
fn a_stop_before_the_hello_starts_nothing() {
    let mut r = rig(true);
    assert!(matches!(r.next(), Host::Hello { .. }));
    r.stop.store(STOP_TERM, Ordering::SeqCst);
    let Host::Ended { kind, text, .. } = r.next_said() else {
        panic!()
    };
    assert_eq!(kind, EndKind::NotStarted);
    assert!(text.contains("asked to stop"), "{text}");
    r.hello("login", 80, 24);
    assert_eq!(r.end(), HostEnd::NotStarted);
    assert!(r.seen.lock().starts.is_empty());
}

/// Review m6: a hello's version and profile are short printable names, or nothing starts.
#[test]
fn a_hello_with_a_long_or_unprintable_name_starts_nothing() {
    for (version, profile) in [
        ("0.23.2\nforged record", "login"),
        ("0.23.2", &*"l".repeat(65)),
    ] {
        let mut r = rig(true);
        r.next();
        r.send(
            &desktop()
                .hello(
                    version.into(),
                    Cells::default(),
                    profile.into(),
                    None,
                    vec![],
                )
                .unwrap(),
        );
        let Host::Ended { kind, text, .. } = r.next_said() else {
            panic!()
        };
        assert_eq!(kind, EndKind::NotStarted);
        assert!(text.contains("printable"), "{text}");
        r.end();
        assert!(r.seen.lock().starts.is_empty());
    }
}
