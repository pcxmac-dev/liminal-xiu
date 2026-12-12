//! Xiu's local window (O3·T5, 0.22.0): "Liminal 修", smaller than the screen, where it was last
//! left (or 2/3 of the work area, centred), drawn with Vulkan or else OpenGL; its surface shows
//! the text shell, typed at with the keyboard and an input method, scrolled with the wheel and
//! PageUp/PageDown; it follows resizes and the monitor's scale, and keeps its place for the next
//! run when closed (by its close button or `exit`). Behind the text the animation moves
//! (`xiu_core::mystify`): while it runs each presented frame asks for the next, paced to the
//! display by the surface's vsync; minimised or occluded, nothing is drawn. In the upper-left
//! corner a circle shows or hides the shell's text (`xiu_core::overlay`, 0.22.4): clicked, tapped,
//! or by Ctrl+Shift+`; the text is hidden at start, and while it is hidden nothing typed reaches
//! the shell and the input method is off. Beside it the window's controls (`xiu_core::controls`,
//! 2026-12-07): a green triangle minimises the window, a blue square maximises it or restores it,
//! and a yellow X closes it, the way the OS's close request goes (the place kept, a clean exit).
//! The window has no OS title bar or frame: it is moved by dragging its top strip (a double click
//! there maximises or restores it) and resized from a border along its edges. Until 2026-12-07
//! the triangle showed or hid Windows 11-style caption buttons Xiu drew in the top-right corner;
//! they are gone.

use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowId};

use xiu_core::backend::{BACKEND_ENV, attempt_order};
use xiu_core::controls::{self, Action, Host, Layout, Outcome, Pointer};
use xiu_core::frame::{
    ATTEMPTS, FIRST_FRAME_TRIES, FirstFrame, FirstStep, FrameOutcome, MAX_MISSES_IN_A_ROW, Misses,
    Next, retry_due,
};
use xiu_core::geometry::{opening_place, scale_frame, should_draw};
use xiu_core::grid::cell_origin;
use xiu_core::mystify::keeps_drawing;
use xiu_core::overlay::{self, Follow};
use xiu_core::redact::ImeDescription;
use xiu_core::shell::{Effect, Platform, Shell, ShellInfo, View};
use xiu_core::state::{PlaceStore, open_store, state_location};
use xiu_core::title::{APP_TITLE, no_renderer_message, window_title};
use xiu_core::wake::{UserEvent, WakeSender};
use xiu_core::{Frame, Observed, PlaceTracker, RenderBackend, RevealPlan};
use xiu_render::Renderer;
use xiu_render::fonts::system_glyphs;

use crate::input::{
    Wheel, direction, ime, is_overlay_shortcut, is_paste, pointer, shell_key, show_cursor,
};
use crate::keyboard::{Keyboard, Route};
use crate::{account, monitors, notice, os};

/// The exit code when neither Vulkan nor OpenGL could draw.
pub const EXIT_NO_RENDERER: i32 = 2;
/// The exit code when the window could not be made at all.
pub const EXIT_NO_WINDOW: i32 = 3;
/// How soon the first frame is tried again while the window is still off the screen.
const FIRST_FRAME_RETRY: Duration = Duration::from_millis(16);

struct Xiu {
    /// Workers clone this handle when their tab or command queue is attached.
    events: WakeSender<EventLoopProxy<UserEvent>>,
    store: Box<dyn PlaceStore>,
    order: Vec<RenderBackend>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// The place to keep, followed as the window moves, resizes, maximises and minimises.
    tracker: PlaceTracker,
    /// How the window comes on the screen.
    plan: RevealPlan,
    /// Whether the window is cloaked now (Windows).
    cloaked: bool,
    /// Whether the window is on the screen (its first frame presented).
    revealed: bool,
    first: FirstFrame,
    /// When the first frame is tried again (none: at the next wake).
    first_retry_at: Option<Instant>,
    misses: Misses,
    /// The shell the surface shows, made once the renderer is known (`backend` names it).
    shell: Option<Shell>,
    keyboard: Keyboard,
    wheel: Wheel,
    modifiers: ModifiersState,
    exit_code: i32,
    /// Whether the animation starts on (`--no-animation`: off); the shell's `mystify` after.
    animation: bool,
    /// The animation's time is counted from here.
    started: Instant,
    /// Whether the OS says the window cannot be seen (covered, or on another desktop).
    occluded: bool,
    /// The symbols, the top strip and the border: the pointer over them, a press or a touch that
    /// began on a symbol, whether the window is maximised.
    pointer: Pointer,
    /// The input method, allowed while the shell's text is shown and off while it is hidden.
    ime: Follow,
    /// The refresh rate the schemes were last told, and whether a drawn frame asks again
    /// (0.22.8: a Wayland surface names its monitor only once it is on the screen).
    refresh: crate::schemes::RefreshAsk,
}

impl Xiu {
    fn new(
        proxy: EventLoopProxy<UserEvent>,
        store: Box<dyn PlaceStore>,
        order: Vec<RenderBackend>,
        animation: bool,
    ) -> Self {
        Xiu {
            events: WakeSender::new(proxy, |p, event| p.send_event(event).is_ok()),
            store,
            order,
            window: None,
            renderer: None,
            tracker: PlaceTracker::default(),
            plan: RevealPlan::new(false, false),
            cloaked: false,
            revealed: false,
            first: FirstFrame::new(),
            first_retry_at: None,
            misses: Misses::new(),
            shell: None,
            keyboard: Keyboard::default(),
            wheel: Wheel::default(),
            modifiers: ModifiersState::empty(),
            exit_code: 0,
            animation,
            started: Instant::now(),
            occluded: false,
            pointer: Pointer::new(Layout::new(Host::Native), os::double_click()),
            ime: Follow::new(overlay::SHOWN_AT_START),
            refresh: crate::schemes::RefreshAsk::default(),
        }
    }

    /// Tells the schemes the refresh of the monitor the window is on (winit's rate of the
    /// monitor's current video mode; 0.22.8): at the open, at the reveal, and after a move, a
    /// resize, a change of scale or the window seen again, which may have taken it to another
    /// monitor; while the monitor names no rate, the next drawn frames ask too
    /// ([`crate::schemes::RefreshAsk`]). Said again only when it changed.
    fn tell_refresh(&mut self) {
        self.refresh.rearm();
        self.ask_refresh();
    }

    /// Reads the monitor's rate and tells the schemes when it is news.
    fn ask_refresh(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let rate = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz());
        if !self.refresh.heard(rate) {
            return;
        }
        match crate::schemes::tell_refresh(rate) {
            Some(s) => log::info!(
                "the schemes are told the display's refresh: {:.3} ms",
                s * 1000.0
            ),
            None => log::info!("the monitor says no refresh rate: the schemes judge by the frames"),
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, code: i32, diagnostic: &str) {
        log::error!("{}", diagnostic.replace('\n', " "));
        self.renderer = None;
        self.window = None;
        notice::error(APP_TITLE, diagnostic);
        self.exit_code = code;
        event_loop.exit();
    }

    /// Makes the window off the screen (hidden, and cloaked on Windows), places it at its own
    /// monitor's DPI, maximises it if it was left so, starts the renderer at that size, and puts
    /// it on the screen only once a black frame was presented: nothing flashes white or jumps.
    /// It has no OS decorations (0.22.7): its controls are the symbols Xiu draws, and the window is
    /// no smaller than they and a stretch of the strip to move it by need.
    fn open(&mut self, event_loop: &ActiveEventLoop) {
        let (min_w, min_h) = controls::MIN_SIZE_PX;
        let attributes = Window::default_attributes()
            .with_title(APP_TITLE)
            .with_visible(false)
            .with_decorations(false)
            .with_min_inner_size(LogicalSize::new(min_w, min_h));
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fail(
                    event_loop,
                    EXIT_NO_WINDOW,
                    &format!("{APP_TITLE} cannot open its window: {e}"),
                );
                return;
            }
        };
        self.cloaked = os::set_cloaked(&window, true);
        monitors::log_dpi_awareness();

        let (outer, inner) = (window.outer_size(), window.inner_size());
        let measured = Frame {
            w: outer.width.saturating_sub(inner.width),
            h: outer.height.saturating_sub(inner.height),
        };
        let measured_at = window.scale_factor();
        // undecorated, the window is all client area at every DPI (winit takes the frame's styles'
        // room back in WM_NCCALCSIZE, though the styles stay for snapping and the taskbar)
        let decorated = window.is_decorated();
        let frame_for = |scale: f64| {
            if !decorated {
                return Frame::default();
            }
            os::frame_at(&window, scale)
                .unwrap_or_else(|| scale_frame(measured, measured_at, scale))
        };
        let works = monitors::work_areas(event_loop);
        let opening_on = window
            .current_monitor()
            .and_then(|m| monitors::work_area(&m));
        let kept = match self.store.load() {
            Ok(kept) => kept,
            Err(e) => {
                log::warn!("the kept window place could not be read: {e}");
                None
            }
        };
        let place = opening_place(kept, &works, opening_on, frame_for);
        log::info!(
            "monitors {works:?}; frame {measured:?} measured at scale {measured_at}, {:?} computed; \
             kept {kept:?}, opening at {place:?}",
            frame_for(measured_at)
        );
        if let Some(p) = place {
            window.set_outer_position(PhysicalPosition::new(p.x, p.y));
            let _ = window.request_inner_size(PhysicalSize::new(p.w, p.h));
        }
        // where the window is on the screen, for a double click on its strip; each Moved after
        if let Ok(at) = window.outer_position() {
            let _ = self.pointer.window_at(f64::from(at.x), f64::from(at.y));
        }
        self.tracker = PlaceTracker::new(place);
        self.plan = RevealPlan::new(place.is_some_and(|p| p.maximised), self.cloaked);
        if self.plan.show_cloaked_before_first_frame {
            window.set_visible(true);
        }
        if self.plan.maximise_before_first_frame {
            window.set_maximized(true);
        }

        let size = window.inner_size();
        let display = event_loop.owned_display_handle();
        // the system's fonts, read once, at the scale of the monitor the window opens on
        let mut glyphs = Box::new(system_glyphs(window.scale_factor()));
        if let Some(font) = glyphs.font_mut() {
            font.prefetch_banner_faces();
        }
        match Renderer::start(
            window.clone(),
            || display.clone(),
            (size.width, size.height),
            &self.order,
            glyphs,
            window.scale_factor(),
        ) {
            Ok(mut renderer) => {
                window.set_title(&window_title(Some((
                    renderer.backend(),
                    renderer.adapter_name(),
                ))));
                let mut shell = Shell::new(ShellInfo {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    renderer: renderer.backend().to_string(),
                    adapter: renderer.adapter_name().to_string(),
                    account: account::os_account(),
                    platform: Platform::Native,
                });
                shell.set_animation(self.animation);
                // the schemes compiled in (crate::schemes): the first drawn until `scheme set`
                let schemes = crate::schemes::compiled();
                shell.set_schemes(&schemes.registry.names(), schemes.registry.default_name());
                renderer.set_schemes(schemes);
                self.shell = Some(shell);
                log::info!(
                    "the first frame at {}x{} (maximised {})",
                    size.width,
                    size.height,
                    os::is_maximised(&window)
                );
                self.renderer = Some(renderer);
            }
            Err(e) => {
                drop(window);
                self.fail(
                    event_loop,
                    EXIT_NO_RENDERER,
                    &no_renderer_message(&e.failures),
                );
                return;
            }
        }
        // typed text through the OS's input method too (CJK), its candidates shown at the cursor;
        // off while the shell's text is hidden, as it is at start
        window.set_ime_allowed(overlay::SHOWN_AT_START);
        self.pointer.set_scale(window.scale_factor());
        let inner = window.inner_size();
        self.pointer.set_size((inner.width, inner.height));
        self.pointer.set_restore(os::is_maximised(&window));
        self.window = Some(window);
        self.tell_refresh();
        self.try_first_frame(event_loop);
    }

    /// The shell's view for the grid the surface holds now; the renderer draws the scheme the
    /// shell has chosen (`scheme set`) from this frame on.
    fn view(&mut self) -> Option<View> {
        let (renderer, shell) = (self.renderer.as_mut()?, self.shell.as_mut()?);
        let (cols, rows) = renderer.grid();
        shell.resize(cols, rows);
        if let Some(name) = shell.scheme() {
            renderer.set_scheme(name);
        }
        Some(
            self.keyboard
                .view(shell, self.started.elapsed().as_millis() as u64),
        )
    }

    /// The animation's time now, in seconds, while the shell has it on.
    fn animation_time(&self) -> Option<f64> {
        let on = self.shell.as_ref().is_some_and(Shell::animation);
        on.then(|| self.started.elapsed().as_secs_f64())
    }

    /// Tells the input method where the cursor is, so its candidates open beside it.
    fn place_ime(&self, view: &View) {
        let (Some(window), Some(renderer), Some(cursor)) =
            (&self.window, &self.renderer, view.cursor)
        else {
            return;
        };
        let cell = renderer.cell();
        let (x, y) = cell_origin(cursor.row, cursor.col, cell, renderer.margins());
        window.set_ime_cursor_area(
            PhysicalPosition::new(x, y),
            PhysicalSize::new(cell.width * cursor.width as u32, cell.height),
        );
    }

    /// Shows or hides the shell's text (the circle, its shortcut; the `overlay` command does it
    /// in the shell).
    fn toggle_overlay(&mut self, event_loop: &ActiveEventLoop) {
        self.keyboard.dismiss();
        let Some(shell) = &mut self.shell else { return };
        let effect = shell.toggle_overlay();
        let shown = if shell.overlay() { "shown" } else { "hidden" };
        log::info!("the overlay is {shown}");
        self.after(event_loop, effect);
    }

    /// The input method follows the shell's text: off while it is hidden, so nothing is composed
    /// for a shell that takes nothing (however it was hidden: the circle, its shortcut, the
    /// `overlay` command).
    fn follow_overlay(&mut self) {
        let now = self.started.elapsed().as_millis() as u64;
        let shown = self.shell.as_ref().is_none_or(Shell::overlay)
            && !self.keyboard.exclusive(now)
            && self.keyboard.layout(now) == xiu_term::layout::Layout::System;
        if let Some(window) = &self.window
            && let Some(allowed) = self.ime.now(shown)
        {
            window.set_ime_allowed(allowed);
        }
    }

    /// Acts on what the pointer did to the symbols, the top strip or the border: the cursor, a
    /// frame when the chrome looks different, and the action: the circle's, or the triangle's, the
    /// square's and the X's (minimise, maximise or restore, close).
    fn act(&mut self, event_loop: &ActiveEventLoop, outcome: Outcome) {
        let Some(window) = self.window.clone() else {
            return;
        };
        show_cursor(&window, outcome);
        if outcome.redraw {
            self.misses.rearm();
            window.request_redraw();
        }
        let Some(action) = outcome.action else {
            return;
        };
        log::debug!("pointer action {action:?}");
        match action {
            Action::ToggleOverlay => self.toggle_overlay(event_loop),
            Action::Menu => {
                self.keyboard.menu();
                self.follow_overlay();
                window.request_redraw();
            }
            Action::Minimise => {
                log::info!("minimising");
                window.set_minimized(true);
            }
            Action::MaximiseRestore => {
                let maximised = os::is_maximised(&window);
                log::info!("{}", if maximised { "restoring" } else { "maximising" });
                window.set_maximized(!maximised);
            }
            Action::Close => {
                log::info!("the X: closing");
                self.close(event_loop);
            }
            Action::Drag => {
                if let Err(e) = window.drag_window() {
                    log::warn!("the window cannot be moved: {e}");
                }
            }
            Action::Resize(edge) => {
                if let Err(e) = window.drag_resize_window(direction(edge)) {
                    log::warn!("the window cannot be resized: {e}");
                }
            }
        }
    }

    /// Acts on what a key, the input method or the wheel did to the shell.
    fn after(&mut self, event_loop: &ActiveEventLoop, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Redraw => {
                if let Some(window) = &self.window {
                    self.misses.rearm();
                    window.request_redraw();
                }
            }
            Effect::Exit => {
                log::info!("exit entered at the prompt: closing");
                self.close(event_loop);
            }
        }
    }

    /// Draws the first frame while the window is off the screen; puts it on the screen once that
    /// frame was presented, else tries again shortly (or, after too many, says so and ends).
    fn try_first_frame(&mut self, event_loop: &ActiveEventLoop) {
        let Some(view) = self.view() else { return };
        let animation = self.animation_time();
        let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return;
        };
        let overlay = self.shell.as_ref().is_none_or(Shell::overlay);
        let outcome = renderer.render(&view, animation, self.pointer.chrome(overlay));
        match self.first.after(outcome) {
            FirstStep::Reveal => {
                let size = window.inner_size();
                log::info!(
                    "the first black frame is presented at {}x{}: showing the window",
                    size.width,
                    size.height
                );
                if let Some(began) = STARTED.get() {
                    // for performance review (0.22.9): from run()'s start to the first frame shown
                    log::info!(
                        "{}",
                        xiu_core::timed::words("startup to the first frame", began.elapsed())
                    );
                }
                if !self.plan.show_cloaked_before_first_frame {
                    window.set_visible(true);
                }
                if self.cloaked {
                    self.cloaked = !os::set_cloaked(window, false);
                }
                self.revealed = true;
                event_loop.set_control_flow(ControlFlow::Wait);
                if animation.is_some() {
                    window.request_redraw();
                }
                // on the screen now: a Wayland surface has entered its output
                self.tell_refresh();
            }
            FirstStep::TryAgain => {
                log::debug!("the first frame was not presented ({outcome:?}): trying again");
                let at = Instant::now() + FIRST_FRAME_RETRY;
                self.first_retry_at = Some(at);
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
            }
            FirstStep::GiveUp => {
                let text = format!(
                    "{APP_TITLE} could not draw its first frame ({FIRST_FRAME_TRIES} tries, each \
                     asking the surface up to {ATTEMPTS} times)."
                );
                self.fail(event_loop, EXIT_NO_RENDERER, &text);
            }
        }
    }

    /// Draws a frame now, unless the window is minimised or has no size; asks for another when
    /// it was not presented.
    fn draw(&mut self) {
        let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return;
        };
        let size = window.inner_size();
        let minimised = window.is_minimized().unwrap_or(false);
        if !should_draw((size.width, size.height), minimised) {
            log::trace!("not drawn: minimised or without a size");
            return;
        }
        renderer.resize((size.width, size.height));
        let Some(view) = self.view() else { return };
        self.follow_overlay();
        self.place_ime(&view);
        let animation = self.animation_time();
        let chrome = self
            .pointer
            .chrome(self.shell.as_ref().is_none_or(Shell::overlay));
        let (Some(_), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return;
        };
        let outcome = renderer.render(&view, animation, chrome);
        if self.refresh.after_frame() {
            self.ask_refresh();
        }
        let Some(window) = &self.window else { return };
        match self.misses.after(outcome) {
            Next::Nothing => {
                // the animation's next frame: presenting waits for the display (vsync)
                let presented = outcome == FrameOutcome::Presented;
                if keeps_drawing(animation.is_some(), presented, !self.occluded) {
                    window.request_redraw();
                }
            }
            Next::Redraw => window.request_redraw(),
            Next::WaitUntilVisible => log::debug!("the window cannot be seen: drawn when it can"),
            Next::GiveUp => {
                if self.misses.in_a_row() == MAX_MISSES_IN_A_ROW + 1 {
                    log::warn!(
                        "{MAX_MISSES_IN_A_ROW} frames in a row were not presented: no more \
                         redraws asked until the window changes"
                    );
                }
            }
        }
    }

    /// Notes the window as it is now, for the place to keep.
    fn observe(&mut self) {
        let Some(window) = &self.window else { return };
        let Ok(pos) = window.outer_position() else {
            return;
        };
        let size = window.inner_size();
        self.tracker.observe(Observed {
            position: (pos.x, pos.y),
            size: (size.width, size.height),
            minimised: window.is_minimized().unwrap_or(false),
            maximised: os::is_maximised(window),
            scale: window.scale_factor(),
        });
    }

    /// Keeps the place for the next run, and closes.
    fn close(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(place) = self.tracker.to_keep() {
            match self.store.save(&place) {
                Ok(()) => log::info!("kept the window place {place:?}"),
                Err(e) => log::warn!("the window place could not be kept: {e}"),
            }
        }
        self.renderer = None;
        self.window = None;
        event_loop.exit();
    }
}

impl ApplicationHandler<UserEvent> for Xiu {
    fn user_event(&mut self, _: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Wake => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            other => log::debug!("unhandled user event: {}", other.kind()),
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() && self.exit_code == 0 {
            self.open(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some()
            && !self.revealed
            && self.exit_code == 0
            && retry_due(Instant::now(), self.first_retry_at)
        {
            self.try_first_frame(event_loop);
        }
        if self.revealed {
            if self
                .keyboard
                .tick(self.started.elapsed().as_millis() as u64)
            {
                self.after(event_loop, Effect::Redraw);
            }
            event_loop.set_control_flow(self.keyboard.deadline().map_or(ControlFlow::Wait, |ms| {
                ControlFlow::WaitUntil(self.started + Duration::from_millis(ms))
            }));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                log::debug!("close requested");
                self.close(event_loop);
            }
            WindowEvent::Resized(size) => {
                log::debug!("resized to {}x{}", size.width, size.height);
                // the window's size now: a Resized queued while it was opening can be out of date
                if let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) {
                    let now = window.inner_size();
                    renderer.resize((now.width, now.height));
                }
                // the border follows the edges; maximised, there is none
                if let Some(window) = self.window.clone() {
                    let now = window.inner_size();
                    let mut outcome = self.pointer.set_size((now.width, now.height));
                    let restore = self.pointer.set_restore(os::is_maximised(&window));
                    outcome.cursor = restore.cursor.or(outcome.cursor);
                    show_cursor(&window, outcome);
                }
                self.observe();
                self.tell_refresh();
                self.misses.rearm();
                if self.revealed {
                    // drawn at once, at the new size: the old frame is never stretched to fit
                    self.draw();
                }
            }
            WindowEvent::Moved(pos) => {
                log::debug!("moved to {},{}", pos.x, pos.y);
                self.observe();
                self.tell_refresh();
                // where the window is now: two presses on the strip are compared on the screen,
                // as Windows compares them (`Pointer::window_at`)
                let _ = pointer(&mut self.pointer, &event, 0.0);
            }
            WindowEvent::RedrawRequested => {
                if self.revealed {
                    self.draw();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                log::debug!("scale factor now {scale_factor}");
                self.tell_refresh();
                // the text follows the monitor's DPI; the Resized that follows draws it
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_scale(scale_factor);
                }
                let outcome = self.pointer.set_scale(scale_factor);
                if let Some(window) = &self.window {
                    show_cursor(window, outcome);
                    window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                log::debug!("occluded: {occluded}");
                self.occluded = occluded;
                if !occluded {
                    self.tell_refresh();
                }
                if !occluded && let Some(window) = &self.window {
                    self.misses.rearm();
                    window.request_redraw();
                }
            }
            WindowEvent::Focused(false) => {
                self.keyboard.dismiss();
                self.after(event_loop, Effect::Redraw);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let now = self.started.elapsed().as_millis() as u64;
                let stroke = self.keyboard.winit_stroke(&event, self.modifiers, now);
                if event.state == ElementState::Pressed
                    && !self.keyboard.exclusive(now)
                    && is_overlay_shortcut(event.physical_key, &event.logical_key, self.modifiers)
                {
                    // held down, it does not flicker: a repeat does nothing
                    if !event.repeat {
                        self.toggle_overlay(event_loop);
                    }
                    return;
                }
                let Some(shell) = &mut self.shell else { return };
                let route = self.keyboard.route(shell, &stroke, now);
                if let Route::Taken(effect) = route {
                    self.after(event_loop, effect);
                    return;
                }
                if !stroke.pressed {
                    return;
                }
                if matches!(route, Route::Paste)
                    || is_paste(&event.logical_key, event.physical_key, self.modifiers)
                {
                    let effect = match (clipboard_text(), &mut self.shell) {
                        (Some(text), Some(shell)) => self.keyboard.paste(shell, &text, now),
                        _ => Effect::None,
                    };
                    self.after(event_loop, effect);
                    return;
                }
                let key = shell_key(&event.logical_key, event.text.as_deref(), self.modifiers);
                if let (Some(key), Some(shell)) = (key, &mut self.shell) {
                    let effect = self.keyboard.editor(shell, key, now);
                    self.after(event_loop, effect);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                log::debug!("modifiers {:?}", m.state());
                self.modifiers = m.state();
            }
            WindowEvent::Ime(event) => {
                if self
                    .keyboard
                    .exclusive(self.started.elapsed().as_millis() as u64)
                {
                    return;
                }
                let description = match &event {
                    Ime::Enabled => ImeDescription::Enabled,
                    Ime::Preedit(text, cursor) => ImeDescription::preedit(text, *cursor),
                    Ime::Commit(text) => ImeDescription::commit(text),
                    Ime::Disabled => ImeDescription::Disabled,
                };
                log::debug!("ime {description}");
                if let Some(shell) = &mut self.shell {
                    let effect = ime(shell, &event);
                    self.after(event_loop, effect);
                }
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::Touch(_) => {
                log::debug!("pointer {event:?}");
                let now = self.started.elapsed().as_secs_f64() * 1000.0;
                if self.keyboard.page.active()
                    && let Some(r) = &self.renderer
                {
                    self.keyboard
                        .pointer(now as u64, &event, r.cell(), r.margins());
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
                let Some(outcome) = pointer(&mut self.pointer, &event, now) else {
                    return;
                };
                self.act(event_loop, outcome);
            }
            WindowEvent::CursorEntered { .. } => log::debug!("pointer entered"),
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if self.keyboard.page.active() {
                    if let Some(r) = &self.renderer {
                        self.keyboard.pointer(
                            self.started.elapsed().as_millis() as u64,
                            &event,
                            r.cell(),
                            r.margins(),
                        );
                    }
                    self.after(event_loop, Effect::Redraw);
                    return;
                }
                log::debug!("wheel {delta:?} {phase:?}");
                let row = self.renderer.as_ref().map_or(1, |r| r.cell().height);
                let rows = self.wheel.rows(delta, row);
                if let Some(shell) = &mut self.shell {
                    let effect = shell.scroll_by(rows);
                    self.after(event_loop, effect);
                }
            }
            _ => {}
        }
    }
}

/// The clipboard's text, for a paste; none when it holds no text or cannot be read (said in the
/// log).
fn clipboard_text() -> Option<String> {
    match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
        Ok(text) => Some(text),
        Err(e) => {
            log::info!("nothing pasted: {e}");
            None
        }
    }
}

/// When run() began: the first frame's line says the time since (0.22.9).
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Opens the window, the animation behind the text on or off, and runs until it is closed; the
/// process's exit code.
pub fn run(animation: bool) -> i32 {
    let _ = STARTED.set(Instant::now());
    let location = state_location(|k| std::env::var_os(k));
    log::info!(
        "{APP_TITLE} {} starting; window place kept in {location:?}",
        env!("CARGO_PKG_VERSION")
    );
    let order = attempt_order(std::env::var(BACKEND_ENV).ok().as_deref());
    let store = open_store(location);

    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(l) => l,
        Err(e) => {
            let diagnostic = format!("{APP_TITLE} cannot start its window system: {e}");
            log::error!("{diagnostic}");
            notice::error(APP_TITLE, &diagnostic);
            return EXIT_NO_WINDOW;
        }
    };
    let mut xiu = Xiu::new(event_loop.create_proxy(), store, order, animation);
    if let Err(e) = event_loop.run_app(&mut xiu) {
        log::error!("the event loop ended with an error: {e}");
        if xiu.exit_code == 0 {
            xiu.exit_code = EXIT_NO_WINDOW;
        }
    }
    let dropped = xiu.events.dropped();
    if dropped != 0 {
        log::debug!("dropped {dropped} user events");
    }
    log::info!("closed (exit code {})", xiu.exit_code);
    xiu.exit_code
}
