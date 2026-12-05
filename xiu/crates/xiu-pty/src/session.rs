//! A tab's threads (design §3.2): a reader, a writer and a waiter, and a closer while a close is under way. The UI
//! thread (or the pty host's main thread) only queues and is woken. The rules they follow are [`crate::rules`]':
//!
//! 1. the reader blocks only in its own read (on Windows, a blocking `ReadFile` on the console's output pipe, which
//!    ends once the pseudoconsole has closed; until then it keeps draining, which a close before Windows 11 24H2
//!    needs);
//! 2. it parses one chunk (at most 64 KiB) under the tab's lock, then lets the lock go fairly ([`FairLock`]);
//! 3. putting something in a queue never blocks: the emulator's replies drop and are counted when full;
//! 4. the writer writes replies only between input items; 5. Ctrl+C behind a paste ([`Outbox::interrupt`]);
//! 6. the close runs on the closer thread, never on the reader's or the caller's, and only once the session has
//!    produced output or 2 s have passed ([`CloseGate`]); the input pipe stays open until the close is done (closing
//!    it first ends the child with 0xC000013A);
//! 7. no `PSEUDOCONSOLE_INHERIT_CURSOR` (the ConPTY layer's flags);
//! 8. one wake pending at a time ([`WakeFlag`]).

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

use crate::rules::{Action, Admit, Clock, CloseGate, FairLock, Outbox, READ_CHUNK, WakeFlag};
use crate::{Ended, Proc, Pty, Size, Spawned};

/// What the tab's state does with the pty's output: the emulator from 0.23.1; the recorder in `liminal-xiu-pty
/// --record`. It runs under the tab's lock on the reader thread and must not block; its replies go into the reply
/// queue.
pub trait Feed: Send {
    /// One chunk of output, exactly as read. Replies the program asked for are pushed onto `replies`.
    fn feed(&mut self, chunk: &[u8], replies: &mut Vec<Vec<u8>>);
}

/// What a session tells whoever started it, from its threads. The handler must not block (it wakes a loop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// New output was parsed; sent only when no wake was pending (rule 8).
    Output,
    /// The output ended: the pty closed or its pipe broke.
    OutputEnded,
    /// The child ended.
    Exited(Ended),
    /// The pseudoconsole was closed (the closer thread is done).
    Closed,
    /// A write to the pty failed: no more input reaches it.
    WriteFailed,
}

/// The handler of a session's events.
pub type Notify = Arc<dyn Fn(Event) + Send + Sync>;

struct Shared {
    outbox: Mutex<Outbox>,
    work: Condvar,
    gate: Mutex<CloseGate>,
    gate_changed: Condvar,
    wake: WakeFlag,
    /// The writer's end of the input, kept here once the writer stops, until the close is done (rule 6).
    parked_writer: Mutex<Option<Box<dyn Write + Send>>>,
    closing: AtomicBool,
    closed: AtomicBool,
    clock: Arc<dyn Clock>,
    notify: Notify,
}

/// A running tab: its pty and its threads.
pub struct Session {
    shared: Arc<Shared>,
    pty: Arc<dyn Pty>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Session {
    /// Starts the reader, writer and waiter threads on `spawned`; `state` takes the output under its fair lock.
    pub fn start<F: Feed + 'static>(
        spawned: Spawned,
        state: Arc<FairLock<F>>,
        notify: Notify,
        clock: Arc<dyn Clock>,
    ) -> std::io::Result<Session> {
        let Spawned {
            reader,
            writer,
            pty,
        } = spawned;
        let shared = Arc::new(Shared {
            outbox: Mutex::new(Outbox::new()),
            work: Condvar::new(),
            gate: Mutex::new(CloseGate::new(clock.now())),
            gate_changed: Condvar::new(),
            wake: WakeFlag::default(),
            parked_writer: Mutex::new(None),
            closing: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            clock,
            notify,
        });
        let mut threads = Vec::new();
        let s = shared.clone();
        threads.push(
            thread::Builder::new()
                .name("xiu-pty-reader".into())
                .spawn(move || read_loop(reader, &s, &state))?,
        );
        let s = shared.clone();
        let p = pty.clone();
        threads.push(
            thread::Builder::new()
                .name("xiu-pty-writer".into())
                .spawn(move || write_loop(writer, &s, &*p))?,
        );
        let s = shared.clone();
        let p = pty.clone();
        threads.push(
            thread::Builder::new()
                .name("xiu-pty-waiter".into())
                .spawn(move || {
                    let ended = p.wait();
                    (s.notify)(Event::Exited(ended));
                })?,
        );
        Ok(Session {
            shared,
            pty,
            threads: Mutex::new(threads),
        })
    }

    /// The child's process id.
    pub fn pid(&self) -> u32 {
        self.pty.pid()
    }

    /// A key's bytes, through the admission rule (rule 3).
    pub fn key(&self, bytes: &[u8]) -> Admit {
        self.queue(|o| o.key(bytes))
    }

    /// A paste, through the admission rule; bracketed when the program asked for it (mode 2004).
    pub fn paste(&self, text: &[u8], bracketed: bool) -> Admit {
        self.queue(|o| o.paste(text, bracketed))
    }

    /// A reply from outside the reader (the reader's own go in through [`Feed`]); dropped and counted when full.
    pub fn reply(&self, bytes: Vec<u8>) -> bool {
        self.queue(|o| o.reply(bytes))
    }

    /// A new size; it reaches the pty before the next write.
    pub fn resize(&self, size: Size) {
        self.queue(|o| o.resize(size))
    }

    /// Ctrl+C behind a queued paste (rule 5); the bytes of paste dropped.
    pub fn interrupt(&self) -> usize {
        self.queue(|o| o.interrupt())
    }

    /// Replies dropped so far because their queue was full (`term.cap`).
    pub fn replies_dropped(&self) -> u64 {
        self.shared.outbox.lock().replies_dropped
    }

    /// The UI took the frame: the next output wakes it again (rule 8).
    pub fn frame_taken(&self) {
        self.shared.wake.lower();
    }

    /// The tab's processes (the job's).
    pub fn running(&self) -> Vec<Proc> {
        self.pty.running()
    }

    /// Ends every process of the tab: only ever at your order (§14).
    pub fn end_forcibly(&self) -> std::io::Result<()> {
        self.pty.end_forcibly()
    }

    /// Whether the close is done.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }

    /// The graceful close (rule 6): the writer stops, and the closer thread closes the pseudoconsole once the
    /// session has produced output or 2 s have passed. Returns at once; [`Event::Closed`] says when it is done. A
    /// second call does nothing.
    pub fn close(&self) -> std::io::Result<()> {
        if self.shared.closing.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let s = self.shared.clone();
        let p = self.pty.clone();
        let closer = thread::Builder::new()
            .name("xiu-pty-closer".into())
            .spawn(move || close_when_open(&s, &*p))?;
        self.threads.lock().push(closer);
        Ok(())
    }

    /// C1's probe of why rule 6 has its gate (question 8: a tab closed while its child is still starting): the
    /// close on the closer thread without waiting for output or 2 s. Never used by a tab.
    #[doc(hidden)]
    pub fn close_without_its_gate_for_c1(&self) -> std::io::Result<()> {
        self.shared.gate.lock().output();
        self.close()
    }

    /// Waits for every thread of the session to end (after the close, once the child and the output have ended).
    pub fn join(&self) {
        let threads: Vec<_> = self.threads.lock().drain(..).collect();
        for t in threads {
            let _ = t.join();
        }
    }

    fn queue<R>(&self, f: impl FnOnce(&mut Outbox) -> R) -> R {
        let r = f(&mut self.shared.outbox.lock());
        self.shared.work.notify_one();
        r
    }
}

fn read_loop<F: Feed>(mut reader: Box<dyn Read + Send>, s: &Shared, state: &FairLock<F>) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        {
            let mut gate = s.gate.lock();
            gate.output();
        }
        s.gate_changed.notify_all();
        let replies = state.with_fair(|st| {
            let mut replies = Vec::new();
            st.feed(&buf[..n], &mut replies);
            replies
        });
        if !replies.is_empty() {
            let mut outbox = s.outbox.lock();
            for r in replies {
                outbox.reply(r);
            }
            drop(outbox);
            s.work.notify_one();
        }
        if s.wake.raise() {
            (s.notify)(Event::Output);
        }
    }
    (s.notify)(Event::OutputEnded);
}

fn write_loop(mut writer: Box<dyn Write + Send>, s: &Shared, pty: &dyn Pty) {
    loop {
        let action = {
            let mut outbox = s.outbox.lock();
            loop {
                if outbox.is_stopped() {
                    break None;
                }
                if let Some(a) = outbox.next_action() {
                    break Some(a);
                }
                s.work.wait(&mut outbox);
            }
        };
        let ok = match action {
            None => break,
            Some(Action::Resize(size)) => {
                if let Err(e) = pty.resize(size) {
                    // a refused size is not fatal: the next one is tried as it comes
                    log::debug!("the pty refused {}x{}: {e}", size.cols, size.rows);
                }
                true
            }
            Some(Action::Write(bytes)) => writer
                .write_all(&bytes)
                .and_then(|_| writer.flush())
                .is_ok(),
        };
        if !ok {
            (s.notify)(Event::WriteFailed);
            s.outbox.lock().stop();
            break;
        }
    }
    // the input stays open until the pseudoconsole is closed (rule 6): kept here, dropped by the closer
    let mut parked = s.parked_writer.lock();
    if !s.closed.load(Ordering::Acquire) {
        *parked = Some(writer);
    }
}

fn close_when_open(s: &Shared, pty: &dyn Pty) {
    {
        let mut gate = s.gate.lock();
        while !gate.open(s.clock.now()) {
            // a real wait, at most 50 ms at a time, so a clock that is not the system's is read again
            let wait = gate.remaining(s.clock.now()).min(Duration::from_millis(50));
            s.gate_changed
                .wait_for(&mut gate, wait.max(Duration::from_millis(1)));
        }
    }
    s.outbox.lock().stop();
    s.work.notify_all();
    pty.close();
    {
        let mut parked = s.parked_writer.lock();
        s.closed.store(true, Ordering::Release);
        parked.take(); // the input's end, closed only now
    }
    (s.notify)(Event::Closed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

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

    /// What happened, in order, across the threads.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn push(&self, what: impl Into<String>) {
            self.0.lock().push(what.into());
        }
        fn all(&self) -> Vec<String> {
            self.0.lock().clone()
        }
        fn has(&self, what: &str) -> bool {
            self.0.lock().iter().any(|e| e == what)
        }
    }

    /// A pty that records which thread closed it, and ends its child when told.
    struct FakePty {
        log: Log,
        closed_on: Mutex<Option<String>>,
        exit: Mutex<Option<mpsc::Receiver<Ended>>>,
    }

    impl Pty for FakePty {
        fn pid(&self) -> u32 {
            42
        }
        fn resize(&self, size: Size) -> std::io::Result<()> {
            self.log.push(format!("resize {}x{}", size.cols, size.rows));
            Ok(())
        }
        fn wait(&self) -> Ended {
            let rx = self.exit.lock().take();
            rx.and_then(|r| r.recv().ok()).unwrap_or(Ended::Unknown)
        }
        fn close(&self) {
            let name = thread::current().name().unwrap_or("?").to_string();
            self.log.push(format!("close on {name}"));
            *self.closed_on.lock() = Some(name);
        }
        fn running(&self) -> Vec<Proc> {
            Vec::new()
        }
        fn end_forcibly(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Output the test hands over chunk by chunk; ends when its sender is dropped.
    struct ChanReader {
        rx: mpsc::Receiver<Vec<u8>>,
        pending: Vec<u8>,
    }

    impl Read for ChanReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pending.is_empty() {
                match self.rx.recv() {
                    Ok(chunk) => self.pending = chunk,
                    Err(_) => return Ok(0),
                }
            }
            let n = self.pending.len().min(buf.len());
            buf[..n].copy_from_slice(&self.pending[..n]);
            self.pending.drain(..n);
            Ok(n)
        }
    }

    /// Input written: logged; blocks while `hold` is set (a program that never reads), fails once `broken`.
    struct LogWriter {
        log: Log,
        hold: Arc<(Mutex<bool>, Condvar)>,
        dropped: Arc<AtomicBool>,
    }

    impl Write for LogWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let (lock, cv) = &*self.hold;
            let mut held = lock.lock();
            while *held {
                cv.wait(&mut held);
            }
            self.log
                .push(format!("write {}", String::from_utf8_lossy(buf)));
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Drop for LogWriter {
        fn drop(&mut self) {
            self.log.push("input closed");
            self.dropped.store(true, Ordering::Release);
        }
    }

    /// The state: logs each chunk fed and answers `?` with a reply.
    struct Echo {
        log: Log,
        reply: Vec<u8>,
    }

    impl Feed for Echo {
        fn feed(&mut self, chunk: &[u8], replies: &mut Vec<Vec<u8>>) {
            self.log
                .push(format!("feed {}", String::from_utf8_lossy(chunk)));
            if chunk.contains(&b'?') {
                replies.push(self.reply.clone());
            }
        }
    }

    struct Rig {
        session: Session,
        log: Log,
        out: Option<mpsc::Sender<Vec<u8>>>,
        exit: mpsc::Sender<Ended>,
        hold: Arc<(Mutex<bool>, Condvar)>,
        clock: Arc<FakeClock>,
        pty: Arc<FakePty>,
        events: mpsc::Receiver<Event>,
        state: Arc<FairLock<Echo>>,
        input_dropped: Arc<AtomicBool>,
    }

    fn rig(reply: &[u8]) -> Rig {
        let log = Log::default();
        let (out_tx, out_rx) = mpsc::channel();
        let (exit_tx, exit_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let hold = Arc::new((Mutex::new(false), Condvar::new()));
        let dropped = Arc::new(AtomicBool::new(false));
        let pty = Arc::new(FakePty {
            log: log.clone(),
            closed_on: Mutex::new(None),
            exit: Mutex::new(Some(exit_rx)),
        });
        let clock = Arc::new(FakeClock::default());
        let state = Arc::new(FairLock::new(Echo {
            log: log.clone(),
            reply: reply.to_vec(),
        }));
        let ev_tx = Mutex::new(ev_tx);
        let notify: Notify = Arc::new(move |e| {
            let _ = ev_tx.lock().send(e);
        });
        let session = Session::start(
            Spawned {
                reader: Box::new(ChanReader {
                    rx: out_rx,
                    pending: Vec::new(),
                }),
                writer: Box::new(LogWriter {
                    log: log.clone(),
                    hold: hold.clone(),
                    dropped: dropped.clone(),
                }),
                pty: pty.clone(),
            },
            state.clone(),
            notify,
            clock.clone(),
        )
        .unwrap();
        Rig {
            session,
            log,
            out: Some(out_tx),
            exit: exit_tx,
            hold,
            clock,
            pty,
            events: ev_rx,
            state,
            input_dropped: dropped,
        }
    }

    fn wait_for(what: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !what() {
            assert!(Instant::now() < until, "timed out");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_event(r: &Rig, want: Event) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match r.events.recv_timeout(left) {
                Ok(e) if e == want => return,
                Ok(_) => continue,
                Err(_) => panic!("no {want:?}"),
            }
        }
    }

    fn finish(mut r: Rig) {
        r.out.take();
        let _ = r.exit.send(Ended::Exit(0));
        let (lock, cv) = &*r.hold;
        *lock.lock() = false;
        cv.notify_all();
        r.session.close().unwrap();
        r.clock.advance(Duration::from_secs(3));
        r.session.join();
    }

    #[test]
    fn the_close_runs_on_the_closer_thread_never_the_callers_or_the_readers() {
        let r = rig(b"");
        r.out.as_ref().unwrap().send(b"hello".to_vec()).unwrap();
        wait_for(|| r.log.has("feed hello"));
        r.session.close().unwrap();
        wait_event(&r, Event::Closed);
        assert_eq!(r.pty.closed_on.lock().as_deref(), Some("xiu-pty-closer"));
        assert!(r.session.is_closed());
        finish(r);
    }

    #[test]
    fn the_close_waits_for_output_or_two_seconds_and_the_input_stays_open_until_it() {
        let r = rig(b"");
        r.session.close().unwrap();
        // no output, the clock still: no close
        thread::sleep(Duration::from_millis(150));
        assert!(!r.log.has("close on xiu-pty-closer"));
        assert!(
            !r.input_dropped.load(Ordering::Acquire),
            "the input closed before the pseudoconsole"
        );
        r.clock.advance(Duration::from_millis(1999));
        thread::sleep(Duration::from_millis(150));
        assert!(!r.log.has("close on xiu-pty-closer"));
        r.clock.advance(Duration::from_millis(1));
        wait_event(&r, Event::Closed);
        let log = r.log.all();
        let close = log
            .iter()
            .position(|e| e == "close on xiu-pty-closer")
            .unwrap();
        let input = log.iter().position(|e| e == "input closed").unwrap();
        assert!(
            close < input,
            "the pseudoconsole closes before its input: {log:?}"
        );
        finish(r);
    }

    #[test]
    fn output_opens_the_close_gate_at_once() {
        let r = rig(b"");
        r.session.close().unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(!r.log.has("close on xiu-pty-closer"));
        r.out
            .as_ref()
            .unwrap()
            .send(b"first output".to_vec())
            .unwrap();
        wait_event(&r, Event::Closed);
        finish(r);
    }

    #[test]
    fn a_reader_kept_busy_while_input_never_drains_queues_then_drops_replies() {
        let r = rig(&[b'r'; 1024]);
        // the program never reads its input: every write blocks
        *r.hold.0.lock() = true;
        assert_eq!(
            r.session.paste(&vec![b'p'; 1024 * 1024], true),
            Admit::Queued
        );
        // and floods queries
        for i in 0..200 {
            r.out
                .as_ref()
                .unwrap()
                .send(format!("{i}?").into_bytes())
                .unwrap();
        }
        wait_for(|| r.log.has("feed 199?"));
        let fed = r
            .log
            .all()
            .iter()
            .filter(|e| e.starts_with("feed "))
            .count();
        assert_eq!(fed, 200, "the reader kept parsing");
        assert!(
            r.session.replies_dropped() >= 200 - 64,
            "replies dropped and counted when full"
        );
        assert!(r.session.replies_dropped() <= 200);
        finish(r);
    }

    #[test]
    fn the_ui_thread_gets_the_lock_between_two_chunks() {
        let r = rig(b"");
        let tx = r.out.as_ref().unwrap().clone();
        // the reader holds the lock while it feeds chunk 1; the UI asks for the lock meanwhile
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let state = r.state.clone();
        let ui_log = r.log.clone();
        let g = gate.clone();
        let ui = thread::spawn(move || {
            let (lock, cv) = &*g;
            let mut started = lock.lock();
            while !*started {
                cv.wait(&mut started);
            }
            drop(started);
            state.with(|_| ui_log.push("ui"));
        });
        // hold the state while both chunks are queued, so the reader is waiting for it with chunk 1 in hand
        r.state.with(|_| {
            tx.send(b"one".to_vec()).unwrap();
            tx.send(b"two".to_vec()).unwrap();
            thread::sleep(Duration::from_millis(50));
            let (lock, cv) = &*gate;
            *lock.lock() = true;
            cv.notify_all();
            thread::sleep(Duration::from_millis(50));
        });
        ui.join().unwrap();
        drop(tx);
        wait_for(|| r.log.has("feed two"));
        let log: Vec<String> = r
            .log
            .all()
            .into_iter()
            .filter(|e| e == "ui" || e.starts_with("feed"))
            .collect();
        let ui_at = log.iter().position(|e| e == "ui").unwrap();
        let two_at = log.iter().position(|e| e == "feed two").unwrap();
        assert!(
            ui_at < two_at,
            "the UI waited behind more than one chunk: {log:?}"
        );
        finish(r);
    }

    #[test]
    fn a_resize_reaches_the_pty_before_the_next_write() {
        let r = rig(b"");
        *r.hold.0.lock() = true;
        r.session.key(b"a");
        thread::sleep(Duration::from_millis(30)); // the writer is now blocked on "a"
        r.session.resize(Size::cells(80, 25));
        r.session.key(b"b");
        let (lock, cv) = &*r.hold;
        *lock.lock() = false;
        cv.notify_all();
        wait_for(|| r.log.has("write b"));
        let log: Vec<String> = r
            .log
            .all()
            .into_iter()
            .filter(|e| !e.starts_with("feed"))
            .collect();
        assert_eq!(log[..3], ["write a", "resize 80x25", "write b"]);
        finish(r);
    }

    #[test]
    fn one_wake_is_sent_until_the_frame_is_taken() {
        let r = rig(b"");
        for c in ["a", "b", "c"] {
            r.out.as_ref().unwrap().send(c.as_bytes().to_vec()).unwrap();
        }
        wait_for(|| r.log.has("feed c"));
        let wakes = r.events.try_iter().filter(|e| *e == Event::Output).count();
        assert_eq!(wakes, 1);
        r.session.frame_taken();
        r.out.as_ref().unwrap().send(b"d".to_vec()).unwrap();
        wait_event(&r, Event::Output);
        finish(r);
    }

    #[test]
    fn the_childs_end_and_the_outputs_end_are_told() {
        let mut r = rig(b"");
        r.exit.send(Ended::Exit(3)).unwrap();
        wait_event(&r, Event::Exited(Ended::Exit(3)));
        r.out.take();
        wait_event(&r, Event::OutputEnded);
        finish(r);
    }
}
