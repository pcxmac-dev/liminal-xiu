//! Native gestures. The pointer model still tracks every press and release for
//! the window controls. Only the visible content can begin a panel gesture.
use super::*;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use xiu_core::controls::Zone;
use xiu_core::scene::{Camera, Chord, Grid, Input, Point, Pose};
use xiu_term::MouseMode;
use xiu_term::input::{InputModes, Mods, MouseAction, MouseButton as Button, MouseInput};

const WHEEL_IDLE_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Turn,
    Program(MouseMode, bool),
}

impl Drag {
    fn owner(modes: InputModes) -> Self {
        if modes.mouse == MouseMode::Off {
            Self::Turn
        } else {
            Self::Program(modes.mouse, modes.sgr_mouse)
        }
    }
}

#[derive(Default)]
pub(super) struct SceneMotion {
    drag: Option<Drag>,
    pub(super) wheel_idle: Option<u64>,
    /// Stays pending across synchronized-output holds and missed frames.
    pub(super) refresh: bool,
}

impl SceneMotion {
    pub(super) fn tick(&mut self, now: u64) -> bool {
        if self.wheel_idle.is_some_and(|at| now >= at) {
            self.wheel_idle = None;
            if self.drag != Some(Drag::Turn) {
                self.refresh = true;
                return true;
            }
        }
        false
    }
}

type Presented = Option<(Camera, Grid)>;

impl<P: Clone + Send + Sync + 'static> Xiu<P> {
    /// KeyboardPage lays out its choices in window cells. Like menus, it
    /// stays under its hit targets even when the console has been turned.
    pub(super) fn scene_pose(&self) -> Pose {
        if self.keyboard.page.active() {
            Pose::FLAT
        } else {
            self.scene.pose()
        }
    }

    pub(super) fn scene_frame_done(&mut self, outcome: FrameOutcome) {
        // Even a missed page frame can have prepared a native-size raster.
        // Refresh the saved pose until its first successful presentation.
        if self.keyboard.page.active() {
            self.motion.refresh = true;
        } else if outcome == FrameOutcome::Presented {
            self.motion.refresh = false;
        }
        if outcome == FrameOutcome::Presented {
            self.presented_tab = self
                .surfaces
                .tab
                .as_ref()
                .filter(|_| self.tab_visible() && !self.keyboard.page.active())
                .map(|tab| tab.id);
        }
    }

    fn redraw_scene(&mut self) {
        self.misses.rearm();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    pub(super) fn reset_scene(&mut self, scene: Scene) {
        self.scene = scene;
        // A reporting program still owns the release of its own press.
        if self.motion.drag == Some(Drag::Turn) {
            self.motion.drag = None;
        }
        self.motion.wheel_idle = None;
        self.motion.refresh = true;
        self.redraw_scene();
    }

    pub(super) fn reset_scene_key(&mut self) {
        self.scene.input(Input::Digit0, Chord::CtrlShift, false);
        self.reset_scene(self.scene);
    }

    pub(super) fn cancel_pointer(&mut self) {
        self.scene.input(Input::Cancel, Chord::Other, false);
        let wheel = self.motion.wheel_idle.take().is_some();
        if self.motion.drag.take() == Some(Drag::Turn) || wheel {
            self.motion.refresh = true;
            self.redraw_scene();
        }
    }

    pub(super) fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
        if mods != ModifiersState::CONTROL && self.motion.drag == Some(Drag::Turn) {
            self.cancel_pointer();
        }
    }

    fn mouse_mods(&self) -> Mods {
        Mods {
            shift: self.modifiers.shift_key(),
            alt: self.modifiers.alt_key(),
            ctrl: self.modifiers.control_key(),
        }
    }

    fn mouse_modes(&mut self) -> InputModes {
        let modes = self
            .surfaces
            .tab
            .as_ref()
            .filter(|_| self.tab_visible())
            .map_or_else(InputModes::default, Tab::mouse_modes);
        if self
            .motion
            .drag
            .is_some_and(|drag| drag != Drag::owner(modes))
        {
            self.cancel_pointer();
        }
        modes
    }

    pub(super) fn check_mouse_owner(&mut self) {
        if self.motion.drag.is_some() {
            self.mouse_modes();
        }
    }

    fn content_point(&self) -> Option<Point> {
        let layout = self.pointer.layout();
        self.widget_pointer.point.filter(|&(x, y)| {
            self.shown()
                && self.focused
                && self.surfaces.owner().is_none()
                && !self.keyboard.page.active()
                && (0.0..f64::from(layout.size.0)).contains(&x)
                && (0.0..f64::from(layout.size.1)).contains(&y)
                && layout.zone(x, y) == Zone::Content
        })
    }

    fn hit(&self, presented: Presented) -> Option<(usize, usize)> {
        if self.presented_tab != Some(self.surfaces.tab.as_ref()?.id) {
            return None;
        }
        let (camera, grid) = presented?;
        camera.cell_at(self.content_point()?, grid)
    }

    pub(super) fn scene_pointer(&mut self, event: &WindowEvent, presented: Presented, now: u64) {
        if !self.shown()
            || !self.focused
            || self.surfaces.owner().is_some()
            || self.keyboard.page.active()
            || matches!(event, WindowEvent::CursorLeft { .. })
        {
            self.cancel_pointer();
            return;
        }
        let modes = self.mouse_modes();
        let program = modes.mouse != MouseMode::Off;
        let chord = if self.modifiers == ModifiersState::CONTROL {
            Chord::Ctrl
        } else {
            Chord::Other
        };
        let (input, action) = match event {
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if chord == Chord::Ctrl => {
                let Some(point) = self.content_point() else {
                    return;
                };
                (Input::LeftDown(point), MouseAction::Press)
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if self.motion.drag.is_some() => (Input::LeftUp, MouseAction::Release),
            WindowEvent::CursorMoved { position, .. } if self.motion.drag.is_some() => {
                (Input::Move((position.x, position.y)), MouseAction::Motion)
            }
            _ => return,
        };
        let pose = self.scene.pose();
        if self.scene.input(input, chord, program) {
            match action {
                MouseAction::Press => self.motion.drag = Some(Drag::Turn),
                MouseAction::Motion if self.scene.pose() != pose => {
                    self.motion.refresh = false;
                    self.redraw_scene();
                }
                MouseAction::Motion => {}
                MouseAction::Release => {
                    self.motion.drag = None;
                    self.motion.wheel_idle = None;
                    self.motion.refresh = true;
                    self.redraw_scene();
                }
            }
        } else if program {
            // Only Ctrl+left starts a program drag here. Leave Shift to selection.
            // Once captured, its release belongs to the program even after Ctrl lifts.
            if action == MouseAction::Release {
                self.motion.drag = None;
            }
            let Some((row, col)) = self.hit(presented) else {
                return;
            };
            let event = MouseInput {
                button: Button::Left,
                row,
                col,
                action,
                mods: self.mouse_mods(),
            };
            if let Some(tab) = &mut self.surfaces.tab
                && tab.mouse(now, event, modes)
                && action == MouseAction::Press
            {
                self.motion.drag = Some(Drag::owner(modes));
            }
        }
    }

    pub(super) fn scene_wheel(
        &mut self,
        delta: MouseScrollDelta,
        height: u32,
        program: bool,
        now: u64,
    ) -> bool {
        if self.modifiers != ModifiersState::CONTROL || self.content_point().is_none() {
            return false;
        }
        let pose = self.scene.pose();
        let lines = Wheel::scene_lines(delta, height);
        let consumed = self.scene.input(Input::Wheel(lines), Chord::Ctrl, program);
        if pose != self.scene.pose() {
            self.motion.refresh = false;
            self.motion.wheel_idle = Some(now.saturating_add(WHEEL_IDLE_MS));
            self.redraw_scene();
        }
        consumed
    }

    pub(super) fn tab_wheel(&mut self, delta: MouseScrollDelta) {
        let presented = self.renderer.as_ref().and_then(Renderer::last_presented);
        self.tab_wheel_at(delta, presented, self.started.elapsed().as_millis() as u64);
    }

    fn tab_wheel_at(&mut self, delta: MouseScrollDelta, presented: Presented, now: u64) {
        let modes = self.mouse_modes();
        let program = modes.mouse != MouseMode::Off;
        let Some(cell) = presented
            .map(|(_, grid)| grid.cell)
            .or_else(|| self.renderer.as_ref().map(Renderer::cell))
        else {
            return;
        };
        if self.scene_wheel(delta, cell.height, program, now) {
            return;
        }
        let at = self.hit(presented);
        let mods = self.mouse_mods();
        if (program && at.is_none()) || (!program && mods.ctrl) {
            return;
        }
        let rows = self.wheel.rows(delta, cell.height);
        let cols = self.horizontal_wheel.columns(delta, cell.width);
        if let Some(tab) = &mut self.surfaces.tab {
            tab.wheel(now, (cols, rows), at, mods, modes);
        }
    }
}

#[cfg(test)]
mod tests;
