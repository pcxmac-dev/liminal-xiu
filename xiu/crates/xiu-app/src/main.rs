//! liminal-xiu: Liminal Xiu's local window (O3·T5). Double-clicked, it opens "Liminal 修" with a
//! black drawing surface, smaller than the screen, where it was last left (or 2/3 of the work
//! area, centred), drawn with Vulkan or else OpenGL; it handles keyboard, pointer, wheel, resize,
//! focus and close, and keeps its place for the next run when closed.
//!
//! A release build is a GUI program: no console window opens with it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod monitors;
mod notice;
mod os;

use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use xiu_core::backend::{BACKEND_ENV, attempt_order};
use xiu_core::frame::{
    ATTEMPTS, FIRST_FRAME_TRIES, FirstFrame, FirstStep, MAX_MISSES_IN_A_ROW, Misses, Next,
    retry_due,
};
use xiu_core::geometry::{opening_place, scale_frame, should_draw};
use xiu_core::state::{PlaceStore, open_store, state_location};
use xiu_core::title::{APP_TITLE, no_renderer_message, window_title};
use xiu_core::{Frame, Observed, PlaceTracker, RenderBackend, RevealPlan};
use xiu_render::Renderer;

/// The exit code when neither Vulkan nor OpenGL could draw.
const EXIT_NO_RENDERER: i32 = 2;
/// The exit code when the window could not be made at all.
const EXIT_NO_WINDOW: i32 = 3;
/// How soon the first frame is tried again while the window is still off the screen.
const FIRST_FRAME_RETRY: Duration = Duration::from_millis(16);

struct Xiu {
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
    exit_code: i32,
}

impl Xiu {
    fn new(store: Box<dyn PlaceStore>, order: Vec<RenderBackend>) -> Self {
        Xiu {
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
            exit_code: 0,
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, code: i32, text: &str) {
        log::error!("{}", text.replace('\n', " "));
        self.renderer = None;
        self.window = None;
        notice::error(APP_TITLE, text);
        self.exit_code = code;
        event_loop.exit();
    }

    /// Makes the window off the screen (hidden, and cloaked on Windows), places it at its own
    /// monitor's DPI, maximises it if it was left so, starts the renderer at that size, and puts
    /// it on the screen only once a black frame was presented: nothing flashes white or jumps.
    fn open(&mut self, event_loop: &ActiveEventLoop) {
        let attributes = Window::default_attributes()
            .with_title(APP_TITLE)
            .with_visible(false);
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
        let frame_for = |scale: f64| {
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
        match Renderer::start(
            window.clone(),
            || display.clone(),
            (size.width, size.height),
            &self.order,
        ) {
            Ok(renderer) => {
                window.set_title(&window_title(Some((
                    renderer.backend(),
                    renderer.adapter_name(),
                ))));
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
        self.window = Some(window);
        self.try_first_frame(event_loop);
    }

    /// Draws the first frame while the window is off the screen; puts it on the screen once that
    /// frame was presented, else tries again shortly (or, after too many, says so and ends).
    fn try_first_frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return;
        };
        let outcome = renderer.render();
        match self.first.after(outcome) {
            FirstStep::Reveal => {
                let size = window.inner_size();
                log::info!(
                    "the first black frame is presented at {}x{}: showing the window",
                    size.width,
                    size.height
                );
                if !self.plan.show_cloaked_before_first_frame {
                    window.set_visible(true);
                }
                if self.cloaked {
                    self.cloaked = !os::set_cloaked(window, false);
                }
                self.revealed = true;
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            FirstStep::TryAgain => {
                log::debug!("the first frame was not presented ({outcome:?}): trying again");
                let at = Instant::now() + FIRST_FRAME_RETRY;
                self.first_retry_at = Some(at);
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
            }
            FirstStep::GiveUp => {
                let text = format!(
                    "{APP_TITLE} could not draw its first frame ({FIRST_FRAME_TRIES} tries, each                      asking the surface up to {ATTEMPTS} times)."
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
        let outcome = renderer.render();
        match self.misses.after(outcome) {
            Next::Nothing => {}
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

impl ApplicationHandler for Xiu {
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
                self.observe();
                self.misses.rearm();
                if self.revealed {
                    // drawn at once, at the new size: the old frame is never stretched to fit
                    self.draw();
                }
            }
            WindowEvent::Moved(pos) => {
                log::debug!("moved to {},{}", pos.x, pos.y);
                self.observe();
            }
            WindowEvent::RedrawRequested => {
                if self.revealed {
                    self.draw();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                log::debug!("scale factor now {scale_factor}");
            }
            WindowEvent::Occluded(occluded) => {
                log::debug!("occluded: {occluded}");
                if !occluded && let Some(window) = &self.window {
                    self.misses.rearm();
                    window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => log::debug!("focused: {focused}"),
            WindowEvent::KeyboardInput { event, .. } => log::debug!(
                "key {:?} {:?} text {:?}{}",
                event.physical_key,
                event.state,
                event.text,
                if event.repeat { " (repeat)" } else { "" }
            ),
            WindowEvent::ModifiersChanged(m) => log::debug!("modifiers {:?}", m.state()),
            WindowEvent::Ime(ime) => log::debug!("ime {ime:?}"),
            WindowEvent::CursorMoved { position, .. } => {
                log::debug!("pointer at {:.0},{:.0}", position.x, position.y)
            }
            WindowEvent::CursorEntered { .. } => log::debug!("pointer entered"),
            WindowEvent::CursorLeft { .. } => log::debug!("pointer left"),
            WindowEvent::MouseInput { state, button, .. } => {
                log::debug!("button {button:?} {state:?}")
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                log::debug!("wheel {delta:?} {phase:?}")
            }
            WindowEvent::Touch(t) => log::debug!("touch {:?} at {:?}", t.phase, t.location),
            _ => {}
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let location = state_location(|k| std::env::var_os(k));
    log::info!(
        "{APP_TITLE} {} starting; window place kept in {location:?}",
        env!("CARGO_PKG_VERSION")
    );
    let order = attempt_order(std::env::var(BACKEND_ENV).ok().as_deref());
    let mut xiu = Xiu::new(open_store(location), order);

    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            let text = format!("{APP_TITLE} cannot start its window system: {e}");
            log::error!("{text}");
            notice::error(APP_TITLE, &text);
            std::process::exit(EXIT_NO_WINDOW);
        }
    };
    if let Err(e) = event_loop.run_app(&mut xiu) {
        log::error!("the event loop ended with an error: {e}");
        if xiu.exit_code == 0 {
            xiu.exit_code = EXIT_NO_WINDOW;
        }
    }
    log::info!("closed (exit code {})", xiu.exit_code);
    if xiu.exit_code != 0 {
        std::process::exit(xiu.exit_code);
    }
}
