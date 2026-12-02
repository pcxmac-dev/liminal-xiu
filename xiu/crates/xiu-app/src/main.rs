//! liminal-xiu: Liminal Xiu's local window (O3·T5). Double-clicked, it opens "Liminal 修" with a
//! black drawing surface, smaller than the screen, where it was last left (or 2/3 of the work
//! area, centred), drawn with Vulkan or else OpenGL; it handles keyboard, pointer, wheel, resize,
//! focus and close, and keeps its place for the next run when closed.
//!
//! A release build is a GUI program: no console window opens with it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod monitors;
mod notice;

use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

use xiu_core::backend::{BACKEND_ENV, attempt_order};
use xiu_core::geometry::{normal_place, opening_place};
use xiu_core::state::{PlaceStore, open_store, state_location};
use xiu_core::title::{APP_TITLE, no_renderer_message, window_title};
use xiu_core::{Frame, RenderBackend, WindowPlace};
use xiu_render::Renderer;

/// The exit code when neither Vulkan nor OpenGL could draw.
const EXIT_NO_RENDERER: i32 = 2;
/// The exit code when the window could not be made at all.
const EXIT_NO_WINDOW: i32 = 3;

struct Xiu {
    store: Box<dyn PlaceStore>,
    order: Vec<RenderBackend>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// The place to keep: the last one the window had while neither minimised nor maximised.
    normal: Option<WindowPlace>,
    exit_code: i32,
}

impl Xiu {
    fn new(store: Box<dyn PlaceStore>, order: Vec<RenderBackend>) -> Self {
        Xiu {
            store,
            order,
            window: None,
            renderer: None,
            normal: None,
            exit_code: 0,
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, code: i32, text: &str) {
        log::error!("{}", text.replace('\n', " "));
        notice::error(APP_TITLE, text);
        self.exit_code = code;
        event_loop.exit();
    }

    /// Makes the window hidden, places it, starts the renderer, draws the first black frame,
    /// then shows it: nothing flashes white or jumps.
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
        monitors::log_dpi_awareness();

        let outer = window.outer_size();
        let inner = window.inner_size();
        let frame = Frame {
            w: outer.width.saturating_sub(inner.width),
            h: outer.height.saturating_sub(inner.height),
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
        let place = opening_place(kept, &works, opening_on, frame);
        log::info!("monitors {works:?}, frame {frame:?}, kept {kept:?}, opening at {place:?}");
        if let Some(p) = place {
            window.set_outer_position(PhysicalPosition::new(p.x, p.y));
            let _ = window.request_inner_size(PhysicalSize::new(p.w, p.h));
            self.normal = Some(WindowPlace {
                maximised: false,
                ..p
            });
        }

        let size = window.inner_size();
        let display = event_loop.owned_display_handle();
        match Renderer::start(
            window.clone(),
            || display.clone(),
            (size.width, size.height),
            &self.order,
        ) {
            Ok(mut renderer) => {
                window.set_title(&window_title(Some((
                    renderer.backend(),
                    renderer.adapter_name(),
                ))));
                renderer.render();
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
        window.set_visible(true);
        if place.is_some_and(|p| p.maximised) {
            window.set_maximized(true);
        }
        window.request_redraw();
        self.window = Some(window);
    }

    /// Notes the window's normal place after it moved or was resized.
    fn note_place(&mut self) {
        let Some(window) = &self.window else { return };
        let Ok(pos) = window.outer_position() else {
            return;
        };
        let size = window.inner_size();
        let minimised = window.is_minimized().unwrap_or(false);
        if let Some(p) = normal_place(
            (pos.x, pos.y),
            (size.width, size.height),
            minimised,
            window.is_maximized(),
        ) {
            self.normal = Some(p);
        }
    }

    /// Keeps the place for the next run, and closes.
    fn close(&mut self, event_loop: &ActiveEventLoop) {
        if let (Some(window), Some(normal)) = (&self.window, self.normal) {
            let place = WindowPlace {
                maximised: window.is_maximized(),
                ..normal
            };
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

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                log::debug!("close requested");
                self.close(event_loop);
            }
            WindowEvent::Resized(size) => {
                log::debug!("resized to {}x{}", size.width, size.height);
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize((size.width, size.height));
                    // drawn at once, at the new size: the old frame is never stretched to fit
                    renderer.render();
                }
                self.note_place();
            }
            WindowEvent::Moved(pos) => {
                log::debug!("moved to {},{}", pos.x, pos.y);
                self.note_place();
            }
            WindowEvent::RedrawRequested => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.render();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                log::debug!("scale factor now {scale_factor}");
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
            WindowEvent::Occluded(occluded) => log::debug!("occluded: {occluded}"),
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
