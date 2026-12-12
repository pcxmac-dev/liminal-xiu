//! The native window routes chrome first. A single presented inverse then
//! serves selection, hover, program reports and console gestures.
use super::*;
use winit::event::{ElementState, MouseScrollDelta};
use winit::window::CursorIcon;
use xiu_core::controls::Zone;
use xiu_core::scene::{Camera, Chord, Grid, Input, Point, Pose};
use xiu_term::MouseMode;
use xiu_term::input::{InputModes, Mods, MouseAction, MouseButton as Button, MouseInput};
use xiu_term::select::{Point as Endpoint, SelKind};

const WHEEL_IDLE_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Turn,
    Program,
    Select { clear_on_click: bool },
}

/// R5 paints one absolute row per history piece. Freeze the origin under
/// the same lock as the prepared cells, before output can scroll the grid.
#[derive(Clone, Copy)]
pub(super) struct PresentedTab {
    id: u64,
    top: u64,
    epoch: u64,
    alt: bool,
}

impl PresentedTab {
    pub(super) fn new(id: u64, term: &xiu_term::Term, extras: &TermExtras<'_>) -> Self {
        Self {
            id,
            top: extras.first_line(term),
            epoch: extras.history_epoch,
            alt: term.alt_screen(),
        }
    }

    fn endpoint(self, s: &crate::tab::TabState, (row, col): (usize, usize)) -> Option<Endpoint> {
        if self.epoch != s.history_epoch || self.alt != s.term.alt_screen() {
            return None;
        }
        s.term
            .selection_point(self.top.checked_add(row as u64)?, col)
    }

    pub(super) fn cursor(self, term: &xiu_term::Term) -> Option<xiu_core::shell::Cursor> {
        let cursor = term.cursor();
        let row = usize::try_from(term.line_of(cursor.row, 0).checked_sub(self.top)?).ok()?;
        if row >= term.rows() {
            return None;
        }
        let cells = term.row_cells(cursor.row);
        let col = cursor
            .col
            .saturating_sub(usize::from(cells[cursor.col].is_spacer()));
        Some(xiu_core::shell::Cursor {
            row,
            col,
            width: 1 + usize::from(cells[col].is_wide()),
        })
    }
}

#[derive(Clone, Copy)]
struct Click {
    when: u64,
    at: Point,
    endpoint: Endpoint,
    kind: SelKind,
}

#[derive(Default)]
pub(super) struct SceneMotion {
    drag: Option<Drag>,
    click: Option<Click>,
    // At most the three distinct buttons supported by the encoders.
    buttons: Vec<Button>,
    tracking: Option<(MouseMode, bool, bool)>,
    last_motion: Option<MouseInput>,
    cursor: Option<CursorIcon>,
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
    /// KeyboardPage stays under its fixed window hit targets during a turn.
    pub(super) fn scene_pose(&self) -> Pose {
        if self.keyboard.page.active() {
            Pose::FLAT
        } else {
            self.scene.pose()
        }
    }

    pub(super) fn scene_frame_done(
        &mut self,
        outcome: FrameOutcome,
        prepared: Option<PresentedTab>,
    ) {
        // Even a missed page frame can have prepared a native-size raster.
        if self.keyboard.page.active() {
            self.motion.refresh = true;
        } else if outcome == FrameOutcome::Presented {
            self.motion.refresh = false;
        }
        if outcome == FrameOutcome::Presented {
            self.presented_tab =
                prepared.filter(|_| self.tab_visible() && !self.keyboard.page.active());
            self.update_pointer_icon();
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
        self.motion.buttons.clear();
        self.motion.last_motion = None;
        self.motion.click = None;
        let wheel = self.motion.wheel_idle.take().is_some();
        if self.motion.drag.take() == Some(Drag::Turn) || wheel {
            self.motion.refresh = true;
            self.redraw_scene();
        }
    }

    pub(super) fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
        if (mods != ModifiersState::CONTROL && self.motion.drag == Some(Drag::Turn))
            || (mods.shift_key() && self.motion.drag == Some(Drag::Program))
        {
            self.cancel_pointer();
        }
        self.update_pointer_icon();
    }

    fn mouse_mods(&self) -> Mods {
        Mods {
            shift: self.modifiers.shift_key(),
            alt: self.modifiers.alt_key(),
            ctrl: self.modifiers.control_key(),
        }
    }

    fn mouse_modes(&self) -> InputModes {
        self.surfaces
            .tab
            .as_ref()
            .filter(|_| self.tab_visible())
            .map_or_else(InputModes::default, Tab::mouse_modes)
    }

    fn track_owner(&mut self, modes: InputModes) {
        let owner = (modes.mouse != MouseMode::Off).then_some((
            modes.mouse,
            modes.sgr_mouse,
            modes.pixel_mouse,
        ));
        if self.motion.tracking != owner {
            self.cancel_pointer();
            self.motion.tracking = owner;
        }
    }

    pub(super) fn check_mouse_owner(&mut self) {
        if self.motion.drag.is_some() || self.motion.tracking.is_some() {
            self.track_owner(self.mouse_modes());
        }
    }

    fn content_point(&self) -> Option<Point> {
        let layout = self.pointer.layout();
        self.widget_pointer.point.filter(|&(x, y)| {
            self.shown()
                && self.focused
                && self.surfaces.owner().is_none()
                && !self.keyboard.page.active()
                && !self.pointer.held()
                && (0.0..f64::from(layout.size.0)).contains(&x)
                && (0.0..f64::from(layout.size.1)).contains(&y)
                && layout.zone(x, y) == Zone::Content
        })
    }

    pub(super) fn hit(&self, presented: Presented) -> Option<(usize, usize)> {
        if self.tab_visible() {
            if self.presented_tab?.id != self.surfaces.tab.as_ref()?.id {
                return None;
            }
        } else if self.presented_tab.is_some() {
            return None;
        }
        let (camera, grid) = presented?;
        camera.cell_at(self.content_point()?, grid)
    }

    fn report_at(&self, presented: Presented, modes: InputModes) -> Option<(usize, usize)> {
        let cell = self.hit(presented)?;
        if !modes.pixel_mouse {
            return Some(cell);
        }
        let (camera, grid) = presented?;
        camera.pixel_at(self.content_point()?, grid)
    }

    fn pointer_icon(&self, presented: Presented) -> CursorIcon {
        if !self.tab_visible() {
            return crate::input::cursor_icon(self.pointer.cursor());
        }
        if matches!(self.pointer.zone(), Zone::Resize(_)) {
            return crate::input::cursor_icon(self.pointer.cursor());
        }
        let (Some(cell), Some(view), Some(tab)) = (
            self.hit(presented),
            self.presented_tab,
            self.surfaces.tab.as_ref(),
        ) else {
            return CursorIcon::Default;
        };
        tab.state.with(|s| {
            if tab.accepts_input()
                && s.term.modes().mouse() != MouseMode::Off
                && !self.modifiers.shift_key()
            {
                return CursorIcon::Default;
            }
            let Some(endpoint) = view.endpoint(s, cell) else {
                return CursorIcon::Default;
            };
            if s.term.link_at_point(endpoint).is_some() {
                CursorIcon::Pointer
            } else {
                CursorIcon::Text
            }
        })
    }

    pub(super) fn update_pointer_icon(&mut self) {
        let Some(window) = &self.window else { return };
        let icon = self.pointer_icon(self.renderer.as_ref().and_then(Renderer::last_presented));
        if self.motion.cursor.replace(icon) != Some(icon) {
            window.set_cursor(icon);
        }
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
        self.route_pointer(event, presented, now, self.mouse_modes());
    }

    fn route_pointer(
        &mut self,
        event: &WindowEvent,
        presented: Presented,
        now: u64,
        modes: InputModes,
    ) {
        self.track_owner(modes);
        let (action, button) = match event {
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(button) = crate::input::terminal_button(*button) else {
                    return;
                };
                (
                    if *state == ElementState::Pressed {
                        MouseAction::Press
                    } else {
                        MouseAction::Release
                    },
                    button,
                )
            }
            WindowEvent::CursorMoved { .. } => (MouseAction::Motion, Button::None),
            _ => return,
        };
        let selecting = matches!(self.motion.drag, Some(Drag::Select { .. }));
        if !selecting && modes.mouse != MouseMode::Off && !self.modifiers.shift_key() {
            self.program_pointer(presented, modes, now, action, button);
            return;
        }
        if button != Button::Left && action != MouseAction::Motion {
            self.motion.click = None;
            return;
        }
        if !selecting && self.modifiers == ModifiersState::CONTROL {
            if self.hit(presented).is_some() || action == MouseAction::Release {
                self.turn(action);
            }
        } else if self.tab_visible() {
            self.select_pointer(presented, now, action);
        }
    }

    fn turn(&mut self, action: MouseAction) {
        let input = match action {
            MouseAction::Press => {
                self.motion.click = None;
                Input::LeftDown(self.content_point().unwrap())
            }
            MouseAction::Motion if self.motion.drag == Some(Drag::Turn) => {
                Input::Move(self.content_point().unwrap())
            }
            MouseAction::Release if self.motion.drag == Some(Drag::Turn) => Input::LeftUp,
            _ => return,
        };
        let pose = self.scene.pose();
        if self.scene.input(input, Chord::Ctrl, false) {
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
        }
    }

    fn program_pointer(
        &mut self,
        presented: Presented,
        modes: InputModes,
        now: u64,
        action: MouseAction,
        mut button: Button,
    ) {
        if action == MouseAction::Motion {
            button = self.motion.buttons.last().copied().unwrap_or(Button::None);
        } else {
            self.motion.click = None;
            self.motion.last_motion = None;
            let held = self.motion.buttons.contains(&button);
            if (action == MouseAction::Release) != held {
                return;
            }
            // Even a missed release ends capture. Never synthesize coordinates.
            if held {
                self.motion.buttons.retain(|b| *b != button);
                if self.motion.buttons.is_empty() {
                    self.motion.drag = None;
                }
            }
        }
        let Some((row, col)) = self.report_at(presented, modes) else {
            self.motion.last_motion = None;
            return;
        };
        let event = MouseInput {
            button,
            row,
            col,
            action,
            mods: self.mouse_mods(),
        };
        if self.motion.last_motion == Some(event) {
            return;
        }
        if let Some(tab) = &mut self.surfaces.tab
            && tab.mouse(now, event, modes)
        {
            match action {
                MouseAction::Press => {
                    self.motion.buttons.push(button);
                    self.motion.drag = Some(Drag::Program);
                }
                MouseAction::Motion => self.motion.last_motion = Some(event),
                MouseAction::Release => {}
            }
        }
    }

    fn select_pointer(&mut self, presented: Presented, now: u64, action: MouseAction) {
        if action != MouseAction::Press && !matches!(self.motion.drag, Some(Drag::Select { .. })) {
            return;
        }
        let (Some(cell), Some(at), Some(view), Some(tab)) = (
            self.hit(presented),
            self.content_point(),
            self.presented_tab,
            &self.surfaces.tab,
        ) else {
            if action != MouseAction::Motion {
                self.motion.click = None;
                self.motion.drag = None;
            }
            return;
        };
        let mods = self.mouse_mods();
        let motion = &mut self.motion;
        let changed = tab.state.with(|s| {
            let Some(p) = view.endpoint(s, cell) else {
                motion.drag = None;
                motion.click = None;
                return false;
            };
            let before = s.term.selection().copied();
            if action == MouseAction::Press {
                let last = motion.click.take().filter(|c| {
                    c.endpoint == p
                        && self
                            .pointer
                            .repeat_click(now as f64 - c.when as f64, c.at, at)
                });
                let kind = match (mods.alt, last.map(|c| c.kind)) {
                    (true, _) => SelKind::Block,
                    (_, Some(SelKind::Chars)) => SelKind::Words,
                    (_, Some(SelKind::Words)) => SelKind::Lines,
                    _ => SelKind::Chars,
                };
                let extend = mods.shift && before.is_some() && kind == SelKind::Chars;
                if extend {
                    s.term.select_extend(p);
                } else {
                    s.term.select_start(p, kind);
                }
                motion.click = Some(Click {
                    when: now,
                    at,
                    endpoint: p,
                    kind,
                });
                motion.drag = Some(Drag::Select {
                    clear_on_click: !extend && kind == SelKind::Chars,
                });
            } else if let Some(Drag::Select { clear_on_click }) = &mut motion.drag {
                if motion
                    .click
                    .is_some_and(|c| c.endpoint != p || !self.pointer.repeat_click(0., c.at, at))
                {
                    motion.click = None;
                    *clear_on_click = false;
                }
                if *clear_on_click && action == MouseAction::Release {
                    s.term.clear_selection();
                } else if motion.click.is_none() {
                    s.term.select_extend(p);
                }
                if action == MouseAction::Release {
                    motion.drag = None;
                }
            }
            s.term.selection() != before.as_ref()
        });
        if changed {
            self.redraw_scene();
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
        self.route_wheel(delta, presented, now, self.mouse_modes());
    }

    fn route_wheel(
        &mut self,
        delta: MouseScrollDelta,
        presented: Presented,
        now: u64,
        mut modes: InputModes,
    ) {
        self.track_owner(modes);
        let mods = self.mouse_mods();
        if mods.shift && modes.mouse != MouseMode::Off {
            // Borrow the wheel for history during a local selection. Even
            // alternate-scroll keys would leak the gesture to the program.
            modes.mouse = MouseMode::Off;
            modes.pixel_mouse = false;
            modes.alt_scroll = false;
        }
        let (Some((_, grid)), Some(at)) = (presented, self.report_at(presented, modes)) else {
            return;
        };
        let program = modes.mouse != MouseMode::Off;
        let cell = grid.cell;
        if self.scene_wheel(delta, cell.height, program, now) || (!program && mods.ctrl) {
            return;
        }
        let rows = self.wheel.rows(delta, cell.height);
        let cols = self.horizontal_wheel.columns(delta, cell.width);
        if let Some(tab) = &mut self.surfaces.tab {
            tab.wheel(now, (cols, rows), Some(at), mods, modes);
        }
    }
}

#[cfg(test)]
mod tests;
