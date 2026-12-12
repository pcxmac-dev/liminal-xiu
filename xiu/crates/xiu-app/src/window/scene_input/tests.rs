use super::*;
use crate::tab::tests::Harness;
use crate::window::tests::{recv, stroke, ui};
use winit::event::DeviceId;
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
    x.scene_frame_done(FrameOutcome::Presented);
    x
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
    x.widget_pointer
        .event(&mut x.surfaces, x.pointer.layout(), &event);
    x.scene_pointer(&event, Some(frame), 0);
    pointer(&mut x.pointer, &event, 0.);
}

#[test]
fn keyboard_choices_stay_under_flat_hits_and_dismissing_restores_a_settled_turn() {
    let mut x = window(Harness::new(Kind::Linux).tab);
    x.switch_surface();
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
    x.scene_frame_done(FrameOutcome::Presented);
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
    x.scene_frame_done(FrameOutcome::Presented);
    x.keyboard.dismiss();
    x.sync_surfaces();
    assert_eq!(x.scene_pose(), saved);
    x.scene_frame_done(FrameOutcome::Missed(Retry::Now));
    assert!(x.motion.refresh);
    x.scene_frame_done(FrameOutcome::Presented);
    assert!(!x.motion.refresh);
}

#[test]
fn held_or_missed_tab_cannot_report_a_root_or_hidden_grid_but_still_scrolls() {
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
        x.scene_frame_done(FrameOutcome::Presented);
        if hidden {
            x.shell.as_mut().unwrap().set_overlay(true);
        } else {
            x.switch_surface();
        }
        tab.with(|s| s.term.advance(b"\x1b[?1002h\x1b[?1006h"));
        send(&mut x, flat, button(ElementState::Pressed));
        send(&mut x, flat, button(ElementState::Released));
        x.scene_frame_done(FrameOutcome::Missed(Retry::Now));
        x.tab_wheel_at(wheel, Some(flat), 1);
        assert_eq!(x.scene, Scene::default());
        tab.with(|s| {
            s.term.advance(b"\x1b[?1002l");
            s.term.advance(&b"history\r\n".repeat(30));
        });
        x.set_modifiers(ModifiersState::empty());
        x.tab_wheel_at(wheel, Some(flat), 2);
        assert!(tab.with(|s| s.scroll.anchor.is_some()));
        tab.with(|s| s.term.advance(b"\x1b[?1002h"));
        x.scene_frame_done(FrameOutcome::Presented);
        x.scene_frame_done(FrameOutcome::Missed(Retry::Now));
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
