use std::cell::Cell;
use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use super::*;
use crate::tab::tests::Harness;
use xiu_core::menu::{Action, MenuKey, MenuOutcome, key as menu_key};
use xiu_core::wake::UserEvent;
use xiu_pty::Proc;
use xiu_pty::lifecycle::Phase;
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

fn approve_keyboard(h: &mut Harness) {
    assert!(h.tab.poll_io(0, true));
    assert!(h.tab.asking_keyboard());
    assert!(h.writes.try_recv().is_err());
    h.tab.answer_widget(0, Action::AllowKeyboard);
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
fn scene_line_height_reflows_before_the_pty_resize_and_pose_never_resizes_it() {
    use xiu_core::scene::{Camera, Chord, Input, Scene};

    // Match the scene-line-height readback. The text area stays 160 × 84 px.
    let surface = (172, 125);
    let layout = |height| {
        grid_size(
            surface,
            CellSize { width: 10, height },
            xiu_core::grid::margins(1.),
        )
    };
    let mut h = Harness::new(Kind::Linux);
    h.tab.resize(0, layout(14));
    h.tab.poll_io(50, false);
    assert_eq!(
        recv(&h.sizes),
        Size {
            cols: 16,
            rows: 6,
            px_width: 160,
            px_height: 84
        }
    );
    feed(&mut h, b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
    h.tab.resize(60, layout(21));
    let generation = h.tab.state.with(|s| {
        assert_eq!((s.term.cols(), s.term.rows()), (16, 4));
        assert_eq!(s.term.scrollback().len(), 2);
        assert_eq!(s.term.row_cells(0)[0].char(), Some('c'));
        assert_eq!(s.term.row_cells(3)[0].char(), Some('f'));
        s.term.generation()
    });
    h.tab.poll_io(109, false);
    assert!(h.sizes.try_recv().is_err());
    h.tab.poll_io(110, false);
    assert_eq!(
        recv(&h.sizes),
        Size {
            cols: 16,
            rows: 4,
            px_width: 160,
            px_height: 84
        }
    );

    let mut scene = Scene::default();
    assert!(scene.input(Input::Wheel(2.), Chord::Ctrl, false));
    let camera = Camera::new(surface, scene.pose()).unwrap();
    assert_ne!(xiu_render::scene::raster_size(&camera, 2048), Some(surface));
    // Even a layout check after a larger raster still uses the original surface.
    h.tab.resize(120, layout(21));
    assert_eq!(h.tab.io_deadline(), None);
    h.tab.poll_io(170, false);
    assert!(h.sizes.try_recv().is_err());
    assert_eq!(h.tab.state.with(|s| s.term.generation()), generation);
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
fn the_bell_shares_its_rate_limit_between_focused_flash_and_attention() {
    let mut h = Harness::new(Kind::Linux);
    assert!(!h.tab.ring_bell(0, true));
    assert!(h.tab.flashing(0));
    assert_eq!(h.tab.io_deadline(), Some(100));
    assert!(!h.tab.poll_io(99, false));
    assert!(h.tab.poll_io(100, false), "redraw at the end of the flash");
    assert!(!h.tab.poll_io(150, false));
    assert!(!h.tab.flashing(150));
    assert!(!h.tab.ring_bell(150, true));
    assert!(!h.tab.flashing(150));
    assert!(!h.tab.ring_bell(200, true));
    assert!(h.tab.flashing(200));
    assert!(!h.tab.ring_bell(201, false));
    assert!(h.tab.ring_bell(400, false));
    assert!(!h.tab.flashing(400));
    assert!(!h.tab.ring_bell(599, false));
    assert!(h.tab.ring_bell(600, false));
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
    assert!(h.tab.poll_io(155, false));
    assert!(!h.tab.held(156));
    assert!(!h.tab.poll_io(157, false), "one expiry redraw");
    feed(&mut h, b"\x1b[?2026l");
    assert!(!h.tab.held(200));
    feed(&mut h, b"\x1b[?2026h");
    assert!(h.tab.held(201));
    feed(&mut h, b"\x1b[?2026l");
    assert!(h.tab.poll_io(202, false));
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
    approve_keyboard(&mut h);
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 scan "));
    h.tab.program_key(5, &key("KeyA", "a"));
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 event 61 "));
}

#[test]
fn paste_holds_only_the_latest_question_and_sends_exactly_the_approved_bytes() {
    let mut h = Harness::new(Kind::Linux);
    h.tab.paste(1, "private\ncommand");
    let menu = h.tab.widget.as_ref().unwrap();
    assert_eq!(menu.items[menu.focus].action, Action::Cancel);
    assert_eq!(menu.title_lines, ["Paste 2 lines?", "private"]);
    h.tab.paste(2, "other\r\nline\nmore\x03");
    assert_eq!(
        h.tab.widget.as_ref().unwrap().title_lines,
        ["Paste 3 lines?", "other"]
    );
    assert!(h.writes.try_recv().is_err());
    h.tab.answer_widget(3, Action::Paste);
    assert_eq!(recv(&h.writes), b"other\rline\rmore");
    assert!(h.tab.widget.is_none());
    h.tab.paste(4, &"p".repeat(PASTE_MAX + 1));
    let menu = h.tab.widget.as_ref().unwrap();
    assert!(menu.title_lines[0].contains("1048577") && menu.title_lines[0].contains("1 MiB"));
    assert_eq!(menu.items.len(), 1);
    h.tab.answer_widget(5, Action::Ok);
    assert!(h.writes.try_recv().is_err());
    feed(&mut h, b"\x1b[?2004h");
    h.tab.paste(6, "a\nb\x03");
    assert!(h.tab.widget.is_none());
    assert_eq!(recv(&h.writes), b"\x1b[200~a\nb\x1b[201~");
}

#[test]
fn escape_cancel_interrupt_and_exit_each_discard_the_held_paste() {
    let mut h = Harness::new(Kind::Linux);
    h.tab.paste(1, "a\nb");
    let menu = h.tab.widget.as_mut().unwrap();
    menu_key(menu, MenuKey::Up);
    let MenuOutcome::Activate(cancel) = menu_key(menu, MenuKey::Escape) else {
        panic!("escape")
    };
    h.tab.answer_widget(2, cancel);
    assert!(h.tab.widget.is_none() && h.tab.io.held_paste.is_none());
    h.tab.paste(3, "a\nb");
    h.tab.answer_widget(4, Action::Cancel);
    assert!(h.tab.widget.is_none() && h.tab.io.held_paste.is_none());
    assert!(h.writes.try_recv().is_err());
    h.tab.paste(5, "a\nb");
    h.tab.interrupt(6);
    assert_eq!(recv(&h.writes), [3]);
    assert!(h.tab.widget.is_none() && h.tab.io.held_paste.is_none());
    assert_eq!(h.tab.status(), Some("paste stopped: 3 bytes not sent"));
    assert!(!h.tab.poll_io(5005, false));
    assert!(h.tab.poll_io(5006, false));
    assert_eq!(h.tab.status(), None);
    h.tab.paste(5007, "a\nb");
    h.exit.send(xiu_pty::Ended::Exit(0)).unwrap();
    recv(&h.wakes);
    h.tab.take_wake(5008);
    assert!(h.tab.widget.is_none() && h.tab.io.held_paste.is_none());
    h.tab.answer_widget(5009, Action::Paste);
    assert!(h.writes.try_recv().is_err());
}

#[test]
fn keyboard_approval_cannot_replace_a_paste_or_outlive_its_tab_request() {
    let mut h = Harness::new(Kind::Linux);
    let set = b"\x1b]20463;xiu-keyboard;1;set;german\x07";
    h.tab.paste(0, "one\ntwo");
    let paste = h.tab.widget.clone();
    feed(&mut h, set);
    h.tab.poll_io(1, true);
    assert_eq!(h.tab.widget, paste);
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 error "));
    h.tab.answer_widget(2, Action::Cancel);
    feed(&mut h, set);
    h.tab.poll_io(3, true);
    assert!(h.tab.asking_keyboard());
    h.tab.paste(4, "private");
    assert!(h.tab.asking_keyboard());
    // A second OSC arrives before the UI has handled its wake.
    feed(&mut h, b"\x1b]20463;xiu-keyboard;1;scan\x07");
    h.tab.answer_widget(5, Action::AllowKeyboard);
    assert_eq!(
        h.tab.state.with(|s| s.term.keyboard_activity(6)),
        Activity::Idle
    );
    assert!(h.writes.try_recv().is_err());
    h.tab.poll_io(7, true);
    assert!(h.tab.asking_keyboard());
    h.tab.state.with(|s| s.term.keyboard_release());
    h.tab.poll_io(8, false);
    assert!(h.tab.widget.is_none());
    feed(&mut h, set);
    approve_keyboard(&mut h);
    assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 ok "));
    assert_eq!(
        h.tab.state.with(|s| s.term.keyboard_saved_layout()),
        xiu_term::layout::Layout::German
    );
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
        approve_keyboard(&mut h);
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
    approve_keyboard(&mut h);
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
    h.tab.paste(0, &full);
    assert!(h.tab.status().is_none());
    let first = recv(&writes);
    assert_eq!(first.len(), WRITE_CHUNK);
    assert!(first.starts_with(PASTE_START));
    h.tab.paste(1, &full);
    assert_eq!(
        h.tab.status(),
        Some("paste waiting for room · Ctrl+C cancels")
    );
    assert!(h.tab.widget.is_none());
    let waiting = h.tab.io.pending_paste.as_ref().unwrap().bytes.as_ptr();
    assert!(!h.tab.poll_io(49, false));
    assert_eq!(h.tab.io.pending_paste.as_ref().unwrap().retry_at, 51);
    assert!(!h.tab.poll_io(51, false));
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
    assert_eq!(
        h.tab.status().unwrap(),
        format!(
            "paste stopped: {} bytes not sent",
            h.tab.io.dropped_paste_bytes
        )
    );
    release.send(()).unwrap();
    assert_eq!(recv(&writes), PASTE_END);
    assert_eq!(recv(&writes), b"\x03");
    h.tab.program_key(53, &key("KeyA", "a"));
    assert_eq!(recv(&writes), b"a");
    assert_eq!(h.tab.status(), None);
}

#[test]
fn waiting_paste_rechecks_bracketed_mode_and_is_admitted_after_room_returns() {
    let (mut h, writes, release) = gated();
    feed(&mut h, b"\x1b[?2004h");
    h.tab.ime_commit("a");
    assert_eq!(recv(&writes), b"a");
    h.tab.ime_commit("b");
    let full = "\n".repeat(PASTE_MAX);
    h.tab.paste(1, &full);
    assert!(h.tab.status().unwrap().starts_with("paste waiting"));
    feed(&mut h, b"\x1b[?2004l");
    assert!(h.tab.poll_io(2, true));
    assert!(
        h.tab
            .widget
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|i| i.action == Action::Paste)
    );
    assert!(h.tab.io.pending_paste.is_none());
    let single = "y".repeat(PASTE_MAX);
    h.tab.paste(3, &single);
    assert!(h.tab.status().unwrap().starts_with("paste waiting"));
    release.send(()).unwrap();
    assert_eq!(recv(&writes), b"b");
    assert!(h.tab.poll_io(53, false));
    assert_eq!(h.tab.status(), None);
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
    h.tab.paste(1, &full);
    assert_eq!(h.tab.status(), None);
    h.tab.program_key(2, &key("KeyA", "a"));
    assert_eq!(h.tab.io.dropped_keys, 1);
    assert!(h.tab.flashing(2));
    h.tab.program_key(3, &key("KeyA", "a"));
    assert_eq!(h.tab.io.bell.until, Some(102));
    h.tab.paste(3, "old");
    assert!(h.tab.status().unwrap().starts_with("paste waiting"));
    h.tab.paste(4, "new");
    assert!(h.tab.status().unwrap().starts_with("paste waiting"));
    assert_eq!(h.tab.io.dropped_paste_bytes, 3);
    assert_eq!(h.tab.io.pending_paste.as_ref().unwrap().bytes, b"new");
    release.send(()).unwrap();
    let mut bytes = 0;
    while bytes < PASTE_MAX {
        bytes += recv(&writes).len();
    }
    assert!(h.tab.poll_io(54, false));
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
        approve_keyboard(&mut h);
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
fn idle_closes_at_once_and_busy_unknown_or_opaque_wait_for_an_answer() {
    let shell = Proc {
        pid: 71,
        name: "sh".into(),
    };
    for (processes, profile, expected) in [
        (
            Some(vec![
                shell.clone(),
                Proc {
                    pid: 72,
                    name: "vim".into(),
                },
            ]),
            "sh",
            "vim",
        ),
        (None, "sh", "could not be read"),
        (Some(vec![shell.clone()]), "ssh", "ssh"),
    ] {
        let mut h = Harness::new(Kind::Linux);
        h.tab.profile = profile.into();
        *h.running.lock().unwrap() = processes;
        assert_eq!(h.tab.request_close(5, CloseTarget::Tab), CloseAction::Wait);
        let menu = h.tab.widget.clone().unwrap();
        assert!(menu.title_lines[0].contains(expected));
        assert_eq!(
            menu.items.iter().map(|i| i.action).collect::<Vec<_>>(),
            [Action::InterruptAndClose, Action::CloseNow, Action::Cancel]
        );
        assert_eq!(menu.items[menu.default].action, Action::InterruptAndClose);
        assert_eq!(
            h.tab.request_close(6, CloseTarget::Window),
            CloseAction::Wait
        );
        assert_eq!(h.tab.close_target(), Some(CloseTarget::Window));
        let window = h.tab.widget.as_ref().unwrap();
        assert_eq!(window.title_lines[0], "Tab 1");
        assert!(window.title_lines[1].contains(expected));
        assert!(
            window
                .items
                .iter()
                .all(|i| i.scope == xiu_core::menu::Scope::Window)
        );
        h.tab.widget.as_mut().unwrap().focus = 2;
        h.tab.request_close(7, CloseTarget::Tab);
        h.tab.request_close(10007, CloseTarget::Window);
        assert_eq!(
            h.tab.widget.as_ref().unwrap().focus,
            2,
            "repeat focuses existing question"
        );
        h.tab.answer_widget(10008, Action::EndForcibly);
        assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(h.tab.life.phase(), Phase::Running);
        h.tab.answer_widget(10009, Action::Cancel);
        assert!(h.tab.widget.is_none() && !h.tab.awaiting_close());
        assert!(h.closed.try_recv().is_err() && h.writes.try_recv().is_err());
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

fn busy(h: &Harness) {
    *h.running.lock().unwrap() = Some(vec![Proc {
        pid: 72,
        name: "editor".into(),
    }]);
}

#[test]
fn an_unscheduled_close_leaves_a_retryable_notice_in_the_tabs_chrome() {
    use crate::tab::closing::Hangup;
    use xiu_core::menu::{Identity, Reserved};
    for (from, words) in [
        (Hangup::Requested, "could not begin its close"),
        (Hangup::AfterExit, "could not close"),
    ] {
        let mut h = Harness::new(Kind::Linux);
        busy(&h);
        h.tab.request_close(0, CloseTarget::Window);
        h.tab
            .hangup_result(from, Err(std::io::ErrorKind::WouldBlock.into()));
        assert_eq!(h.tab.close_target(), None);
        let notice = h.tab.widget.as_ref().unwrap();
        assert_eq!(notice.identity, Identity::Reserved(Reserved::Notice));
        assert!(notice.title_lines[0].contains(words));
        assert_eq!(notice.items[0].action, Action::Ok);
        assert_eq!(notice.items[0].scope, xiu_core::menu::Scope::Tab);
        h.tab.answer_widget(1, Action::Ok);
        assert!(h.tab.widget.is_none());
        h.tab.request_close(2, CloseTarget::Tab);
        assert_eq!(
            h.tab.widget.as_ref().unwrap().identity,
            Identity::Reserved(Reserved::End)
        );
    }
}

#[test]
fn window_cancel_restores_the_unanswered_paste_without_sending_it() {
    let mut h = Harness::new(Kind::Linux);
    busy(&h);
    h.tab.paste(0, "first\nsecond");
    h.tab.widget.as_mut().unwrap().focus = 0;
    let before = h.tab.widget.clone();
    h.tab.request_close(1, CloseTarget::Window);
    assert_eq!(h.tab.close_target(), Some(CloseTarget::Window));
    h.tab.answer_widget(2, Action::Paste);
    h.tab.paste(3, "replacement\nignored");
    assert!(h.writes.try_recv().is_err());
    h.tab.answer_widget(4, Action::Cancel);
    assert_eq!(h.tab.widget, before);
    assert!(h.writes.try_recv().is_err());
    h.tab.answer_widget(5, Action::Paste);
    assert_eq!(recv(&h.writes), b"first\rsecond");

    h.tab.paste(6, "another\npaste");
    h.tab.request_close(7, CloseTarget::Window);
    h.tab.answer_widget(8, Action::InterruptAndClose);
    assert!(h.tab.io.held_paste.is_none());
    assert_eq!(recv(&h.writes), [3]);
}

#[test]
fn window_cancel_resumes_a_waiting_paste_after_room_returns() {
    let (mut h, writes, release) = gated();
    busy(&h);
    h.tab.ime_commit("gate");
    recv(&writes);
    h.tab.paste(0, &"a".repeat(PASTE_MAX));
    h.tab.paste(1, "wait");
    assert!(h.tab.io.pending_paste.is_some());
    h.tab.request_close(2, CloseTarget::Window);
    assert_eq!(h.tab.io_deadline(), Some(502));
    release.send(()).unwrap();
    let mut sent = 0;
    while sent < PASTE_MAX {
        sent += recv(&writes).len();
    }
    h.tab.poll_io(52, true);
    assert!(h.tab.io.pending_paste.is_some() && writes.try_recv().is_err());
    h.tab.answer_widget(53, Action::Cancel);
    h.tab.poll_io(53, false);
    assert_eq!(recv(&writes), b"wait");
    assert!(h.tab.io.pending_paste.is_none());
}

#[test]
fn window_cancel_restores_left_behind_but_never_a_stale_paste_or_job() {
    for exited_under_window in [false, true] {
        let mut h = Harness::new(Kind::Conpty);
        busy(&h);
        h.tab.paste(0, "stale\npaste");
        if exited_under_window {
            h.tab.request_close(1, CloseTarget::Window);
        }
        h.exit.send(xiu_pty::Ended::Exit(0)).unwrap();
        recv(&h.wakes);
        let update = h.tab.take_wake(2);
        assert!(!update.close_ack);
        if !exited_under_window {
            h.tab.request_close(3, CloseTarget::Window);
        }
        assert!(
            h.tab
                .widget
                .as_ref()
                .unwrap()
                .items
                .iter()
                .any(|i| i.action == Action::CloseNow)
        );
        h.tab.answer_widget(4, Action::Cancel);
        let menu = h.tab.widget.as_ref().unwrap();
        assert!(menu.title_lines[0].contains("editor"));
        assert_eq!(menu.items[menu.focus].action, Action::KeepTab);
        assert!(h.tab.io.held_paste.is_none());
        h.tab.answer_widget(5, Action::Paste);
        assert!(h.writes.try_recv().is_err());
        h.tab.request_close(6, CloseTarget::Window);
        *h.running.lock().unwrap() = Some(Vec::new());
        assert!(h.tab.poll_left_behind(502));
        h.tab.answer_widget(503, Action::Cancel);
        assert!(h.tab.widget.is_none());
        recv(&h.closed);
    }
}

#[test]
fn cancelling_the_window_question_preserves_an_already_authorized_tab_close() {
    for opaque in [true, false] {
        let (mut h, writes, release) = gated();
        busy(&h);
        if opaque {
            h.tab.profile = "ssh".into();
        }
        h.tab.ime_commit("gate");
        recv(&writes);
        h.tab.request_close(0, CloseTarget::Tab);
        h.tab.answer_widget(1, Action::CloseNow);
        recv(&h.closed);
        assert_eq!(h.tab.finish_close(5001, false), None);
        let previous = h.tab.widget.clone();
        assert_eq!(previous.is_none(), opaque);
        h.tab.request_close(5002, CloseTarget::Window);
        assert_eq!(h.tab.close_target(), Some(CloseTarget::Window));
        assert_eq!(h.tab.status(), Some("closing"));
        h.tab.answer_widget(5003, Action::Cancel);
        assert_eq!(h.tab.close_target(), Some(CloseTarget::Tab));
        assert_eq!(h.tab.status(), Some("closing"));
        assert_eq!(previous, h.tab.widget);
        assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
        release.send(()).unwrap();
        while !h.tab.session.is_closed() {
            recv(&h.wakes);
            h.tab.take_wake(5004);
        }
        assert_eq!(h.tab.finish_close(5005, false), Some(CloseTarget::Tab));
    }
}

#[test]
fn only_a_failed_nonopaque_close_now_answers_end_forcibly() {
    for opaque in [false, true] {
        let (mut h, writes, release) = gated();
        busy(&h);
        if opaque {
            h.tab.profile = "ssh".into();
        }
        h.tab.ime_commit("gate");
        recv(&writes);
        h.tab.request_close(0, CloseTarget::Tab);
        h.tab.answer_widget(1, Action::CloseNow);
        recv(&h.closed); // The input is still open while the write is blocked.
        assert_eq!(h.tab.status(), Some("closing"));
        assert_eq!(h.tab.finish_close(5000, false), None);
        assert!(h.tab.widget.is_none());
        assert_eq!(h.tab.finish_close(5500, false), None);
        assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
        if opaque {
            assert!(h.tab.widget.is_none());
            h.tab.request_close(5501, CloseTarget::Window);
            assert_eq!(h.tab.close_target(), Some(CloseTarget::Window));
            assert!(
                h.tab
                    .widget
                    .as_ref()
                    .unwrap()
                    .items
                    .iter()
                    .all(|i| i.action != Action::EndForcibly)
            );
            h.tab.answer_widget(5502, Action::CloseNow);
            h.tab.answer_widget(5503, Action::EndForcibly);
        } else {
            let menu = h.tab.widget.as_ref().unwrap();
            assert_eq!(
                menu.items.iter().map(|i| i.action).collect::<Vec<_>>(),
                [Action::EndForcibly, Action::Cancel]
            );
            assert_eq!(menu.items[menu.default].action, Action::Cancel);
            h.tab.answer_widget(5501, Action::EndForcibly);
            h.tab.answer_widget(5502, Action::EndForcibly);
        }
        assert_eq!(
            h.forced.load(std::sync::atomic::Ordering::SeqCst),
            usize::from(!opaque)
        );
        assert_eq!(h.tab.finish_close(6000, false), None);
        release.send(()).unwrap();
        while !h.tab.session.is_closed() {
            recv(&h.wakes);
            h.tab.take_wake(6001);
        }
        assert_eq!(
            h.tab.finish_close(6001, false),
            Some(if opaque {
                CloseTarget::Window
            } else {
                CloseTarget::Tab
            })
        );
    }
}

#[test]
fn interrupt_sends_ctrl_c_waits_for_the_job_and_only_reasks_at_ten_seconds() {
    for job_ends in [true, false] {
        let mut h = Harness::new(Kind::Linux);
        busy(&h);
        h.tab.request_close(0, CloseTarget::Tab);
        h.tab.answer_widget(5, Action::InterruptAndClose);
        assert_eq!(recv(&h.writes), [3]);
        assert_eq!(h.tab.status(), Some("closing"));
        assert!(h.closed.try_recv().is_err());
        if job_ends {
            *h.running.lock().unwrap() = Some(Vec::new());
            assert_eq!(h.tab.finish_close(504, false), None);
            assert!(h.closed.try_recv().is_err());
            assert_eq!(h.tab.finish_close(505, false), None);
            recv(&h.closed);
            assert_eq!(h.tab.finish_close(506, true), Some(CloseTarget::Tab));
        } else {
            for at in (505..=9505).step_by(500) {
                assert_eq!(h.tab.finish_close(at, false), None);
                assert!(h.tab.widget.is_none());
            }
            assert_eq!(h.tab.finish_close(10005, false), None);
            let menu = h.tab.widget.as_ref().unwrap();
            assert!(menu.title_lines[0].contains("editor"));
            assert_eq!(menu.items[menu.default].action, Action::InterruptAndClose);
            assert!(h.closed.try_recv().is_err());
            h.tab.answer_widget(10006, Action::Cancel);
            assert!(h.tab.accepts_input() && h.tab.status().is_none());
        }
        assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
}

#[test]
fn osc_prompt_marks_change_only_the_opaque_question_words() {
    let mut h = Harness::new(Kind::Linux);
    h.tab.profile = "ssh".into();
    for mark in [None, Some('A'), Some('B'), Some('C'), Some('D')] {
        if let Some(m) = mark {
            feed(&mut h, format!("\x1b]133;{m}\x07").as_bytes());
        }
        h.tab.request_close(1, CloseTarget::Tab);
        let menu = h.tab.widget.as_ref().unwrap();
        assert_eq!(
            menu.title_lines[0].contains("prompt is showing"),
            matches!(mark, Some('A' | 'B'))
        );
        h.tab.answer_widget(2, Action::Cancel);
        assert!(h.closed.try_recv().is_err());
    }
}

#[test]
fn a_left_behind_close_hangs_up_and_preserves_the_ended_tab() {
    let mut h = Harness::new(Kind::Conpty);
    busy(&h);
    h.exit.send(xiu_pty::Ended::Exit(0)).unwrap();
    recv(&h.wakes);
    let update = h.tab.take_wake(5);
    assert!(update.notices.is_empty() && !update.close_ack);
    let menu = h.tab.widget.as_ref().unwrap();
    assert!(menu.title_lines[0].contains("editor"));
    assert_eq!(menu.items[menu.default].action, Action::KeepTab);
    h.tab.answer_widget(6, Action::CloseThem);
    assert_eq!(h.tab.status(), Some("closing"));
    recv(&h.closed);
    while !h.tab.ended() {
        recv(&h.wakes);
        let update = h.tab.take_wake(7);
        assert_eq!(h.tab.finish_close(7, update.close_ack), None);
    }
    assert!(h.tab.widget.is_none());
    assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
}
