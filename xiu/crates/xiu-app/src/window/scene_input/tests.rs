use super::*;
use crate::tab::tests::Harness;
use crate::window::tests::{recv, stroke, ui};
use winit::event::{DeviceId, MouseButton};
use xiu_core::frame::Retry;
use xiu_core::grid::{CellSize, Margins};
use xiu_pty::lifecycle::Kind;

const SIZE: (u32, u32) = (800, 512);
const CTRL: ModifiersState = ModifiersState::CONTROL;

fn frame(pose: Pose) -> (Camera, Grid) {
    let grid = Grid {
        margins: Margins::even(8),
        cell: CellSize {
            width: 10,
            height: 20,
        },
        rows: 24,
        cols: 78,
    };
    (Camera::new(SIZE, pose).unwrap(), grid)
}

fn window(tab: Tab) -> Xiu<()> {
    let mut x = ui(tab);
    x.pointer.set_size(SIZE);
    x.set_modifiers(CTRL);
    finish(&mut x, FrameOutcome::Presented);
    x
}

fn finish(x: &mut Xiu<()>, outcome: FrameOutcome) {
    let view = x
        .surfaces
        .tab
        .as_ref()
        .filter(|_| x.tab_visible())
        .map(|tab| {
            tab.state.with(|s| {
                PresentedTab::new(
                    tab.id,
                    &s.term,
                    &TermExtras {
                        scroll_top: s.scroll.anchor,
                        history_epoch: s.history_epoch,
                        ..Default::default()
                    },
                )
            })
        });
    x.scene_frame_done(outcome, view);
}

fn moved(point: Point) -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(point.0, point.1),
    }
}

fn button(state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    }
}

fn send(x: &mut Xiu<()>, frame: (Camera, Grid), event: WindowEvent) {
    send_at(x, frame, event, 0);
}

fn send_at(x: &mut Xiu<()>, frame: (Camera, Grid), event: WindowEvent, now: u64) {
    x.widget_pointer
        .event(&mut x.surfaces, x.pointer.layout(), &event);
    pointer(&mut x.pointer, &event, now as f64);
    x.scene_pointer(&event, Some(frame), now);
}

#[test]
fn keyboard_choices_stay_under_flat_hits_and_dismissing_restores_a_settled_turn() {
    let mut x = window(Harness::new(Kind::Linux).tab);
    x.switch_surface();
    finish(&mut x, FrameOutcome::Presented);
    let flat = frame(Pose::FLAT);
    send(&mut x, flat, moved((300., 150.)));
    send(&mut x, flat, button(ElementState::Pressed));
    send(&mut x, flat, moved((510., 250.)));
    let wheel = MouseScrollDelta::LineDelta(0., -1.);
    assert!(x.scene_wheel(wheel, 20, false, 0));
    let saved = x.scene_pose();
    assert_ne!(saved, Pose::FLAT);
    x.keyboard.menu();
    x.sync_surfaces();
    assert!(x.motion.drag.is_none() && x.motion.wheel_idle.is_none());
    assert_eq!(x.scene_pose(), Pose::FLAT);
    let view = x.keyboard.view(x.shell.as_ref().unwrap(), 1);
    assert!(view.rows[1].text.contains("[Keyboard]"));
    finish(&mut x, FrameOutcome::Presented);
    let grid = flat.1;
    for event in [
        moved((43., 38.)),
        button(ElementState::Pressed),
        button(ElementState::Released),
    ] {
        x.keyboard.pointer(1, &event, grid.cell, grid.margins);
        send(&mut x, flat, event);
    }
    assert!(x.keyboard.page.scanning());
    assert_eq!(x.scene_pose(), Pose::FLAT);
    assert!(!x.scene_wheel(wheel, 20, false, 2));
    finish(&mut x, FrameOutcome::Presented);
    x.keyboard.dismiss();
    x.sync_surfaces();
    assert_eq!(x.scene_pose(), saved);
    finish(&mut x, FrameOutcome::Missed(Retry::Now));
    assert!(x.motion.refresh);
    finish(&mut x, FrameOutcome::Presented);
    assert!(!x.motion.refresh);
}

#[test]
fn held_or_missed_tab_cannot_report_a_root_or_hidden_grid_or_scroll_an_unseen_tab() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    let flat = frame(Pose::FLAT);
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    let wheel = MouseScrollDelta::LineDelta(0., 1.);
    send(&mut x, flat, moved((163., 118.)));
    for hidden in [false, true] {
        if hidden {
            x.shell.as_mut().unwrap().set_overlay(false);
        } else {
            x.switch_surface();
        }
        finish(&mut x, FrameOutcome::Presented);
        if hidden {
            x.shell.as_mut().unwrap().set_overlay(true);
        } else {
            x.switch_surface();
        }
        tab.with(|s| s.term.advance(b"\x1b[?1002h\x1b[?1006h"));
        send(&mut x, flat, button(ElementState::Pressed));
        send(&mut x, flat, button(ElementState::Released));
        finish(&mut x, FrameOutcome::Missed(Retry::Now));
        x.tab_wheel_at(wheel, Some(flat), 1);
        assert_eq!(x.scene, Scene::default());
        tab.with(|s| {
            s.term.advance(b"\x1b[?1002l");
            s.term.advance(&b"history\r\n".repeat(30));
        });
        x.set_modifiers(ModifiersState::empty());
        x.tab_wheel_at(wheel, Some(flat), 2);
        assert!(tab.with(|s| s.scroll.anchor.is_none()));
        tab.with(|s| s.term.advance(b"\x1b[?1002h"));
        finish(&mut x, FrameOutcome::Presented);
        finish(&mut x, FrameOutcome::Missed(Retry::Now));
        x.set_modifiers(CTRL);
        x.tab_wheel_at(wheel, Some(flat), 3);
        x.surfaces.tab.as_mut().unwrap().ime_commit("fence");
        assert_eq!(recv(&h.writes), b"\x1b[<80;16;6M");
        assert_eq!(recv(&h.writes), b"fence");
    }
}

#[test]
fn only_visible_content_turns_and_drag_release_refreshes_without_resizing() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    let flat = frame(Pose::FLAT);
    for point in [(14., 14.), (500., 14.), (2., 90.), (-1., 120.)] {
        send(&mut x, flat, moved(point));
        send(&mut x, flat, button(ElementState::Pressed));
        send(&mut x, flat, moved((450., 200.)));
        send(&mut x, flat, button(ElementState::Released));
        assert_eq!(x.scene, Scene::default());
    }
    x.pointer.set_scale(2.);
    send(&mut x, flat, button(ElementState::Pressed));
    send(&mut x, flat, moved((530., 160.)));
    let mut expected = Scene::default();
    expected.input(Input::LeftDown((450., 200.)), Chord::Ctrl, false);
    expected.input(Input::Move((530., 160.)), Chord::Ctrl, false);
    assert_eq!(x.scene, expected);
    assert!(!x.motion.refresh);
    send(&mut x, flat, button(ElementState::Released));
    send(&mut x, flat, moved((600., 220.)));
    assert_eq!(x.scene.pose(), expected.pose());
    assert!(x.motion.refresh);
    let tab = x.surfaces.tab.as_mut().unwrap();
    tab.poll_io(1000, false);
    assert_eq!(tab.state.with(|s| s.history_epoch), 0);
    assert!(h.sizes.try_recv().is_err());
}

#[test]
fn fractional_scene_wheel_neither_drains_program_notches_nor_refreshes_before_idle() {
    let mut x = window(Harness::new(Kind::Linux).tab);
    let flat = frame(Pose::FLAT);
    send(&mut x, flat, moved((400., 200.)));
    let pixel = |y| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., y));
    assert_eq!(x.wheel.rows(pixel(10.), 20), 0);
    x.tab_wheel_at(pixel(-10.), Some(flat), 0);
    assert_eq!(x.scene.pose().distance(), 1.0625);
    x.tab_wheel_at(MouseScrollDelta::LineDelta(9., -1.25), Some(flat), 90);
    assert_eq!(x.scene.pose().distance(), 1.21875);
    assert_eq!(x.wheel.rows(pixel(10.), 20), 1);
    assert!(!x.motion.tick(WHEEL_IDLE_MS));
    assert!(!x.motion.refresh);
    assert!(x.motion.tick(90 + WHEEL_IDLE_MS));
    assert!(x.motion.refresh && x.motion.wheel_idle.is_none());
    x.switch_surface();
    for _ in 0..2 {
        assert!(x.scene_wheel(MouseScrollDelta::LineDelta(0., 100.), 20, false, 300));
        assert_eq!(x.scene.pose().distance(), xiu_core::scene::NEAREST);
    }
}

#[test]
fn reporting_ctrl_drag_and_wheel_use_the_presented_cell_and_keep_ctrl() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    x.surfaces.tab.as_ref().unwrap().state.with(|s| {
        s.term.advance(b"\x1b[?1002h\x1b[?1006h");
    });
    // This turned frame remains visible while a reset awaits presentation.
    let mut displayed = Scene::default();
    for event in [
        Input::LeftDown((300., 200.)),
        Input::Move((450., 260.)),
        Input::Wheel(-3.),
    ] {
        displayed.input(event, Chord::Ctrl, false);
    }
    let shown = frame(displayed.pose());
    let project = |x, y| shown.0.project((x / 800., y / 512.)).unwrap();
    send(&mut x, shown, moved(project(163., 118.)));
    send(&mut x, shown, button(ElementState::Pressed));
    send(&mut x, shown, moved(project(233., 218.)));
    x.reset_scene_key();
    send(&mut x, shown, button(ElementState::Released));
    x.tab_wheel_at(MouseScrollDelta::LineDelta(1., -1.), Some(shown), 1);
    for expected in [
        "\x1b[<16;16;6M",
        "\x1b[<48;23;11M",
        "\x1b[<16;23;11m",
        "\x1b[<81;23;11M",
        "\x1b[<83;23;11M",
    ] {
        assert_eq!(recv(&h.writes), expected.as_bytes());
    }
    assert_eq!(x.scene, Scene::default());
}

#[test]
fn reporting_misses_and_unsupported_x10_wheels_never_fall_back_to_the_scene() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    tab.with(|s| s.term.advance(b"\x1b[?1002h\x1b[?1006h"));
    let mut far = Scene::default();
    far.input(Input::Wheel(-8.), Chord::Ctrl, false);
    let shown = frame(far.pose());
    send(&mut x, shown, moved((100., 100.)));
    send(&mut x, shown, button(ElementState::Pressed));
    send(&mut x, shown, moved((120., 130.)));
    send(&mut x, shown, button(ElementState::Released));
    let wheel = MouseScrollDelta::LineDelta(0., -1.);
    x.tab_wheel_at(wheel, Some(shown), 0);
    tab.with(|s| s.term.advance(b"\x1b[?9h"));
    send(&mut x, shown, moved((400., 256.)));
    x.tab_wheel_at(wheel, Some(shown), 1);
    x.surfaces.tab.as_mut().unwrap().ime_commit("fence");
    assert_eq!(recv(&h.writes), b"fence");
    assert_eq!(x.scene, Scene::default());
}

#[test]
fn changing_mouse_owner_or_losing_capture_does_not_resume_a_stale_turn() {
    let mut x = window(Harness::new(Kind::Linux).tab);
    let flat = frame(Pose::FLAT);
    for edge in ["report", "ctrl", "focus", "leave", "tab", "menu"] {
        send(&mut x, flat, moved((300., 180.)));
        send(&mut x, flat, button(ElementState::Pressed));
        assert!(x.motion.drag.is_some());
        match edge {
            "report" => {
                let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
                tab.with(|s| s.term.advance(b"\x1b[?1002h"));
                send(&mut x, flat, moved((500., 300.)));
                tab.with(|s| s.term.advance(b"\x1b[?1002l"));
            }
            "ctrl" => x.set_modifiers(ModifiersState::empty()),
            "focus" => {
                x.focus_lost();
                x.focused = true;
            }
            "leave" => send(
                &mut x,
                flat,
                WindowEvent::CursorLeft {
                    device_id: DeviceId::dummy(),
                },
            ),
            "tab" => {
                x.switch_surface();
                x.switch_surface();
            }
            _ => {
                x.open_menu();
                x.answer_widget(1, MenuOutcome::Back);
            }
        }
        x.set_modifiers(CTRL);
        send(&mut x, flat, moved((510., 300.)));
        assert_eq!(x.scene, Scene::default(), "{edge}");
        assert!(x.motion.drag.is_none(), "{edge}");
    }
}

#[test]
fn keyboard_reset_clears_pending_motion_and_keeps_release_out_of_the_program() {
    let mut x = window(Harness::new(Kind::Linux).tab);
    let flat = frame(Pose::FLAT);
    send(&mut x, flat, moved((300., 180.)));
    send(&mut x, flat, button(ElementState::Pressed));
    x.tab_wheel_at(MouseScrollDelta::LineDelta(0., -1.), Some(flat), 1);
    let mut key = stroke("Digit0", ")");
    key.mods = CTRL | ModifiersState::SHIFT;
    assert_eq!(x.route_stroke(&key, false, false), TabKey::ResetScene);
    x.reset_scene_key();
    assert_eq!(x.scene, Scene::default());
    assert!(x.motion.refresh && x.motion.drag.is_none() && x.motion.wheel_idle.is_none());
    key.pressed = false;
    key.mods = ModifiersState::empty();
    assert_eq!(x.route_stroke(&key, false, false), TabKey::Consumed);
    x.open_menu();
    key.pressed = true;
    key.mods = CTRL | ModifiersState::SHIFT;
    assert_eq!(x.route_stroke(&key, false, false), TabKey::Widget);
}

fn named_button(button: MouseButton, state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button,
        state,
    }
}

fn click(x: &mut Xiu<()>, shown: (Camera, Grid), point: Point, now: u64) {
    send_at(x, shown, moved(point), now);
    send_at(x, shown, button(ElementState::Pressed), now);
    send_at(x, shown, button(ElementState::Released), now + 1);
}

fn turned() -> (Camera, Grid) {
    let mut scene = Scene::default();
    for event in [
        Input::LeftDown((300., 200.)),
        Input::Move((450., 260.)),
        Input::Wheel(-4.),
    ] {
        scene.input(event, Chord::Ctrl, false);
    }
    frame(scene.pose())
}

fn cell(shown: (Camera, Grid), row: usize, col: usize) -> Point {
    let (camera, grid) = shown;
    let (x, y) = cell_origin(row, col, grid.cell, grid.margins);
    camera
        .project(((f64::from(x) + 5.) / 800., (f64::from(y) + 10.) / 512.))
        .unwrap()
}

#[test]
fn character_word_and_logical_line_use_the_displayed_history_and_os_click_limits() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    x.pointer = Pointer::new(
        Layout::new(Host::Native),
        controls::DoubleClick::from_os(150, 4, 4),
    );
    x.pointer.set_size(SIZE);
    x.set_modifiers(ModifiersState::empty());
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    let mut shown = turned();
    shown.1.cols = 8;
    shown.1.rows = 3;
    tab.with(|s| {
        s.term = xiu_term::Term::new(xiu_term::Config {
            cols: 8,
            rows: 3,
            ..Default::default()
        });
        s.term
            .advance("\x1b[?2027hskip\r\nab c👩‍💻def ghi\r\nmore\r\nlast".as_bytes());
        s.scroll.anchor = Some(1);
    });
    finish(&mut x, FrameOutcome::Presented);
    let start = cell(shown, 0, 5); // continuation of the ZWJ cluster
    let end = cell(shown, 1, 0);
    let text = || tab.with(|s| s.term.selection_text());
    // Another read and a scroll to the bottom have not yet reached the screen.
    tab.with(|s| {
        s.scroll.anchor = None;
        s.term.advance(b"\r\nnext");
    });
    finish(&mut x, FrameOutcome::Missed(Retry::Now));
    send(&mut x, shown, moved(start));
    send(&mut x, shown, button(ElementState::Pressed));
    send(&mut x, shown, moved(end));
    send(&mut x, shown, button(ElementState::Released));
    assert_eq!(text().as_deref(), Some("👩‍💻def"));
    click(&mut x, shown, start, 1);
    assert_eq!(text(), None, "an ordinary click clears the drag");
    click(&mut x, shown, start, 152);
    assert_eq!(text(), None, "outside the native interval");
    click(&mut x, shown, start, 302);
    assert_eq!(text().as_deref(), Some("c👩‍💻def"));
    click(&mut x, shown, start, 420);
    assert_eq!(text().as_deref(), Some("ab c👩‍💻def ghi"));
    click(&mut x, shown, start, 450);
    assert_eq!(text(), None);
    tab.with(|s| s.history_epoch += 1);
    click(&mut x, shown, start, 460);
    assert_eq!(text(), None, "do not resolve a reused absolute row");
}

#[test]
fn shift_takes_the_mouse_for_a_block_extension_and_local_wheel() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    let shown = frame(Pose::FLAT);
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    tab.with(|s| {
        s.term.advance(&b"b\r\n".repeat(28));
        s.term
            .advance(b"\x1b[3;1Habcde\x1b[4;1Hfghij\x1b[5;1Hklmno\x1b[?1003;1006h");
    });
    finish(&mut x, FrameOutcome::Presented);
    x.set_modifiers(ModifiersState::ALT | ModifiersState::SHIFT);
    send(&mut x, shown, moved(cell(shown, 2, 1)));
    send(&mut x, shown, button(ElementState::Pressed));
    x.set_modifiers(ModifiersState::empty()); // the drag still owns its release
    send(&mut x, shown, moved(cell(shown, 3, 3)));
    send(&mut x, shown, button(ElementState::Released));
    assert_eq!(
        tab.with(|s| s.term.selection_text()).as_deref(),
        Some("bcd\nghi")
    );
    x.set_modifiers(ModifiersState::SHIFT);
    click(&mut x, shown, cell(shown, 4, 2), 300);
    assert_eq!(
        tab.with(|s| s.term.selection_text()).as_deref(),
        Some("bc\ngh\nlm")
    );
    let wheel = MouseScrollDelta::LineDelta(0., 1.);
    x.tab_wheel_at(wheel, Some(shown), 400);
    assert!(tab.with(|s| s.scroll.anchor.is_some()));
    tab.with(|s| s.term.advance(b"\x1b[?1049h"));
    x.tab_wheel_at(wheel, Some(shown), 500);
    x.surfaces.tab.as_mut().unwrap().ime_commit("fence");
    assert_eq!(recv(&h.writes), b"fence");
}

#[test]
fn x10_then_normal_then_button_then_any_motion_reach_only_the_requested_reports() {
    use ElementState::*;
    use MouseButton::*;
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    x.set_modifiers(ModifiersState::empty());
    let shown = turned();
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    tab.with(|s| s.term.advance(b"\x1b[?9h"));
    send(&mut x, shown, moved(cell(shown, 5, 15)));
    send(&mut x, shown, named_button(Right, Pressed));
    send(&mut x, shown, moved(cell(shown, 7, 20)));
    send(&mut x, shown, named_button(Right, Released));
    tab.with(|s| s.term.advance(b"\x1b[?1000h"));
    x.set_modifiers(ModifiersState::ALT);
    send(&mut x, shown, named_button(Middle, Pressed));
    send(&mut x, shown, moved(cell(shown, 6, 21)));
    send(&mut x, shown, named_button(Middle, Released));
    tab.with(|s| s.term.advance(b"\x1b[?1002;1006h"));
    x.set_modifiers(ModifiersState::empty());
    send(&mut x, shown, moved(cell(shown, 2, 2)));
    send(&mut x, shown, named_button(Left, Pressed));
    send(&mut x, shown, named_button(Right, Pressed));
    send(&mut x, shown, moved(cell(shown, 9, 10)));
    send(&mut x, shown, named_button(Right, Released));
    send(&mut x, shown, moved(cell(shown, 9, 11)));
    send(&mut x, shown, named_button(Left, Released));
    tab.with(|s| s.term.advance(b"\x1b[?1003h"));
    let p = cell(shown, 10, 26);
    send(&mut x, shown, moved(p));
    send(&mut x, shown, moved((p.0 + 0.1, p.1)));
    send(&mut x, shown, named_button(Back, Pressed));
    send(&mut x, shown, named_button(Back, Released));
    x.surfaces.tab.as_mut().unwrap().ime_commit("fence");
    for expected in [
        b"\x1b[M\"0&".as_slice(),
        b"\x1b[M)5(",
        b"\x1b[M+6'",
        b"\x1b[<0;3;3M",
        b"\x1b[<2;3;3M",
        b"\x1b[<34;11;10M",
        b"\x1b[<2;11;10m",
        b"\x1b[<32;12;10M",
        b"\x1b[<0;12;10m",
        b"\x1b[<35;27;11M",
        b"fence",
    ] {
        assert_eq!(recv(&h.writes), expected);
    }
    assert!(tab.with(|s| s.term.selection().is_none()));
}

#[test]
fn sgr_pixels_use_the_original_text_area_on_press_motion_release_and_both_wheels() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    x.set_modifiers(ModifiersState::empty());
    let shown = turned();
    let modes = InputModes {
        mouse: MouseMode::Button,
        pixel_mouse: true,
        ..Default::default()
    };
    let project = |x: f64| shown.0.project((x / 800., 320.5 / 512.)).unwrap();
    for (pos, event) in [
        (469.5, button(ElementState::Pressed)),
        (470.5, moved(project(470.5))),
        (471.5, button(ElementState::Released)),
    ] {
        x.widget_pointer.point = Some(project(pos));
        x.route_pointer(&event, Some(shown), 0, modes);
    }
    x.route_wheel(MouseScrollDelta::LineDelta(-1., 1.), Some(shown), 1, modes);
    for expected in [0, 32, 0, 64, 66]
        .into_iter()
        .zip([462, 463, 464, 464, 464])
        .zip(['M', 'M', 'm', 'M', 'M'])
    {
        let ((code, x), end) = expected;
        assert_eq!(
            recv(&h.writes),
            format!("\x1b[<{code};{x};313{end}").as_bytes()
        );
    }
}

#[test]
fn link_text_program_and_chrome_hover_follow_the_turned_history() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    x.set_modifiers(ModifiersState::empty());
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    let shown = turned();
    tab.with(|s| {
        s.term
            .advance("a\x1b]8;;https://example.org\x07界\x1b]8;;\x07z".as_bytes());
        s.term.advance(&b"\r\n".repeat(s.term.rows()));
        s.scroll.anchor = Some(0);
    });
    finish(&mut x, FrameOutcome::Presented);
    let icon = |x: &mut Xiu<()>, point: Point| {
        send(x, shown, moved(point));
        x.pointer_icon(Some(shown))
    };
    assert_eq!(icon(&mut x, cell(shown, 0, 3)), CursorIcon::Text);
    let link = cell(shown, 0, 2);
    assert_eq!(icon(&mut x, link), CursorIcon::Pointer);
    assert_eq!(icon(&mut x, (14., 14.)), CursorIcon::Default);
    assert_eq!(icon(&mut x, (60., 180.)), CursorIcon::Default);
    tab.with(|s| s.term.advance(b"\x1b[?1000h"));
    assert_eq!(icon(&mut x, link), CursorIcon::Default);
    x.set_modifiers(ModifiersState::SHIFT);
    assert_eq!(x.pointer_icon(Some(shown)), CursorIcon::Pointer);
    x.open_menu();
    assert_eq!(icon(&mut x, link), CursorIcon::Default);
    assert!(h.writes.try_recv().is_err());
}

#[test]
fn misses_never_turn_scroll_or_extend_and_a_chrome_press_cannot_capture() {
    let h = Harness::new(Kind::Linux);
    let mut x = window(h.tab);
    let tab = x.surfaces.tab.as_ref().unwrap().state.clone();
    tab.with(|s| {
        s.term.advance(&b"abcde\r\n".repeat(40));
    });
    finish(&mut x, FrameOutcome::Presented);
    let shown = turned();
    let inside = cell(shown, 3, 2);
    let miss = (65., 170.);
    assert!(shown.0.cell_at(miss, shown.1).is_none());
    let wheel = MouseScrollDelta::LineDelta(0., 1.);
    for mods in [CTRL, ModifiersState::empty()] {
        x.set_modifiers(mods);
        send(&mut x, shown, moved(miss));
        x.tab_wheel_at(wheel, Some(shown), 1);
        send(&mut x, shown, button(ElementState::Pressed));
        send(&mut x, shown, moved(inside));
        send(&mut x, shown, button(ElementState::Released));
        assert_eq!(x.scene, Scene::default());
        assert!(tab.with(|s| s.scroll.anchor.is_none() && s.term.selection().is_none()));
    }
    send(&mut x, shown, button(ElementState::Pressed));
    send(&mut x, shown, moved(cell(shown, 3, 3)));
    send(&mut x, shown, moved(miss));
    send(&mut x, shown, button(ElementState::Released));
    send(&mut x, shown, moved(inside));
    assert_eq!(tab.with(|s| s.term.selection_text()).as_deref(), Some("cd"));
    tab.with(|s| s.term.advance(b"\x1b[?1002;1006h"));
    send(&mut x, shown, moved((14., 14.)));
    send(&mut x, shown, button(ElementState::Pressed));
    send(&mut x, shown, moved(inside));
    send(&mut x, shown, button(ElementState::Released));
    send(&mut x, shown, button(ElementState::Pressed));
    send(&mut x, shown, moved(miss));
    send(&mut x, shown, button(ElementState::Released));
    send(&mut x, shown, moved(inside));
    x.surfaces.tab.as_mut().unwrap().ime_commit("fence");
    assert_eq!(recv(&h.writes), b"\x1b[<0;3;4M");
    assert_eq!(recv(&h.writes), b"fence");
}

#[test]
fn ime_uses_both_columns_of_a_wide_cell_and_only_visible_live_rows() {
    let mut t = xiu_term::Term::new(xiu_term::Config {
        rows: 2,
        cols: 6,
        ..Default::default()
    });
    t.advance("past\r\n界\r\nend\x1b[1;2H".as_bytes());
    let view = PresentedTab::new(
        1,
        &t,
        &TermExtras {
            scroll_top: Some(0),
            ..Default::default()
        },
    );
    let cursor = view.cursor(&t).unwrap();
    assert_eq!((cursor.row, cursor.col, cursor.width), (1, 0, 2));
    t.advance(b"\x1b[2;1H");
    assert!(view.cursor(&t).is_none());
}
