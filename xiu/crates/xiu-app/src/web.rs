//! Xiu in a browser (0.22.0): the same shell, drawn into the page's canvas (`<canvas id="xiu">`)
//! with WebGPU, or WebGL when the browser gives no WebGPU adapter, and its glyphs drawn by the
//! browser's own fonts. winit's web backend gives the keyboard, the wheel, resizes and the page's
//! scale (devicePixelRatio) as natively. The only JavaScript is wasm-bindgen's generated loader
//! that starts this module; everything the page does is Rust calling the browser through web-sys.
//!
//! Behind the text the scheme chosen moves (`crate::schemes`, `scheme set`; on and off as
//! `xiu_core::mystify` says): while it runs each presented frame asks for the next through
//! winit's redraw, which is the browser's requestAnimationFrame.
//!
//! Typed text, pastes and an input method's composition come through a textarea of Xiu's own
//! beside the canvas (`web_input.rs`), which holds the keyboard's focus.
//!
//! In the upper-left corner a circle shows or hides the shell's text (`xiu_core::overlay`,
//! 0.22.4): clicked, tapped, or by Ctrl+Shift+`. The text is hidden at start; while it is hidden
//! nothing typed reaches the shell, and the textarea is read-only, so it holds no text and no
//! on-screen keyboard opens for it. The page's state is not kept (a reload starts hidden again).
//!
//! Beside it the window's controls (`xiu_core::controls`, 2026-12-07): the blue square switches the
//! page to full screen and back, and is drawn as the restore mark while the page is full screen
//! (0.23.3); the triangle (minimise) and the X (close) are drawn hollow and do nothing, as a page
//! can do neither. The one under the mouse brightens where a press there acts. Until 2026-12-07
//! the triangle showed or hid Windows 11-style caption buttons drawn in the canvas's top-right
//! corner; they are gone.
//!
//! Full screen is the whole document's (`document.documentElement.requestFullscreen()`, read and
//! called from Rust, no JavaScript of Xiu's own), not the canvas's alone as winit's own full
//! screen makes it: the browser keeps the keyboard's focus only inside the full-screen element,
//! and Xiu's textarea, which takes what is typed, pasted and composed, is the canvas's sibling; in
//! the document's full screen it keeps the focus. Each member is the standard one, or WebKit's
//! prefixed one where a browser has only that (Safari before 16.4), as winit's own full screen
//! does; a request the browser refuses is logged (its promise is followed, never left an uncaught
//! rejection). Every change of full screen (the square, Esc, the browser's own) draws a frame
//! (`fullscreenchange`; a change that leaves the canvas's size alone brings no resize of its
//! own), and each frame reads it: the square is the restore mark while the page is full screen
//! (0.23.3, the user's pick 4).
//! Where a page may not go full screen (`document.fullscreenEnabled` is false: an iframe without
//! `allow="fullscreen"`, a browser with no full screen for a page), the square is drawn hollow and
//! does nothing, as the triangle and the X.
//!
//! `?backend=webgl` (or `webgpu`) in the address tries that renderer only, for checks;
//! `?animation=off` starts without the animation.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_futures::js_sys::{Function, Promise, Reflect};
use web_sys::{HtmlCanvasElement, HtmlTextAreaElement};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::{Window, WindowId};
use xiu_core::RenderBackend;
use xiu_core::backend::{BACKEND_QUERY, query_value, web_attempt_order};
use xiu_core::controls::{Action, DoubleClick, Host, Layout, Outcome, Pointer};
use xiu_core::frame::{FrameOutcome, Misses, Next};
use xiu_core::grid::cell_origin;
use xiu_core::mystify::{ANIMATION_QUERY, animation_from_query, keeps_drawing};
use xiu_core::overlay::{self, Follow};
use xiu_core::shell::{Effect, Platform, Shell, ShellInfo};
use xiu_core::title::{APP_TITLE, no_renderer_message};
use xiu_core::wake::{UserEvent, WakeSender};
use xiu_render::{Renderer, StartError};

use crate::input::{Wheel, ime, is_overlay_shortcut, pointer, shell_key, show_cursor};
use crate::keyboard::Route;
use crate::web_input::{self, Owner};
use crate::web_keyboard_settings::{SettingsEvent, WebKeyboardSettings};

/// The id of the page's canvas (index.html).
pub const CANVAS_ID: &str = "xiu";

/// The address's query parameter that sets how much is logged to the console.
pub const LOG_QUERY: &str = "log";

/// What `whoami` says in a browser: a page has no account of this computer.
pub const BROWSER_ACCOUNT: &str = "browser";

/// Starts Xiu in the page: called by `main` once the loader has instantiated the module.
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&format!("{APP_TITLE} stopped: {info}").into());
    }));
    // `?log=debug` (or trace, warn) in the address for a closer look; info unless said
    let level = page_query(LOG_QUERY)
        .and_then(|l| l.parse::<log::LevelFilter>().ok())
        .unwrap_or(log::LevelFilter::Info);
    let _ = log::set_logger(&CONSOLE).map(|()| log::set_max_level(level));
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(l) => l,
        Err(e) => {
            show_failure(&format!("{APP_TITLE} cannot start in this browser: {e}"));
            return;
        }
    };
    let order = web_attempt_order(page_query(BACKEND_QUERY).as_deref());
    log::info!(
        "{APP_TITLE} {} starting in the browser; renderers tried: {order:?}",
        env!("CARGO_PKG_VERSION")
    );
    let animation = animation_from_query(page_query(ANIMATION_QUERY).as_deref());
    let xiu = WebXiu::new(event_loop.create_proxy(), order, animation);
    event_loop.spawn_app(xiu);
}

/// A renderer starting (the browser answers its adapter and device later), and what came of it.
type Starting = Rc<RefCell<Option<Result<Renderer, StartError>>>>;
struct Deadline {
    at: u64,
    timer: i32,
    _callback: wasm_bindgen::closure::Closure<dyn FnMut()>,
}

struct WebXiu {
    events: WakeSender<EventLoopProxy<UserEvent>>,
    order: Vec<RenderBackend>,
    window: Option<Arc<Window>>,
    starting: Starting,
    renderer: Option<Renderer>,
    owner: Owner,
    settings: WebKeyboardSettings,
    saved_revision: u64,
    /// A single timer wakes a stationary page when a scan lease or layout trial expires.
    deadline: Option<Deadline>,
    misses: Misses,
    wheel: Wheel,
    modifiers: ModifiersState,
    failed: bool,
    /// Whether a frame was presented yet (logged once).
    presented: bool,
    /// Whether the animation starts on (`?animation=off`: not); the shell's `mystify` after.
    animation: bool,
    /// The page's clock (performance.now(), in milliseconds) when Xiu started.
    started: f64,
    /// Whether the browser says the canvas cannot be seen.
    occluded: bool,
    /// Xiu's textarea, and where it was last put (CSS pixels: left, top, height).
    input: Option<HtmlTextAreaElement>,
    placed: Option<(i64, i64, i64)>,
    /// The symbols: the pointer over them, a press or a touch that began on one, whether the page
    /// is full screen and whether it may go full screen at all.
    pointer: Pointer,
    /// The textarea, writable while the shell's text is shown and read-only while it is hidden.
    writable: Follow,
}

impl WebXiu {
    fn new(proxy: EventLoopProxy<UserEvent>, order: Vec<RenderBackend>, animation: bool) -> Self {
        WebXiu {
            events: WakeSender::new(proxy, |p, event| p.send_event(event).is_ok()),
            order,
            window: None,
            starting: Rc::new(RefCell::new(None)),
            renderer: None,
            owner: Owner::default(),
            settings: WebKeyboardSettings::default(),
            saved_revision: 0,
            deadline: None,
            misses: Misses::new(),
            wheel: Wheel::default(),
            modifiers: ModifiersState::empty(),
            failed: false,
            presented: false,
            animation,
            started: now_ms(),
            occluded: false,
            input: None,
            placed: None,
            pointer: Pointer::new(Layout::new(Host::Browser), DoubleClick::default()),
            writable: Follow::new(overlay::SHOWN_AT_START),
        }
    }

    /// Makes the window on the page's canvas and starts the renderer on it.
    fn open(&mut self, event_loop: &ActiveEventLoop) {
        let Some(canvas) = page_canvas() else {
            self.fail(&format!(
                "{APP_TITLE} finds no canvas#{CANVAS_ID} on this page."
            ));
            return;
        };
        let attributes = Window::default_attributes()
            .with_title(APP_TITLE)
            .with_canvas(Some(canvas.clone()));
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fail(&format!("{APP_TITLE} cannot use the page's canvas: {e}"));
                return;
            }
        };
        // typed text, pastes and compositions go to Xiu's textarea from the start: read-only
        // while the shell's text is hidden, as it is at start
        self.input = web_input::attach(&canvas, &self.owner, &window);
        self.settings.open(&window);
        if let Some(input) = &self.input {
            input.set_read_only(!overlay::SHOWN_AT_START);
        }
        if self.input.is_none() {
            log::warn!("no textarea for typing could be made: keys go to the canvas");
            let _ = canvas.focus();
        }
        // in or out of full screen, by the square, Esc or the browser: a frame is drawn for the
        // page as it is now (the square's restore mark)
        web_input::follow_full_screen(&window);
        let allowed = full_screen_allowed();
        if !allowed {
            log::info!("this page may not go full screen: the square is hollow");
        }
        self.pointer.set_maximise(allowed);
        let scale = window.scale_factor();
        self.pointer.set_scale(scale);
        let size = window.inner_size();
        let size = if size.width > 0 && size.height > 0 {
            (size.width, size.height)
        } else {
            // before the page's layout: the canvas's CSS size at the page's scale
            let at = |css: i32| ((f64::from(css.max(1))) * scale).round() as u32;
            (at(canvas.client_width()), at(canvas.client_height()))
        };
        self.pointer.set_size(size);
        let (order, slot, waker) = (
            self.order.clone(),
            self.starting.clone(),
            self.events.clone(),
        );
        wasm_bindgen_futures::spawn_local(async move {
            let started = Renderer::start_web(canvas, size, &order, scale).await;
            *slot.borrow_mut() = Some(started);
            waker.send(UserEvent::Wake);
        });
        self.window = Some(window);
    }

    /// Takes the renderer once it has started, and makes the shell (`backend` names it).
    fn take_renderer(&mut self) {
        if self.renderer.is_some() || self.failed {
            return;
        }
        let Some(started) = self.starting.borrow_mut().take() else {
            return;
        };
        match started {
            Ok(renderer) => {
                log::info!(
                    "drawing with {} on {:?}",
                    renderer.backend(),
                    renderer.adapter_name()
                );
                let mut shell = Shell::new(ShellInfo {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    renderer: renderer.backend().to_string(),
                    adapter: renderer.adapter_name().to_string(),
                    account: BROWSER_ACCOUNT.to_string(),
                    platform: Platform::Browser,
                });
                shell.set_animation(self.animation);
                // the schemes compiled in (crate::schemes): the first drawn until `scheme set`
                let schemes = crate::schemes::compiled();
                shell.set_schemes(&schemes.registry.names(), schemes.registry.default_name());
                *self.owner.shell.borrow_mut() = Some(shell);
                // the page's scale may have changed while the renderer was starting (a
                // ScaleFactorChanged then found no renderer): the text at the scale it is now
                let mut renderer = renderer;
                if let Some(window) = &self.window {
                    renderer.set_scale(window.scale_factor());
                }
                renderer.set_schemes(schemes);
                self.renderer = Some(renderer);
            }
            Err(e) => self.fail(&no_renderer_message(&e.failures)),
        }
    }

    fn fail(&mut self, diagnostic: &str) {
        log::error!("{}", diagnostic.replace('\n', " "));
        self.failed = true;
        self.renderer = None;
        // nothing is typed any more: the textarea goes, and with it the focus it held
        if let Some(input) = self.input.take() {
            input.remove();
        }
        self.owner.queue.borrow_mut().clear();
        show_failure(diagnostic);
    }

    fn preferences(&mut self) {
        let Some(window) = &self.window else { return };
        let mut keyboard = self.owner.keyboard.borrow_mut();
        if self.saved_revision != keyboard.revision() {
            self.saved_revision = keyboard.revision();
            self.settings.save(keyboard.saved(), window);
        }
        while let Some(event) = self.settings.take_event() {
            match event {
                SettingsEvent::Loaded(layout) => keyboard.restore(layout),
                SettingsEvent::Notice(text) => keyboard.notice(text),
            }
        }
    }

    fn arm_timer(&mut self) {
        let due = self.owner.keyboard.borrow().deadline();
        if due == self.deadline.as_ref().map(|d| d.at) {
            return;
        }
        let Some(page) = web_sys::window() else {
            return;
        };
        if let Some(previous) = self.deadline.take() {
            page.clear_timeout_with_handle(previous.timer);
        }
        if let (Some(due), Some(window)) = (due, self.window.clone()) {
            let keyboard = self.owner.keyboard.clone();
            let timer = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                keyboard.borrow_mut().tick(now_ms() as u64);
                window.request_redraw();
            });
            let delay = due.saturating_sub(now_ms() as u64) + 1;
            if let Ok(handle) = page.set_timeout_with_callback_and_timeout_and_arguments_0(
                timer.as_ref().unchecked_ref(),
                delay.min(i32::MAX as u64) as i32,
            ) {
                self.deadline = Some(Deadline {
                    at: due,
                    timer: handle,
                    _callback: timer,
                });
            }
        }
    }

    fn draw(&mut self) {
        self.take_renderer();
        let now = now_ms() as u64;
        if let Some(shell) = self.owner.shell.borrow_mut().as_mut() {
            let mut keys = self.owner.keyboard.borrow_mut();
            keys.tick(now);
            web_input::take(&self.owner.queue, shell, &mut keys, now);
        }
        self.preferences();
        self.arm_timer();
        let mut bound = self.owner.shell.borrow_mut();
        let (Some(window), Some(renderer), Some(shell)) =
            (&self.window, &mut self.renderer, bound.as_mut())
        else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        renderer.resize((size.width, size.height));
        // the symbols follow the canvas's size, and the page in or out of full screen (also left
        // by Esc, or by the browser): the square's restore mark while it is full screen
        let mut moved = self.pointer.set_size((size.width, size.height));
        let restore = self.pointer.set_restore(full_screen());
        moved.cursor = restore.cursor.or(moved.cursor);
        if restore.redraw {
            // the canvas moved under a still mouse (the tab strip and the toolbar gone or back),
            // and no pointer event says where it is now: nothing stays lit until it moves
            let forgot = self.pointer.forget_place();
            moved.cursor = forgot.cursor.or(moved.cursor);
        }
        show_cursor(window, moved);
        let (cols, rows) = renderer.grid();
        shell.resize(cols, rows);
        let overlay = shell.overlay();
        let writable = overlay && !self.owner.keyboard.borrow_mut().exclusive(now);
        follow(self.input.as_ref(), &mut self.writable, writable, false);
        let view = self.owner.keyboard.borrow_mut().view(shell, now);
        #[cfg(feature = "probe")]
        web_input::probe_drawn(overlay, view.rows.len(), view.cursor.is_some());
        // the textarea beside the cursor, for an input method's candidates
        if let (Some(input), Some(cursor)) = (&self.input, view.cursor) {
            let (cell, scale) = (renderer.cell(), window.scale_factor().max(0.1));
            let (x, y) = cell_origin(cursor.row, cursor.col, cell, renderer.margins());
            let css = |px: u32| (f64::from(px) / scale).round() as i64;
            let at = (css(x), css(y), css(cell.height));
            if self.placed != Some(at) {
                web_input::place(input, at.0 as f64, at.1 as f64, at.2 as f64);
                self.placed = Some(at);
            }
        }
        // the scheme the shell has chosen (`scheme set`), drawn from this frame on
        if let Some(name) = shell.scheme() {
            renderer.set_scheme(name);
        }
        let animation = shell
            .animation()
            .then(|| (now_ms() - self.started).max(0.0) / 1000.0);
        let outcome = renderer.render(&view, animation, self.pointer.chrome(overlay));
        log::debug!("a frame at {}x{}: {outcome:?}", size.width, size.height);
        if !self.presented && outcome == FrameOutcome::Presented {
            self.presented = true;
            log::info!(
                "the first frame is presented at {}x{}, a grid of {cols}x{rows}",
                size.width,
                size.height
            );
        }
        match self.misses.after(outcome) {
            Next::Nothing => {
                // the animation's next frame, at the browser's next animation frame
                let presented = outcome == FrameOutcome::Presented;
                if keeps_drawing(animation.is_some(), presented, !self.occluded) {
                    window.request_redraw();
                }
            }
            Next::WaitUntilVisible | Next::GiveUp => {}
            Next::Redraw => window.request_redraw(),
        }
    }

    /// Shows or hides the shell's text: a click or a tap on the circle, or the shortcut when the
    /// canvas has the keys (the textarea's comes through its queue). What the textarea queued
    /// before it is given to the shell first (`browser::give_then_toggle`: the pointer's events
    /// come at once, the textarea's wait for the next frame), and the textarea follows at once.
    fn toggle_overlay(&mut self) {
        let changed = web_input::toggle(&self.owner);
        let shown = self
            .owner
            .shell
            .borrow()
            .as_ref()
            .is_some_and(Shell::overlay);
        log::info!("the overlay is {}", if shown { "shown" } else { "hidden" });
        follow(self.input.as_ref(), &mut self.writable, shown, true);
        self.after(if changed {
            Effect::Redraw
        } else {
            Effect::None
        });
    }

    /// Acts on what the pointer did to the symbols: the cursor, a frame when the chrome looks
    /// different, and the action. The square switches full screen on or off; the triangle and the
    /// X do nothing in a browser, and a page is never moved or resized by its strip or its edges,
    /// so those never come.
    fn act(&mut self, outcome: Outcome) {
        let Some(window) = self.window.clone() else {
            return;
        };
        show_cursor(&window, outcome);
        if outcome.redraw {
            self.after(Effect::Redraw);
        }
        match outcome.action {
            None => {}
            Some(Action::Menu) => {
                if let Some(shell) = self.owner.shell.borrow_mut().as_mut() {
                    let mut keys = self.owner.keyboard.borrow_mut();
                    web_input::take(&self.owner.queue, shell, &mut keys, now_ms() as u64);
                    shell.set_preedit("");
                    keys.menu();
                }
                self.after(Effect::Redraw);
            }
            Some(Action::ToggleOverlay) => self.toggle_overlay(),
            Some(Action::MaximiseRestore) => {
                let full = full_screen();
                log::info!(
                    "{}",
                    if full {
                        "leaving full screen"
                    } else {
                        "full screen"
                    }
                );
                if let Err(e) = set_full_screen(!full) {
                    log::warn!(
                        "full screen {}: {e}",
                        if full { "not left" } else { "refused" }
                    );
                }
                self.after(Effect::Redraw);
            }
            Some(other) => log::debug!("{other:?}: not in a browser"),
        }
    }

    fn after(&mut self, effect: Effect) {
        if effect != Effect::None
            && let Some(window) = &self.window
        {
            self.misses.rearm();
            window.request_redraw();
        }
    }

    fn page_pointer(&mut self, event: &WindowEvent) -> bool {
        let Some(renderer) = &self.renderer else {
            return false;
        };
        let mut keyboard = self.owner.keyboard.borrow_mut();
        if !keyboard.page.active() {
            return false;
        }
        keyboard.pointer(now_ms() as u64, event, renderer.cell(), renderer.margins());
        true
    }
}

impl ApplicationHandler<UserEvent> for WebXiu {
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
        if self.window.is_none() && !self.failed {
            self.open(event_loop);
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) => {
                log::debug!("resized to {}x{}", size.width, size.height);
                // the canvas may have moved under a still mouse (full screen, the browser's own
                // F11): its place is forgotten until the next pointer event
                let forgot = self.pointer.forget_place();
                self.misses.rearm();
                if let Some(window) = &self.window {
                    show_cursor(window, forgot);
                    window.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_scale(scale_factor);
                }
                let outcome = self.pointer.set_scale(scale_factor);
                if let Some(window) = &self.window {
                    show_cursor(window, outcome);
                }
                self.after(Effect::Redraw);
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::Touch(_) => {
                if self.page_pointer(&event) {
                    self.after(Effect::Redraw);
                }
                let now = now_ms() - self.started;
                let Some(outcome) = pointer(&mut self.pointer, &event, now) else {
                    return;
                };
                self.act(outcome);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // A focused textarea has its own DOM listeners; only its canvas fallback
                // uses winit keys, so the same physical event cannot be routed twice.
                if self.input.is_some() {
                    return;
                }
                if event.state == ElementState::Pressed
                    && !self.owner.keyboard.borrow_mut().exclusive(now_ms() as u64)
                    && is_overlay_shortcut(event.physical_key, &event.logical_key, self.modifiers)
                {
                    if !event.repeat {
                        self.toggle_overlay();
                    }
                    return;
                }
                let now = now_ms() as u64;
                let effect = self
                    .owner
                    .shell
                    .borrow_mut()
                    .as_mut()
                    .map_or(Effect::None, |shell| {
                        let mut keyboard = self.owner.keyboard.borrow_mut();
                        let stroke = keyboard.winit_stroke(&event, self.modifiers, now);
                        match keyboard.route(shell, &stroke, now) {
                            Route::Taken(effect) => effect,
                            Route::Host if stroke.pressed => {
                                shell_key(&event.logical_key, event.text.as_deref(), self.modifiers)
                                    .map_or(Effect::None, |key| keyboard.editor(shell, key, now))
                            }
                            _ => Effect::None,
                        }
                    });
                self.after(effect);
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Ime(event) => {
                if self.input.is_some()
                    || self.owner.keyboard.borrow_mut().exclusive(now_ms() as u64)
                {
                    return;
                }
                let effect = self
                    .owner
                    .shell
                    .borrow_mut()
                    .as_mut()
                    .map_or(Effect::None, |s| ime(s, &event));
                self.after(effect);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.page_pointer(&event) {
                    self.after(Effect::Redraw);
                    return;
                }
                let row = self.renderer.as_ref().map_or(1, |r| r.cell().height);
                let rows = self.wheel.rows(delta, row);
                let effect = self
                    .owner
                    .shell
                    .borrow_mut()
                    .as_mut()
                    .map_or(Effect::None, |s| s.scroll_by(rows));
                self.after(effect);
            }
            WindowEvent::Focused(true) => self.after(Effect::Redraw),
            WindowEvent::Focused(false) if self.input.is_none() => {
                self.owner.keyboard.borrow_mut().dismiss();
                self.after(Effect::Redraw);
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    self.after(Effect::Redraw);
                }
            }
            _ => {}
        }
    }
}

/// The textarea follows the shell's text: read-only while it is hidden, so nothing gets into it
/// (keys still come, for the shortcut) and a phone's on-screen keyboard closes. Shown again by
/// the circle (`refocus`) while it has the focus, it is focused anew within that click or tap,
/// so a phone's keyboard can open at the tap that shows the text, not only at the next one.
fn follow(input: Option<&HtmlTextAreaElement>, writable: &mut Follow, shown: bool, refocus: bool) {
    let Some(input) = input else { return };
    let Some(shown) = writable.now(shown) else {
        return;
    };
    input.set_read_only(!shown);
    let focused = input
        .owner_document()
        .and_then(|d| d.active_element())
        .is_some_and(|e| e == ***input);
    if shown && refocus && focused {
        let _ = input.blur();
        let _ = input.focus();
    }
}

/// Each full-screen member by its standard name, then WebKit's prefixed one (Safari before 16.4
/// has only that), as winit's own full screen tries them.
const FULL_SCREEN_ELEMENT: [&str; 2] = ["fullscreenElement", "webkitFullscreenElement"];
const FULL_SCREEN_ENABLED: [&str; 2] = ["fullscreenEnabled", "webkitFullscreenEnabled"];
const REQUEST_FULL_SCREEN: [&str; 2] = ["requestFullscreen", "webkitRequestFullscreen"];
const EXIT_FULL_SCREEN: [&str; 2] = ["exitFullscreen", "webkitExitFullscreen"];

/// The first of `names` that `target` has (a member a browser lacks reads as undefined).
fn member(target: &JsValue, names: &[&str]) -> Option<JsValue> {
    names.iter().find_map(|name| {
        Reflect::get(target, &JsValue::from_str(name))
            .ok()
            .filter(|v| !v.is_undefined())
    })
}

/// Whether the page is full screen now: any element of it (Xiu makes it the whole document's;
/// a full screen made by the browser's F11 is the browser's own, not the page's, and is not).
fn full_screen() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| member(&d, &FULL_SCREEN_ELEMENT))
        .is_some_and(|e| !e.is_null())
}

/// Whether the page may go full screen at all (`document.fullscreenEnabled`; false, or missing,
/// in an iframe not allowed it and in a browser without full screen for a page).
fn full_screen_allowed() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| member(&d, &FULL_SCREEN_ENABLED))
        .is_some_and(|v| v.as_bool() == Some(true))
}

/// Calls `target`'s method (the first of `names` it has). The promise the standard one returns is
/// followed, and a refusal logged as `refused`: web-sys's own call drops it, and a refusal then
/// shows as an uncaught rejection. WebKit's prefixed one returns nothing.
fn call_full_screen(target: &JsValue, names: &[&str], refused: &'static str) -> Result<(), String> {
    let method = member(target, names)
        .and_then(|m| m.dyn_into::<Function>().ok())
        .ok_or("not in this browser")?;
    let returned = method.call0(target).map_err(|e| format!("{e:?}"))?;
    if let Ok(promise) = returned.dyn_into::<Promise>() {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = JsFuture::from(promise).await {
                log::warn!("{refused}: {e:?}");
            }
        });
    }
    Ok(())
}

/// Puts the whole document in full screen, the canvas and Xiu's textarea both in it (the
/// browser keeps the focus only inside the full-screen element), or takes it out.
fn set_full_screen(on: bool) -> Result<(), String> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    if on {
        let root = document.document_element().ok_or("no document element")?;
        call_full_screen(&root, &REQUEST_FULL_SCREEN, "full screen refused")
    } else if full_screen() {
        call_full_screen(&document, &EXIT_FULL_SCREEN, "full screen not left")
    } else {
        Ok(())
    }
}

/// The page's canvas for Xiu.
fn page_canvas() -> Option<HtmlCanvasElement> {
    web_sys::window()?
        .document()?
        .get_element_by_id(CANVAS_ID)?
        .dyn_into::<HtmlCanvasElement>()
        .ok()
}

/// The page's clock, in milliseconds (0 when the page gives none).
pub(crate) fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

/// One parameter of the page's address.
fn page_query(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    query_value(&search, name).map(str::to_string)
}

/// Shows why Xiu cannot run, in the page's own text in place of its canvas.
fn show_failure(text: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(message) = document.create_element("pre") else {
        return;
    };
    message.set_text_content(Some(text));
    message.set_class_name("xiu-failure");
    match document.get_element_by_id(CANVAS_ID) {
        Some(canvas) => {
            let _ = canvas.replace_with_with_node_1(&message);
        }
        None => {
            if let Some(body) = document.body() {
                let _ = body.append_child(&message);
            }
        }
    }
}

/// The time now in the logs' form, from the page's clock (performance's origin and its time since: below a
/// millisecond as far as the browser allows) and its local offset (Date's, minutes west of UTC).
fn page_stamp() -> String {
    let ms = web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.time_origin() + p.now())
        .unwrap_or_else(wasm_bindgen_futures::js_sys::Date::now);
    let west = wasm_bindgen_futures::js_sys::Date::new_0().get_timezone_offset();
    xiu_core::stamp::format((ms * 1000.0) as i64, -(west as i32) * 60)
}

/// The log, written to the browser's console.
struct ConsoleLog;

static CONSOLE: ConsoleLog = ConsoleLog;

impl log::Log for ConsoleLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // the logs' form (0.22.9): the page's local time with microseconds and its offset; a tab has no pid
        let text = format!(
            "{} [tab xiu] {}: {}",
            page_stamp(),
            record.level(),
            record.args()
        )
        .into();
        match record.level() {
            log::Level::Error => web_sys::console::error_1(&text),
            log::Level::Warn => web_sys::console::warn_1(&text),
            _ => web_sys::console::log_1(&text),
        }
    }

    fn flush(&self) {}
}
