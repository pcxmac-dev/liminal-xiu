use std::cell::Cell;
use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use super::*;
use crate::tab::tests::Harness;
use xiu_core::wake::UserEvent;
use xiu_pty::Proc;
use xiu_pty::rules::{PASTE_END, PASTE_START, WRITE_CHUNK};
use xiu_term::input::Mods;

fn recv<T>(receiver: &Receiver<T>) -> T {
    receiver
        .recv_timeout(Duration::from_secs(4))
        .expect("stand-in event")
}

fn feed(h: &mut Harness, bytes: &[u8]) {
    h.output.send(bytes.to_vec()).unwrap();
    assert!(matches!(recv(&h.wakes), UserEvent::PtyOutput { tab: 1 }));
    h.tab.take_wake(0);
}

fn key<'a>(code: &'a str, logical: &'a str) -> RawKey<'a> {
    RawKey {
        code,
        logical,
        pressed: true,
        ..Default::default()
    }
}

fn ctrl<'a>(code: &'a str, logical: &'a str) -> RawKey<'a> {
    RawKey {
        mods: Mods {
            ctrl: true,
            ..Default::default()
        },
        ..key(code, logical)
    }
}

fn owner(h: &mut Harness) {
    h.tab.state.with(|s| s.term.keyboard_owner(true));
}

/// Log the first write before blocking it. The test can then fill the queue,
/// interrupt, and release that exact write without sleeps or scheduling guesses.
struct GatedWriter {
    writes: Sender<Vec<u8>>,
    first: Option<Receiver<()>>,
}

impl Write for GatedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writes
            .send(buf.to_vec())
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        if let Some(first) = self.first.take() {
            first.recv().map_err(|_| io::ErrorKind::BrokenPipe)?;
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn gated() -> (Harness, Receiver<Vec<u8>>, Sender<()>) {
    let (tx, writes) = mpsc::channel();
    let (release, rx) = mpsc::channel();
    let writer = GatedWriter {
        writes: tx,
        first: Some(rx),
    };
    (Harness::with_writer(Kind::Linux, writer), writes, release)
}

#[test]
fn the_grid_clamps_cells_and_passes_the_text_areas_pixels() {
    let cell = CellSize {
        width: 8,
        height: 16,
    };
    let margins = Margins {
        left: 2,
        top: 20,
        right: 8,
        bottom: 3,
    };
    assert_eq!(
        grid_size((811, 347), cell, margins),
        Size {
            cols: 100,
            rows: 20,
            px_width: 801,
            px_height: 324
        }
    );
    assert_eq!(grid_size((1, 1), cell, margins), Size::cells(2, 1));
    assert_eq!(
        grid_size((u32::MAX, u32::MAX), cell, margins),
        Size {
            cols: 1000,
            rows: 500,
            px_width: u16::MAX,
            px_height: u16::MAX
        }
    );
}

#[test]
fn resize_reflows_now_and_only_the_latest_size_reaches_the_writer_after_50_ms() {
    let mut h = Harness::new(Kind::Linux);
    for (now, cols) in [(0, 30), (20, 42), (40, 61)] {
        h.tab.resize(now, Size::cells(cols, 9));
        assert_eq!(
            h.tab.state.with(|s| (s.term.cols(), s.term.rows())),
            (cols as usize, 9)
        );
        assert_eq!(h.tab.io_deadline(), Some(now + 50));
        h.tab.poll_io(now + 19, false);
        assert!(h.sizes.try_recv().is_err());
    }
    h.tab.poll_io(89, false);
    assert!(h.sizes.try_recv().is_err());
    h.tab.poll_io(90, false);
    assert_eq!(recv(&h.sizes), Size::cells(61, 9));
    assert_eq!(h.tab.io_deadline(), None);
}

#[test]
fn a_key_flushes_a_pending_resize_before_the_first_write() {
    let (sizes_tx, sizes_rx) = mpsc::channel::<Receiver<Size>>();
    let (order_tx, order_rx) = mpsc::channel();
    struct CheckOrder(Receiver<Receiver<Size>>, Sender<(Size, Vec<u8>)>);
    impl Write for CheckOrder {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let sizes = recv(&self.0);
            let size = sizes.try_recv().expect("resize before writer was called");
            self.1.send((size, bytes.to_vec())).unwrap();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut h = Harness::with_writer(Kind::Linux, CheckOrder(sizes_rx, order_tx));
    owner(&mut h);
    sizes_tx
        .send(std::mem::replace(&mut h.sizes, mpsc::channel().1))
        .unwrap();
    let size = Size {
        cols: 20,
        rows: 9,
        px_width: 199,
        px_height: 130,
    };
    h.tab.resize(10, size);
    h.tab.program_key(11, &key("KeyA", "a"));
    assert_eq!(recv(&order_rx), (size, b"a".to_vec()));
}

#[test]
fn a_pixel_resize_ends_the_hold_and_updates_only_unix_pty_pixels_without_reflow() {
    for kind in [Kind::Linux, Kind::Conpty] {
        let mut h = Harness::new(kind);
        feed(&mut h, b"\x1b[?2026h");
        let damage = h.tab.state.with(|s| s.term.generation());
        let original = h.tab.io.resize.size;
        assert!(h.tab.held(0));
        h.tab.resize(1, original);
        assert!(h.tab.held(1), "an unchanged window size keeps the hold");
        let pixels = Size {
            px_width: 641,
            px_height: 481,
            ..original
        };
        h.tab.resize(2, pixels);
        assert!(!h.tab.held(2), "an actual resize ends the hold");
        assert_eq!(
            damage,
            h.tab.state.with(|s| s.term.generation()),
            "pixel-only changes preserve the cell grid"
        );
        if kind == Kind::Conpty {
            assert_eq!(h.tab.io_deadline(), None, "ConPTY takes cells alone");
        } else {
            assert_eq!(h.tab.io_deadline(), Some(52));
            h.tab.poll_io(52, false);
            assert_eq!(recv(&h.sizes), pixels);
        }
    }
}

#[test]
fn focus_requires_mode_1004_and_passes_queued_keys_through_the_reply_lane() {
    let (mut h, writes, release) = gated();
    h.tab.focus(true);
    h.tab.ime_commit("中");
    assert_eq!(recv(&writes), "中".as_bytes());
    feed(&mut h, b"\x1b[?1004h");
    h.tab.ime_commit("a");
    let size = Size::cells(51, 25);
    h.tab.resize(0, size);
    h.tab.focus(false);
    assert_eq!(h.tab.io.resize.due, None);
    release.send(()).unwrap();
    assert_eq!(recv(&h.sizes), size);
    assert_eq!(recv(&writes), b"\x1b[O");
    assert_eq!(recv(&writes), b"a");
    h.tab.focus(true);
    assert_eq!(recv(&writes), b"\x1b[I");
}

#[test]
fn the_bell_only_calls_for_attention_when_unfocused_and_every_200_ms() {
    let mut h = Harness::new(Kind::Linux);
    assert!(!h.tab.ring_bell(1, true));
    assert!(h.tab.ring_bell(1, false));
    assert!(!h.tab.ring_bell(200, false));
    assert!(h.tab.ring_bell(201, false));
}

#[test]
fn synchronized_output_parses_while_held_and_releases_on_reset_resize_or_timeout() {
    let mut h = Harness::new(Kind::Linux);
    feed(&mut h, b"\x1b[?2026h");
    assert!(h.tab.held(5));
    feed(&mut h, b"parsed");
    assert_eq!(h.tab.state.with(|s| s.term.cursor().col), 6);
    assert!(h.tab.held(154));
    assert_eq!(h.tab.io_deadline(), Some(155));
    assert!(h.tab.poll_io(155, false).0);
    assert!(!h.tab.held(156));
    assert!(!h.tab.poll_io(157, false).0, "one expiry redraw");
    feed(&mut h, b"\x1b[?2026l");
    assert!(!h.tab.held(200));
    feed(&mut h, b"\x1b[?2026h");
    assert!(h.tab.held(201));
    feed(&mut h, b"\x1b[?2026l");
    assert!(h.tab.poll_io(202, false).0);
    feed(&mut h, b"\x1b[?2026h");
    assert!(h.tab.held(203));
    h.tab.resize(204, Size::cells(100, 10));
    assert!(!h.tab.held(204));
}

#[test]
fn the_keyboard_protocol_uses_the_tabs_layout_and_replies_for_scans() {
    let mut h = Harness::new(Kind::Linux);
    owner(&mut h);
    for (raw, expected) in [
        (ctrl("KeyV", "v"), b"\x16".as_slice()),
        (ctrl("KeyA", "ф"), b"\x01"),
        (key("F10", "F10"), b"\x1b[21~"),
        (
            RawKey {
                numlock: Some(true),
                ..key("Numpad5", "5")
            },
            b"5",
        ),
        (
            RawKey {
                numlock: Some(false),
                ..key("Numpad5", "Clear")
            },
            b"\x1b[E",
        ),
    ] {
        h.tab.program_key(0, &raw);
        assert_eq!(recv(&h.writes), expected);
    }
    let alt = key("AltLeft", "Alt");
    h.tab.program_key(1, &alt);
    h.tab.program_key(
        2,
        &RawKey {
            pressed: false,
            ..alt
        },
    );
    h.tab.program_key(3, &key("KeyA", "a"));
    assert_eq!(recv(&h.writes), b"a");
    h.tab.state.with(|s| {
        s.term
            .keyboard_restore(xiu_term::layout::Layout::parse("german").unwrap())
    });
    let altgr = RawKey {
        altgr: true,
        mods: Mods {
            alt: true,
            ctrl: true,
            shift: false,
        },
        ..key("KeyQ", "q")
    };
    h.tab.program_key(4, &altgr);
    assert_eq!(recv(&h.writes), b"@");
    feed(&mut h, b"\x1b]20463;xiu-keyboard;1;scan\x1b\\");
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 scan "));
    h.tab.program_key(5, &key("KeyA", "a"));
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 event 61 "));
}

#[test]
fn paste_refuses_unasked_lines_and_oversize_text_and_brackets_once() {
    let mut h = Harness::new(Kind::Linux);
    assert!(
        h.tab
            .paste(1, "private\ncommand")
            .unwrap()
            .contains("line breaks")
    );
    assert!(
        h.tab
            .paste(2, &"p".repeat(PASTE_MAX + 1))
            .unwrap()
            .contains("1 MiB")
    );
    feed(&mut h, b"\x1b[?2004h");
    assert!(h.tab.paste(3, "a\nb\x03").is_none());
    assert_eq!(recv(&h.writes), b"\x1b[200~a\nb\x1b[201~");
    assert_eq!(h.tab.io.refused_pastes, 2);
}

#[test]
fn the_key_that_ends_a_capture_owns_its_repeats_through_keyup() {
    for (request, press, expected) in [
        ("test;german", key("Enter", "Enter"), b"\r".as_slice()),
        ("scan", ctrl("KeyC", "c"), b"\x03"),
    ] {
        let mut h = Harness::new(Kind::Linux);
        owner(&mut h);
        feed(
            &mut h,
            format!("\x1b]20463;xiu-keyboard;1;{request}\x1b\\").as_bytes(),
        );
        let _opened = recv(&h.writes);
        h.tab.program_key(1, &press);
        assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 done "));
        h.tab.program_key(
            2,
            &RawKey {
                repeat: true,
                ..press
            },
        );
        h.tab.program_key(
            3,
            &RawKey {
                pressed: false,
                ..press
            },
        );
        h.tab.ime_commit("after keyup");
        assert_eq!(recv(&h.writes), b"after keyup");
        h.tab.program_key(4, &press);
        assert_eq!(recv(&h.writes), expected);
    }
    let mut h = Harness::new(Kind::Linux);
    owner(&mut h);
    feed(&mut h, b"\x1b]20463;xiu-keyboard;1;test;german\x1b\\");
    let _opened = recv(&h.writes);
    let chord = RawKey {
        mods: Mods {
            ctrl: true,
            shift: true,
            alt: false,
        },
        ..key("KeyW", "w")
    };
    h.tab.program_key(1, &chord);
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 done "));
    // Once the trial has ended, the shortcut router takes the chord's keyup.
    // Its next physical press is genuine even without seeing that release.
    h.tab.program_key(2, &key("KeyW", "w"));
    assert_eq!(recv(&h.writes), b"w");
}

#[test]
fn a_blocked_paste_waits_and_ctrl_c_closes_the_started_bracket_then_interrupts() {
    let (mut h, writes, release) = gated();
    owner(&mut h);
    feed(&mut h, b"\x1b[?2004h");
    let full = "x".repeat(PASTE_MAX);
    assert_eq!(h.tab.paste(0, &full), None);
    let first = recv(&writes);
    assert_eq!(first.len(), WRITE_CHUNK);
    assert!(first.starts_with(PASTE_START));
    assert!(h.tab.paste(1, &full).unwrap().contains("waiting for room"));
    let waiting = h.tab.io.pending_paste.as_ref().unwrap().bytes.as_ptr();
    assert_eq!(h.tab.poll_io(49, false).1, None);
    assert_eq!(h.tab.io.pending_paste.as_ref().unwrap().retry_at, 51);
    assert_eq!(h.tab.poll_io(51, false).1, None);
    assert_eq!(
        h.tab.io.pending_paste.as_ref().map(|p| p.retry_at),
        Some(101)
    );
    assert_eq!(
        waiting,
        h.tab.io.pending_paste.as_ref().unwrap().bytes.as_ptr()
    );
    h.tab.program_key(52, &ctrl("KeyC", "c"));
    assert!(h.tab.io.pending_paste.is_none());
    assert_eq!(
        h.tab.io.dropped_paste_bytes as usize,
        2 * PASTE_MAX - WRITE_CHUNK + PASTE_START.len()
    );
    release.send(()).unwrap();
    assert_eq!(recv(&writes), PASTE_END);
    assert_eq!(recv(&writes), b"\x03");
}

#[test]
fn waiting_paste_rechecks_bracketed_mode_and_is_admitted_after_room_returns() {
    let (mut h, writes, release) = gated();
    feed(&mut h, b"\x1b[?2004h");
    h.tab.ime_commit("a");
    assert_eq!(recv(&writes), b"a");
    h.tab.ime_commit("b");
    let full = "\n".repeat(PASTE_MAX);
    assert!(h.tab.paste(1, &full).is_some());
    feed(&mut h, b"\x1b[?2004l");
    assert!(h.tab.poll_io(2, true).1.unwrap().contains("line breaks"));
    assert!(h.tab.io.pending_paste.is_none());
    let single = "y".repeat(PASTE_MAX);
    assert!(h.tab.paste(3, &single).is_some());
    release.send(()).unwrap();
    assert_eq!(recv(&writes), b"b");
    assert_eq!(h.tab.poll_io(53, false).1, None);
    assert!(h.tab.io.pending_paste.is_none());
    let mut got = Vec::new();
    while got.len() < single.len() {
        got.extend(recv(&writes));
    }
    assert_eq!(got, single.as_bytes());
}

#[test]
fn a_second_paste_supersedes_the_waiter_and_a_full_queue_counts_a_dropped_key() {
    let (mut h, writes, release) = gated();
    owner(&mut h);
    h.tab.ime_commit("gate");
    assert_eq!(recv(&writes), b"gate");
    let full = "p".repeat(PASTE_MAX);
    assert!(h.tab.paste(1, &full).is_none());
    h.tab.program_key(2, &key("KeyA", "a"));
    assert_eq!(h.tab.io.dropped_keys, 1);
    assert!(h.tab.paste(3, "old").is_some());
    assert!(h.tab.paste(4, "new").is_some());
    assert_eq!(h.tab.io.dropped_paste_bytes, 3);
    assert_eq!(h.tab.io.pending_paste.as_ref().unwrap().bytes, b"new");
    release.send(()).unwrap();
    let mut bytes = 0;
    while bytes < PASTE_MAX {
        bytes += recv(&writes).len();
    }
    assert_eq!(h.tab.poll_io(54, false).1, None);
    assert_eq!(recv(&writes), b"new");
}

struct Foreground {
    id: Cell<u32>,
    calls: Cell<u32>,
}

impl ForegroundProbe for Foreground {
    fn sample(&self, _: &xiu_pty::session::Session) -> Option<Vec<u32>> {
        self.calls.set(self.calls.get() + 1);
        Some(vec![self.id.get()])
    }
}

#[test]
fn a_changed_foreground_cancels_keep_and_renew_but_an_unchanged_job_keeps_its_scan() {
    for kind in [Kind::Linux, Kind::Conpty] {
        let mut h = Harness::new(kind);
        owner(&mut h);
        let fg = Foreground {
            id: Cell::new(71),
            calls: Cell::new(0),
        };
        h.tab.probe_foreground(0, true, &fg);
        assert_eq!(fg.calls.get(), 0);
        h.tab.probe_foreground(0, false, &fg);
        assert_eq!(fg.calls.get(), u32::from(kind == Kind::Linux));
        feed(&mut h, b"\x1b]20463;xiu-keyboard;1;scan\x1b\\");
        assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 scan "));
        h.tab.probe_foreground(2, true, &fg);
        let count = fg.calls.get();
        h.tab.probe_foreground(501, false, &fg);
        assert_eq!(fg.calls.get(), count + u32::from(kind == Kind::Linux));
        assert_eq!(
            h.tab.state.with(|s| s.term.keyboard_activity(501)),
            Activity::Scan
        );
        fg.id.set(88);
        h.tab.probe_foreground(502, true, &fg);
        assert_eq!(h.tab.io.generation, 2);
        feed(
            &mut h,
            b"\x1b]20463;xiu-keyboard;1;keep\x1b\\\x1b]20463;xiu-keyboard;1;renew\x1b\\",
        );
        assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 done "));
        assert_eq!(
            h.tab.state.with(|s| s.term.keyboard_activity(503)),
            Activity::Idle
        );
    }
}

#[test]
fn idle_closes_at_once_and_busy_unknown_or_opaque_require_a_timely_second_request() {
    let shell = Proc {
        pid: 71,
        name: "sh".into(),
    };
    let vim = Proc {
        pid: 72,
        name: "vim".into(),
    };
    for (processes, profile, name) in [
        (Some(vec![shell.clone(), vim]), "sh", "vim"),
        (None, "sh", "could not be read"),
        (Some(vec![shell.clone()]), "ssh", "ssh"),
    ] {
        let mut h = Harness::new(Kind::Linux);
        h.tab.profile = profile.into();
        *h.running.lock().unwrap() = processes;
        let CloseAction::Notice(words) = h.tab.request_close(5, CloseTarget::Window) else {
            panic!("must ask")
        };
        assert!(words.contains(name));
        assert!(h.tab.awaiting_close(10_005));
        assert!(!h.tab.awaiting_close(10_006));
        assert!(matches!(
            h.tab.request_close(10_006, CloseTarget::Window),
            CloseAction::Notice(_)
        ));
        assert_eq!(h.tab.life.phase(), Phase::Running);
        assert_eq!(
            h.tab.request_close(10_007, CloseTarget::Window),
            CloseAction::Wait
        );
        assert_eq!(h.tab.life.phase(), Phase::Closing);
        assert_eq!(h.tab.io_deadline(), Some(15_007));
        assert_eq!(h.tab.finish_close(15_007, false), Some(CloseTarget::Window));
    }
    let mut h = Harness::new(Kind::Linux);
    *h.running.lock().unwrap() = Some(vec![shell]);
    feed(&mut h, b"ready");
    assert_eq!(h.tab.request_close(5, CloseTarget::Tab), CloseAction::Wait);
    assert_eq!(h.tab.life.phase(), Phase::Closing);
    loop {
        assert!(matches!(recv(&h.wakes), UserEvent::PtyOutput { tab: 1 }));
        if h.tab.take_wake(6).close_ack {
            break;
        }
    }
    assert_eq!(h.tab.finish_close(6, true), Some(CloseTarget::Tab));
    assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);

    // The pty has received its graceful close, but the writer has not yet
    // returned from its active write: Closed cannot acknowledge this request.
    let (mut h, writes, release) = gated();
    *h.running.lock().unwrap() = Some(Vec::new());
    h.tab.ime_commit("gate");
    assert_eq!(recv(&writes), b"gate");
    assert_eq!(
        h.tab.request_close(50, CloseTarget::Window),
        CloseAction::Wait
    );
    recv(&h.closed);
    assert_eq!(h.tab.finish_close(5049, false), None);
    assert_eq!(h.tab.finish_close(5050, false), Some(CloseTarget::Window));
    assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
    release.send(()).unwrap();
}
