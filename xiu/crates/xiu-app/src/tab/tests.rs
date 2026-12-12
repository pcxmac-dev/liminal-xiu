//! Channel endpoints stand in for a child. Every running tab here uses the real session threads.
use super::*;
use crate::window::{Front, Surfaces};
use std::io::{self as stdio, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::time::Duration;
use xiu_pty::{Proc, Pty, Spawned};

const SIZE: Size = Size::cells(80, 24);
const PID: u32 = 71;

fn received<T>(rx: &Receiver<T>) -> T {
    rx.recv_timeout(Duration::from_secs(5))
        .expect("stand-in worker did not reach the expected step")
}

struct Reader {
    rx: Receiver<Vec<u8>>,
    ready: Sender<()>,
    tail: stdio::Cursor<Vec<u8>>,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> stdio::Result<usize> {
        if self.tail.position() == self.tail.get_ref().len() as u64 {
            let _ = self.ready.send(());
            self.tail = stdio::Cursor::new(self.rx.recv().unwrap_or_default());
        }
        self.tail.read(buf)
    }
}

struct Writer(Sender<Vec<u8>>);
impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> stdio::Result<usize> {
        self.0
            .send(buf.to_vec())
            .map_err(|_| stdio::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> stdio::Result<()> {
        Ok(())
    }
}

struct FakePty {
    sizes: Sender<Size>,
    exit: Mutex<Receiver<Ended>>,
    output: Sender<Vec<u8>>,
    running: Arc<Mutex<Option<Vec<Proc>>>>,
    closed: Sender<()>,
    forced: Arc<AtomicUsize>,
}

impl Pty for FakePty {
    fn pid(&self) -> u32 {
        PID
    }
    fn resize(&self, size: Size) -> stdio::Result<()> {
        let _ = self.sizes.send(size);
        Ok(())
    }
    fn wait(&self) -> Ended {
        self.exit.lock().unwrap().recv().unwrap_or(Ended::Unknown)
    }
    fn close(&self) {
        let _ = self.closed.send(());
        let _ = self.output.send(Vec::new());
    }
    fn running(&self) -> Option<Vec<Proc>> {
        self.running.lock().unwrap().clone()
    }
    fn end_forcibly(&self) -> stdio::Result<()> {
        self.forced.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn close_gated(&self) -> bool {
        false
    }
}

struct OnceStarter {
    started: Mutex<Option<Started>>,
    calls: AtomicUsize,
}

impl Starter for OnceStarter {
    fn start(&self, _: Size) -> Result<Started, StartError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.started.lock().unwrap().take().ok_or(StartError::NoPty)
    }
}

struct Ports {
    output: Sender<Vec<u8>>,
    ready: Receiver<()>,
    exit: Sender<Ended>,
    sizes: Receiver<Size>,
    running: Arc<Mutex<Option<Vec<Proc>>>>,
    closed: Receiver<()>,
    forced: Arc<AtomicUsize>,
}

fn stand_in(kind: Kind, writer: impl Write + Send + 'static) -> (OnceStarter, Ports) {
    let (output, reader) = mpsc::channel();
    let (ready_tx, ready) = mpsc::channel();
    let (exit, wait) = mpsc::channel();
    let (resize, sizes) = mpsc::channel();
    let (close, closed) = mpsc::channel();
    let running = Arc::new(Mutex::new(Some(vec![Proc {
        pid: PID,
        name: "shell".into(),
    }])));
    let forced = Arc::new(AtomicUsize::new(0));
    let pty = FakePty {
        sizes: resize,
        exit: Mutex::new(wait),
        output: output.clone(),
        running: running.clone(),
        closed: close,
        forced: forced.clone(),
    };
    let spawned = Spawned::new(
        Box::new(Reader {
            rx: reader,
            ready: ready_tx,
            tail: stdio::Cursor::new(Vec::new()),
        }),
        Box::new(writer),
        Arc::new(pty),
    );
    (
        OnceStarter {
            started: Mutex::new(Some(Started {
                spawned,
                kind,
                profile: "test shell".into(),
            })),
            calls: AtomicUsize::new(0),
        },
        Ports {
            output,
            ready,
            exit,
            sizes,
            running,
            closed,
            forced,
        },
    )
}

fn wake_channel() -> (WakeSender<SyncSender<UserEvent>>, Receiver<UserEvent>) {
    let (tx, rx) = mpsc::sync_channel(128);
    (WakeSender::new(tx, |p, e| p.try_send(e).is_ok()), rx)
}

pub(crate) struct Harness {
    pub tab: Tab,
    pub output: Sender<Vec<u8>>,
    pub exit: Sender<Ended>,
    pub wakes: Receiver<UserEvent>,
    pub writes: Receiver<Vec<u8>>,
    pub sizes: Receiver<Size>,
    pub running: Arc<Mutex<Option<Vec<Proc>>>>,
    pub forced: Arc<AtomicUsize>,
    pub closed: Receiver<()>,
    ready: Receiver<()>,
}

impl Harness {
    pub(crate) fn new(kind: Kind) -> Self {
        let (tx, rx) = mpsc::channel();
        Self::make(kind, Writer(tx), rx)
    }

    pub(super) fn with_writer(kind: Kind, writer: impl Write + Send + 'static) -> Self {
        Self::make(kind, writer, mpsc::channel().1)
    }

    fn make(kind: Kind, writer: impl Write + Send + 'static, writes: Receiver<Vec<u8>>) -> Self {
        let (starter, ports) = stand_in(kind, writer);
        let (waker, wakes) = wake_channel();
        let tab = Tab::start(
            1,
            SIZE,
            &starter,
            waker,
            Instant::now(),
            &mut crate::keyboard::Keyboard::default(),
        )
        .unwrap();
        received(&ports.ready);
        Self {
            tab,
            output: ports.output,
            exit: ports.exit,
            wakes,
            writes,
            sizes: ports.sizes,
            running: ports.running,
            closed: ports.closed,
            forced: ports.forced,
            ready: ports.ready,
        }
    }

    pub(super) fn fed(&self, bytes: &[u8]) {
        self.output.send(bytes.to_vec()).unwrap();
        // The next read starts only after the previous parse, queue, and notify have completed.
        received(&self.ready);
    }

    fn wake(&mut self) -> Update {
        received(&self.wakes);
        self.tab.take_wake(0)
    }
}

fn screen(tab: &Tab) -> String {
    tab.state.with(|s| {
        let mut screen = String::new();
        for row in 0..s.term.rows() {
            let mut line = String::new();
            for cell in s.term.row_cells(row) {
                s.term.cell_text(cell, &mut line);
            }
            screen.push_str(line.trim_end());
            screen.push('\n');
        }
        screen
    })
}

#[test]
fn a_reader_parses_replies_and_sends_only_one_pending_wake() {
    let mut h = Harness::new(Kind::Conpty);
    h.fed(b"first ");
    h.fed(b"second\x1b[c");
    assert_eq!(received(&h.wakes), UserEvent::PtyOutput { tab: 1 });
    assert!(h.wakes.try_recv().is_err());
    assert_eq!(received(&h.writes), xiu_term::DA1);
    assert!(screen(&h.tab).starts_with("first second"));
    h.tab.take_wake(0);
    h.fed(b" third");
    assert_eq!(received(&h.wakes), UserEvent::PtyOutput { tab: 1 });
}

#[test]
fn exit_wakes_round_trip_native_statuses_and_keep_unknown_in_the_queue() {
    for (kind, how) in [
        (Kind::Linux, Ended::Exit(123)),
        (Kind::Linux, Ended::Signal(15)),
        (Kind::Conpty, Ended::Exit(3)),
        (Kind::Conpty, Ended::Status(0xc000013a)),
        (Kind::Linux, Ended::Unknown),
    ] {
        let h = Harness::new(kind);
        h.exit.send(how).unwrap();
        let UserEvent::ChildExited { tab, status } = received(&h.wakes) else {
            panic!("expected exit")
        };
        assert_eq!(tab, h.tab.id);
        assert_eq!(
            h.tab.events.lock().unwrap().front(),
            Some(&Event::Exited(how))
        );
        if how != Ended::Unknown {
            assert_eq!(
                if kind == Kind::Linux {
                    Ended::from_wait_status(status)
                } else {
                    Ended::from_windows(status as u32)
                },
                how
            );
        }
    }
}

#[test]
fn show_once_opens_the_first_child_and_ignores_other_ids() {
    let (starter, _ports) = stand_in(Kind::Linux, stdio::sink());
    let (wakes, _events) = wake_channel();
    let mut surfaces = Surfaces::default();
    let mut keyboard = crate::keyboard::Keyboard::default();
    for (shown, calls, front) in [
        (false, 0, Front::Root),
        (true, 1, Front::Tab),
        (false, 1, Front::Tab),
        (true, 1, Front::Tab),
    ] {
        surfaces
            .show(
                shown,
                SIZE,
                &starter,
                wakes.clone(),
                Instant::now(),
                &mut keyboard,
            )
            .unwrap();
        assert_eq!(starter.calls.load(Ordering::SeqCst), calls);
        assert_eq!(surfaces.front, front);
        assert!(surfaces.get_mut(0).is_none());
        assert!(surfaces.get_mut(2).is_none());
    }
    assert_eq!(surfaces.get_mut(1).unwrap().id, 1);
}

struct FailSession(OnceStarter);

#[test]
fn removal_and_successful_restart_release_the_registry_session() {
    let (first, ports) = stand_in(Kind::Linux, stdio::sink());
    let (wakes, events) = wake_channel();
    let mut surfaces = Surfaces::default();
    let mut keyboard = crate::keyboard::Keyboard::default();
    surfaces
        .show(
            true,
            SIZE,
            &first,
            wakes.clone(),
            Instant::now(),
            &mut keyboard,
        )
        .unwrap();
    let session = surfaces.tab.as_ref().unwrap().session.clone();
    assert_eq!(Arc::strong_count(&session), 3, "tab, registry and test");
    ports.output.send(Vec::new()).unwrap();
    ports.exit.send(Ended::Exit(0)).unwrap();
    while !surfaces.tab.as_ref().unwrap().ended() {
        received(&events);
        surfaces.tab.as_mut().unwrap().take_wake(0);
    }
    let (replacement, new_ports) = stand_in(Kind::Linux, stdio::sink());
    surfaces.restart(SIZE, &replacement, wakes).unwrap();
    assert_eq!(Arc::strong_count(&session), 1);
    drop(session);
    received(&ports.closed);
    let session = surfaces.tab.as_ref().unwrap().session.clone();
    assert_eq!(Arc::strong_count(&session), 3);
    surfaces.remove_tab();
    assert_eq!(Arc::strong_count(&session), 1);
    drop(session);
    received(&new_ports.closed);
}
impl Starter for FailSession {
    fn start(&self, size: Size) -> Result<Started, StartError> {
        self.0.start(size)
    }
    fn connect(&self, _: Spawned, _: Arc<FairLock<TabState>>, _: Notify) -> stdio::Result<Session> {
        Err(stdio::ErrorKind::OutOfMemory.into())
    }
}
#[test]
fn start_or_worker_failure_keeps_root_and_does_not_retry() {
    let (starter, _ports) = stand_in(Kind::Linux, stdio::sink());
    let session_fails = FailSession(starter);
    let missing = OnceStarter {
        started: Mutex::new(None),
        calls: AtomicUsize::new(0),
    };
    let (wakes, _) = wake_channel();
    for (start, name) in [
        (&session_fails as &dyn Starter, "test shell"),
        (&missing, "login shell"),
    ] {
        let mut surfaces = Surfaces::default();
        let mut notices = Vec::new();
        let mut keyboard = crate::keyboard::Keyboard::default();
        for shown in [false, true, false, true] {
            if let Err(e) = surfaces.show(
                shown,
                SIZE,
                start,
                wakes.clone(),
                Instant::now(),
                &mut keyboard,
            ) {
                notices.push(e.notice());
            }
        }
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains(name));
        assert!(surfaces.tab.is_none());
        assert_eq!(surfaces.front, Front::Root);
    }
}

#[test]
fn first_output_can_only_request_a_scan_after_a_hidden_minute() {
    let (starter, ports) = stand_in(Kind::Linux, stdio::sink());
    ports
        .output
        .send(b"\x1b]20463;xiu-keyboard;1;scan\x07".to_vec())
        .unwrap();
    let (wakes, events) = wake_channel();
    let window_started = Instant::now() - Duration::from_secs(60);
    let tab = Tab::start(
        1,
        SIZE,
        &starter,
        wakes,
        window_started,
        &mut crate::keyboard::Keyboard::default(),
    )
    .unwrap();
    received(&events);
    assert_eq!(
        tab.state.with(|s| s.term.keyboard_activity(60_000)),
        xiu_term::keyboard::Activity::Idle
    );
    assert!(
        tab.state
            .with(|s| s.term.keyboard_pending(60_000).is_some())
    );
}

#[test]
fn title_bell_folder_and_clipboard_events_are_drained_only_by_the_ui() {
    let mut h = Harness::new(Kind::Linux);
    h.tab.viewer = viewer::Sink::new(xiu_core::Deployment::Desktop, None, false);
    h.fed(b"\x1b]2;day\x07\x07\x1b]7;file:///a/b\x07\x1b]52;c;WWVz\x07");
    assert!(h.tab.title.is_empty());
    assert!(h.wake().bell);
    assert_eq!(
        xiu_core::title::tab_window_title(Some(&h.tab.title), &h.tab.profile),
        "Liminal 修 · day"
    );
    assert_eq!(h.tab.viewer.desktop_folder.as_deref(), Some("file:///a/b"));
    assert_eq!(h.tab.viewer.discarded, 1);
    h.fed(b"\x1b]2;\x07");
    assert!(!h.wake().bell);
    assert_eq!(
        xiu_core::title::tab_window_title(Some(&h.tab.title), &h.tab.profile),
        "Liminal 修 · test shell"
    );
}

#[test]
fn hosted_output_cannot_bypass_the_tab_viewer() {
    let mut h = Harness::new(Kind::Linux);
    h.tab.viewer = viewer::Sink::new(xiu_core::Deployment::Hosted, None, false);
    h.fed(b"\x1b]7;file:///a/b\x07\x1b]52;c;WWVz\x07\x1b]8;;file:///local\x07x\x1b]8;;\x07");
    h.tab.state.with(|s| s.term.request_open_link(0, 0));
    assert!(h.wake().viewer.is_empty());
    assert_eq!(h.tab.viewer.discarded, 1);
    assert!(h.tab.viewer.desktop_folder.is_none());
    h.tab.viewer = viewer::Sink::new(xiu_core::Deployment::Hosted, None, true);
    h.fed(b"\x1b]52;c;WWVz\x07\x1b]8;;https://example.test\x07x\x1b]8;;\x07");
    h.tab.state.with(|s| s.term.request_open_link(0, 1));
    assert_eq!(
        h.wake().viewer,
        [
            xiu_term::ViewerAction::Clipboard("Yes".into()),
            xiu_term::ViewerAction::Open("https://example.test".into()),
        ]
    );
}

#[test]
fn reset_restores_the_profile_title_even_after_an_osc_in_the_same_chunk() {
    for one_chunk in [false, true] {
        let mut h = Harness::new(Kind::Linux);
        if one_chunk {
            h.fed(b"\x1b]2;temporary\x07\x1bc");
        } else {
            h.fed(b"\x1b]2;temporary\x07");
            h.wake();
            assert_eq!(h.tab.title, "temporary");
            h.fed(b"\x1bc");
        }
        h.wake();
        assert_eq!(
            xiu_core::title::tab_window_title(Some(&h.tab.title), &h.tab.profile),
            "Liminal 修 · test shell"
        );
    }
}

#[test]
fn both_linux_exit_orders_append_exactly_one_ended_line_after_the_last_output() {
    for eof_first in [false, true] {
        let mut h = Harness::new(Kind::Linux);
        h.fed(b"last output");
        h.wake();
        if eof_first {
            h.output.send(vec![]).unwrap();
        } else {
            h.exit.send(Ended::Signal(15)).unwrap();
        }
        h.wake();
        assert!(!h.tab.ended());
        assert!(!screen(&h.tab).contains("shell ended"));
        if eof_first {
            h.exit.send(Ended::Signal(15)).unwrap();
        } else {
            h.output.send(vec![]).unwrap();
        }
        h.wake();
        assert!(h.tab.ended());
        h.tab.take_wake(0);
        let text = screen(&h.tab);
        assert!(text.contains("last output"));
        assert_eq!(
            text.matches("the shell ended (ended by signal 15, TERM) at ")
                .count(),
            1
        );
        assert!(text.replace('\n', "").contains(ended_hint(true)));
        assert!(!h.tab.accepts_input());
    }
}

#[test]
fn conpty_closes_to_finish_output_and_waits_for_left_behind_jobs() {
    for busy in [false, true] {
        let mut h = Harness::new(Kind::Conpty);
        if busy {
            h.running.lock().unwrap().as_mut().unwrap().push(Proc {
                pid: 72,
                name: "editor".into(),
            });
        }
        h.exit.send(Ended::Exit(0)).unwrap();
        let update = h.wake();
        assert!(!h.tab.ended());
        if busy {
            assert!(update.notices.is_empty());
            assert!(h.tab.widget.as_ref().unwrap().title_lines[0].contains("editor"));
            assert!(h.tab.awaiting_close());
            h.tab.answer_widget(1, xiu_core::menu::Action::KeepTab);
            assert!(h.tab.widget.is_none());
            assert_eq!(h.tab.left_behind_deadline(), Some(500));
            h.tab.poll_left_behind(500);
            assert!(h.closed.try_recv().is_err());
            assert!(!screen(&h.tab).contains("the shell ended"));
            *h.running.lock().unwrap() = Some(vec![]);
            assert!(h.tab.poll_left_behind(1000));
            assert!(h.tab.widget.is_none());
        } else {
            assert!(update.notices.is_empty());
        }
        received(&h.closed);
        while !h.tab.ended() {
            h.wake();
        }
        assert!(screen(&h.tab).contains("the shell ended (exit 0) at "));
        assert_eq!(h.forced.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn hangup_or_exit_releases_the_tabs_keyboard_lease() {
    for output_ended in [false, true] {
        let mut h = Harness::new(Kind::Linux);
        h.fed(b"\x1b]20463;xiu-keyboard;1;scan\x07");
        h.wake();
        h.tab.poll_io(0, true);
        h.tab
            .answer_widget(0, xiu_core::menu::Action::AllowKeyboard);
        assert_eq!(
            h.tab.state.with(|s| s.term.keyboard_activity(0)),
            xiu_term::keyboard::Activity::Scan
        );
        if output_ended {
            h.output.send(vec![]).unwrap();
        } else {
            h.exit.send(Ended::Exit(0)).unwrap();
        }
        h.wake();
        assert_eq!(
            h.tab.state.with(|s| s.term.keyboard_activity(0)),
            xiu_term::keyboard::Activity::Idle
        );
    }
}

#[test]
fn failed_reader_or_writer_offers_root_once_and_blocks_further_input() {
    for event in [Event::FeedFailed, Event::WriteFailed] {
        let mut h = Harness::new(Kind::Linux);
        // The session tests cover worker panics and I/O errors. Inject their notifications
        // here at our boundary to exercise identical delivery and UI decisions.
        let (wakes, events) = wake_channel();
        let send = notify(1, Kind::Linux, h.tab.events.clone(), wakes);
        send(event);
        send(event);
        assert_eq!(received(&events), UserEvent::PtyOutput { tab: 1 });
        let update = h.tab.take_wake(0);
        assert!(update.failed);
        assert_eq!(update.notices.len(), 1);
        assert!(update.notices[0].contains("line shell"));
        assert!(h.tab.failed);
        assert!(!h.tab.accepts_input());
        assert!(
            !h.tab.ended(),
            "a failed pipe does not prove the programs have exited"
        );
    }
}

#[test]
fn enter_archives_the_screen_and_runs_the_next_shell_with_the_same_id() {
    let mut h = Harness::new(Kind::Linux);
    h.fed(b"first session");
    h.wake();
    let (starter, ports) = stand_in(Kind::Linux, stdio::sink());
    let (wakes, events) = wake_channel();
    h.tab.restart(SIZE, &starter, wakes.clone()).unwrap();
    assert_eq!(starter.calls.load(Ordering::SeqCst), 0);
    h.output.send(Vec::new()).unwrap();
    h.exit.send(Ended::Exit(0)).unwrap();
    while !h.tab.ended() {
        h.wake();
    }
    struct LateFailure {
        starter: OnceStarter,
        running_reader: Mutex<Option<Session>>,
    }
    impl Starter for LateFailure {
        fn start(&self, size: Size) -> Result<Started, StartError> {
            self.starter.start(size)
        }
        fn connect(
            &self,
            child: Spawned,
            state: Arc<FairLock<TabState>>,
            wake: Notify,
        ) -> stdio::Result<Session> {
            // A later worker fails after the reader is already independently consuming output.
            *self.running_reader.lock().unwrap() = Some(self.starter.connect(child, state, wake)?);
            Err(stdio::ErrorKind::OutOfMemory.into())
        }
    }
    let (broken, ends) = stand_in(Kind::Linux, stdio::sink());
    let failure = LateFailure {
        starter: broken,
        running_reader: Mutex::new(None),
    };
    let before = screen(&h.tab);
    let (failed_wakes, failed_events) = wake_channel();
    ends.output.send(b"abandoned reader".to_vec()).unwrap();
    assert!(h.tab.restart(SIZE, &failure, failed_wakes).is_err());
    assert_eq!(received(&failed_events), UserEvent::PtyOutput { tab: 1 });
    assert!(h.tab.ended());
    assert_eq!(screen(&h.tab), before);
    ports.output.send(b"next session".to_vec()).unwrap();
    h.tab.restart(SIZE, &starter, wakes).unwrap();
    assert_eq!(h.tab.state.with(|s| s.history_epoch), 1);
    assert_eq!(starter.calls.load(Ordering::SeqCst), 1);
    assert!(h.tab.accepts_input());
    assert!(h.tab.state.with(|s| s.term.scrollback().len() >= 2));
    assert_eq!(received(&events), UserEvent::PtyOutput { tab: 1 });
    let text = screen(&h.tab);
    assert!(text.starts_with("next session"));
    assert!(!text.contains("first session"));
}

#[test]
fn stand_in_session_records_no_program_or_input_content() {
    struct Capture(Mutex<Vec<String>>);
    static CAPTURE: Capture = Capture(Mutex::new(Vec::new()));
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            self.0
                .lock()
                .unwrap()
                .push(format!("{} {}", record.target(), record.args()));
        }
        fn flush(&self) {}
    }
    log::set_logger(&CAPTURE).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let mut h = Harness::new(Kind::Linux);
    h.fed(
        b"private-grid-marker\x1b]2;private-title-marker\x07\x1b]52;c;cHJpdmF0ZS1vc2MtbWFya2Vy\x07",
    );
    h.wake();
    assert_eq!(h.tab.title, "private-title-marker");
    h.tab = crate::window::tests::receive_preedit(h.tab, "private-compose-marker");
    h.fed(&b"scroll\r\n".repeat(50));
    h.tab.scroll(super::scroll::Motion::PageUp);
    assert!(h.tab.state.with(|s| s.scroll.anchor.is_some()));
    assert_eq!(h.tab.viewer.discarded, 1);
    h.tab.paste(0, "private-paste-marker\nsecond-line");
    h.tab.answer_widget(0, xiu_core::menu::Action::Paste);
    assert_eq!(received(&h.writes), b"private-paste-marker\rsecond-line");
    h.running.lock().unwrap().as_mut().unwrap().push(Proc {
        pid: 72,
        name: "private-program-marker".into(),
    });
    h.tab.request_close(0, super::io::CloseTarget::Tab);
    h.tab.answer_widget(1, xiu_core::menu::Action::Cancel);
    assert!(h.tab.widget.is_none());
    h.tab.program_key(
        0,
        &xiu_term::key_event::RawKey {
            code: "KeyA",
            pressed: true,
            text: Some("private-key-marker"),
            ..Default::default()
        },
    );
    assert_eq!(received(&h.writes), b"private-key-marker");
    h.output.send(Vec::new()).unwrap();
    h.exit.send(Ended::Exit(42)).unwrap();
    while !h.tab.ended() {
        h.wake();
    }
    let records = CAPTURE.0.lock().unwrap().join("\n");
    assert!(records.contains("term.open:") && records.contains("term.end:"));
    assert!(records.contains("ime Preedit(") && records.contains("term.close:"));
    for marker in [
        "private-grid-marker",
        "private-title-marker",
        "private-osc-marker",
        "cHJpdmF0ZS1vc2MtbWFya2Vy",
        "private-paste-marker",
        "private-key-marker",
        "private-program-marker",
        "private-compose-marker",
    ] {
        assert!(!records.contains(marker));
    }
}
