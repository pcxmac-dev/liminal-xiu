//! The stream's mode by its order, with stand-ins for the pty, the pipes and the clock: no process, no pty and no
//! pipe of the system (design §16.1). The host runs on a thread of its own; each test plays the client.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use xiu_pty::rules::Clock;
use xiu_pty::{Ended, Proc, Pty, Size, Spawned};
use xiu_stream::msg::RESERVED_HOST;
use xiu_stream::{Agreed, Cells, Client, CloseMode, EndKind, Host, PROTOCOL, Reader};

use crate::stream::{Ctx, EXIT_WAIT, HostEnd, INTERRUPT_WAIT, Out, Started, Starter, serve};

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
        Some(self.running.lock().clone())
    }
    fn end_forcibly(&self) -> std::io::Result<()> {
        panic!("the host never forces");
    }
}

/// What the stand-in starter saw, and the test's ends of the pty it made.
#[derive(Default)]
struct Seen {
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
            busy: Box::new(move || xiu_pty::running::besides_shell(Some(&p.running.lock()), 42)),
        })
    }
}

/// Input the pty received.
#[derive(Clone, Default)]
struct Typed(Arc<Mutex<Vec<u8>>>);

impl Write for Typed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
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
    stop: &'static AtomicBool,
}

fn rig(exit_on_close: bool) -> Rig {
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
    });
    let (pty_reader, pty_reads) = ChanReader::new(pty_out_rx);
    let typed = Typed::default();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let starter = FakeStarter {
        seen: seen.clone(),
        parts: Mutex::new(Some((pty_reader, Box::new(typed.clone()), pty.clone()))),
    };
    let clock = Arc::new(FakeClock::default());
    let stop: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
    let (input, _) = ChanReader::new(host_in);
    let ctx = Ctx {
        starter: Box::new(starter),
        clock: clock.clone(),
        shutdown: stop,
        version: "0.23.2".into(),
    };
    let host = thread::spawn(move || {
        serve(
            Box::new(input),
            Out::new(Box::new(ChanWriter(host_out))),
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
    }
}

impl Rig {
    fn send(&self, m: &Client) {
        self.to_host.send(Some(m.encode())).unwrap();
    }
    fn hello(&self, profile: &str, cols: u16, rows: u16) {
        self.send(&Client::Hello {
            protocol: PROTOCOL,
            version: "0.23.2".into(),
            size: Cells {
                cols,
                rows,
                px_width: 8 * cols,
                px_height: 16 * rows,
            },
            profile: profile.into(),
            folder: None,
            caps: vec!["from-a-later-version".into()],
        });
    }
    /// The host's next message, within 10 s of real time.
    fn next(&mut self) -> Host {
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
    assert_eq!((protocol, version.as_str()), (1, "0.23.2"));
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
    assert!(matches!(r.end(), HostEnd::NotStarted(_)));
    assert!(r.seen.lock().starts.is_empty());
}

#[test]
fn another_protocol_an_unknown_profile_or_a_message_before_the_hello_starts_nothing() {
    let mut r = rig(true);
    r.next();
    r.send(&Client::Hello {
        protocol: 2,
        version: "9".into(),
        size: Cells::default(),
        profile: "login".into(),
        folder: None,
        caps: vec![],
    });
    let Host::Ended { kind, text, .. } = r.next_said() else {
        panic!()
    };
    assert_eq!(kind, EndKind::NotStarted);
    assert!(text.contains("protocol 2"));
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
    // the client goes: the hang-up opens the gate, so the close never waits on the window
    r.to_host.send(None).unwrap();
    assert!(matches!(r.end(), HostEnd::Hungup(_)));
    assert!(r.pty.closed.load(Ordering::SeqCst));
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

#[test]
fn a_shell_that_ends_by_itself_is_told_once_its_output_has_ended() {
    let mut r = rig(true);
    r.started();
    r.shell_exit.send(Ended::Exit(3)).unwrap();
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
    wait_for(|| r.pty.closed.load(Ordering::SeqCst));
    r.end();
    // still running after 10 s: the hang-up anyway (the window asked you already)
    let mut r = rig(true);
    r.started();
    *r.pty.running.lock() = vec![Proc {
        pid: 50,
        name: "vim".into(),
    }];
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.clock.advance(INTERRUPT_WAIT);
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
    r.stop.store(true, Ordering::SeqCst);
    wait_for(|| r.typed.0.lock().as_slice() == [0x03]);
    r.clock.advance(INTERRUPT_WAIT);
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

/// Design §15: at trace level, typed text, a title, OSC 9, OSC 1337 and a DCS carrying marker strings reach no
/// record, the host's or the pty layer's.
#[test]
fn no_record_carries_what_was_typed_or_written() {
    let records = crate::stream_tests::capture();
    let mut r = rig(true);
    r.started();
    r.send(&Client::Input(b"MARKER-TYPED-1 password\r".to_vec()));
    let written = concat!(
        "\x1b]0;MARKER-TITLE-2\x07",
        "\x1b]9;MARKER-OSC9-3\x07",
        "\x1b]1337;File=MARKER-1337-4\x07",
        "\x1bPq MARKER-DCS-5\x1b\\",
    );
    r.shell_out.send(Some(written.as_bytes().to_vec())).unwrap();
    assert!(matches!(r.next_said(), Host::Output(_)));
    wait_for(|| !r.typed.0.lock().is_empty());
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
