//! Xiu's local window (O3·T5, 0.22.0): "Liminal 修", smaller than the screen, where it was last
//! left (or 2/3 of the work area, centred), drawn with Vulkan or else OpenGL; its surface shows
//! a native terminal tab or the root line shell. The tab starts on first show. Root stays
//! available through Ctrl+Tab and carries host notices. The window follows resizes and the
//! monitor's scale, and keeps its place for the next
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

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{Ime, KeyEvent, WindowEvent};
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
use xiu_core::menu::{self, Menu, MenuOutcome};
use xiu_core::mystify::keeps_drawing;
use xiu_core::overlay::{self, Follow};
use xiu_core::redact::ImeDescription;
use xiu_core::scene::Scene;
use xiu_core::shell::{Effect, Platform, Shell, ShellInfo};
use xiu_core::state::{PlaceStore, open_store, state_location};
use xiu_core::title::{APP_TITLE, no_renderer_message, tab_window_title, window_title};
use xiu_core::wake::{UserEvent, WakeSender};
use xiu_core::{Frame, Observed, PlaceTracker, RenderBackend, RevealPlan};
use xiu_pty::Size;
use xiu_render::fonts::system_glyphs;
use xiu_render::{CellLook, Renderer, TermExtras};
use xiu_term::keyboard::Activity;

use crate::input::{
    KeyContext, TabKey, Wheel, direction, ime, is_paste, pointer, route_tab_key, shell_key,
};
use crate::keyboard::{Keyboard, Route, Stroke};
use crate::tab::shutdown::{Budget, Sessions, Shutdown};
use crate::tab::{
    StartError, Starter, SystemStarter, Tab,
    io::{self, CloseAction, CloseTarget},
};
use crate::{account, monitors, notice, os};

#[path = "tab/widget_input.rs"]
mod widget_input;
use widget_input::{Owner, WidgetPointer};
mod copy;
mod scene_input;
use scene_input::{PresentedTab, SceneMotion};

/// The exit code when neither Vulkan nor OpenGL could draw.
pub const EXIT_NO_RENDERER: i32 = 2;
/// The exit code when the window could not be made at all.
pub const EXIT_NO_WINDOW: i32 = 3;
/// How soon the first frame is tried again while the window is still off the screen.
const FIRST_FRAME_RETRY: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Front {
    #[default]
    Root,
    Tab,
}

#[derive(Default)]
pub(crate) struct Surfaces {
    pub(crate) tab: Option<Tab>,
    pub(crate) front: Front,
    attempted: bool,
    sessions: Sessions,
    menu: Option<Menu>,
}

impl Surfaces {
    pub(crate) fn show<P: Clone + Send + Sync + 'static>(
        &mut self,
        shown: bool,
        size: Size,
        starter: &dyn Starter,
        wakes: WakeSender<P>,
        epoch: Instant,
        keyboard: &mut Keyboard,
    ) -> Result<(), StartError> {
        if shown && !self.attempted {
            self.attempted = true;
            let tab = Tab::start(1, size, starter, wakes, epoch, keyboard)?;
            self.sessions.register(tab.id, &tab.session);
            self.tab = Some(tab);
            self.front = Front::Tab;
        }
        Ok(())
    }

    pub(crate) fn restart<P: Send + Sync + 'static>(
        &mut self,
        size: Size,
        starter: &dyn Starter,
        wakes: WakeSender<P>,
    ) -> Result<(), StartError> {
        if let Some(tab) = &mut self.tab {
            tab.restart(size, starter, wakes)?;
            self.sessions.register(tab.id, &tab.session);
        }
        Ok(())
    }

    pub(crate) fn remove_tab(&mut self) {
        if let Some(tab) = self.tab.take() {
            self.sessions.remove(tab.id);
        }
    }

    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.tab.as_mut().filter(|t| t.id == id)
    }

    fn frame<R, P, O>(
        &mut self,
        shown: bool,
        focused: bool,
        now: u64,
        renderer: &mut R,
        prepare: impl FnOnce(&mut R, &xiu_term::Term, CellLook, &TermExtras<'_>) -> P,
        present: impl FnOnce(&mut R, P, &Self) -> O,
    ) -> FrameInput<O> {
        let Some(tab) = &mut self.tab else {
            return FrameInput::Root;
        };
        let id = tab.id;
        let mut hold = None;
        let frame = tab.state.with(|s| {
            let began = Instant::now();
            let modes = s.term.modes();
            let look = (!tab.io.held(now, modes.sync)).then_some(CellLook {
                identity: id,
                cursor_visible: modes.cursor_visible,
                blink_on: true,
            });
            match frame_input(shown, self.front, look) {
                FrameInput::Tab(look) => {
                    let extras = TermExtras {
                        focused,
                        scroll_top: s.scroll.anchor,
                        history_epoch: s.history_epoch,
                        new_output: s.scroll.new_output && !s.term.alt_screen(),
                        preedit: tab.preedit.as_ref().map_or("", |(text, _)| text.as_str()),
                    };
                    let prepared = prepare(renderer, &s.term, look, &extras);
                    hold = Some(began.elapsed());
                    FrameInput::Tab(prepared)
                }
                FrameInput::Root => FrameInput::Root,
                FrameInput::Hold => FrameInput::Hold,
            }
        });
        if let Some(hold) = hold {
            log::trace!("term.hold tab={id} ms={:.3}", hold.as_secs_f64() * 1000.0);
        }
        match frame {
            FrameInput::Tab(prepared) => {
                let began = Instant::now();
                let outcome = present(renderer, prepared, self);
                log::trace!(
                    "frame.present tab={id} ms={:.3}",
                    began.elapsed().as_secs_f64() * 1000.0
                );
                FrameInput::Tab(outcome)
            }
            FrameInput::Root => FrameInput::Root,
            FrameInput::Hold => FrameInput::Hold,
        }
    }
}

#[derive(Debug, PartialEq)]
enum FrameInput<T> {
    Root,
    Tab(T),
    Hold,
}

fn frame_input<T>(shown: bool, front: Front, tab: Option<T>) -> FrameInput<T> {
    if shown && front == Front::Tab {
        tab.map_or(FrameInput::Hold, FrameInput::Tab)
    } else {
        FrameInput::Root
    }
}

fn change_title(last: &mut String, title: String, set: impl FnOnce(&str)) {
    if *last != title {
        set(&title);
        *last = title;
    }
}

struct Xiu<P = EventLoopProxy<UserEvent>> {
    /// Workers clone this handle when their tab or command queue is attached.
    events: WakeSender<P>,
    store: Rc<dyn PlaceStore>,
    #[cfg(windows)]
    end_subclass: Option<os::EndSubclass>,
    #[cfg(windows)]
    end_complete: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(unix)]
    shutdown: Option<Shutdown>,
    order: Vec<RenderBackend>,
    window: Option<Arc<Window>>,
    clipboard: copy::Clipboard,
    renderer: Option<Renderer>,
    scene: Scene,
    motion: SceneMotion,
    /// Which tab, if any, owns the renderer's last presented grid.
    presented_tab: Option<PresentedTab>,
    /// The place to keep, followed as the window moves, resizes, maximises and minimises.
    tracker: Rc<Cell<PlaceTracker>>,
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
    surfaces: Surfaces,
    focused: bool,
    composing: bool,
    discard_ime_commit: bool,
    /// Physical presses captured through release. A widget ticket allows its
    /// navigation to repeat in that widget; a one-shot shortcut has no ticket.
    chrome_keys: HashMap<String, Option<(Owner, u64)>>,
    last_title: String,
    keyboard: Keyboard,
    wheel: Wheel,
    horizontal_wheel: Wheel,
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
    widget_pointer: WidgetPointer,
    /// The input method, allowed while the shell's text is shown and off while it is hidden.
    ime: Follow,
    /// The refresh rate the schemes were last told, and whether a drawn frame asks again
    /// (0.22.8: a Wayland surface names its monitor only once it is on the screen).
    refresh: crate::schemes::RefreshAsk,
}

impl<P: Clone + Send + Sync + 'static> Xiu<P> {
    fn new(
        events: WakeSender<P>,
        store: Box<dyn PlaceStore>,
        order: Vec<RenderBackend>,
        animation: bool,
    ) -> Self {
        Xiu {
            events,
            store: Rc::from(store),
            #[cfg(windows)]
            end_subclass: None,
            #[cfg(windows)]
            end_complete: Arc::default(),
            #[cfg(unix)]
            shutdown: None,
            order,
            window: None,
            clipboard: copy::Clipboard::default(),
            renderer: None,
            scene: Scene::default(),
            motion: SceneMotion::default(),
            presented_tab: None,
            tracker: Rc::default(),
            plan: RevealPlan::new(false, false),
            cloaked: false,
            revealed: false,
            first: FirstFrame::new(),
            first_retry_at: None,
            misses: Misses::new(),
            shell: None,
            surfaces: Surfaces::default(),
            focused: false,
            composing: false,
            discard_ime_commit: false,
            chrome_keys: HashMap::new(),
            last_title: APP_TITLE.into(),
            keyboard: Keyboard::default(),
            wheel: Wheel::default(),
            horizontal_wheel: Wheel::default(),
            modifiers: ModifiersState::empty(),
            exit_code: 0,
            animation,
            started: Instant::now(),
            occluded: false,
            pointer: Pointer::new(Layout::new(Host::Native), os::double_click()),
            widget_pointer: WidgetPointer::default(),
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
        #[cfg(windows)]
        self.end_subclass.take();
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
        self.tracker.set(PlaceTracker::new(place));
        #[cfg(windows)]
        {
            let sessions = self.surfaces.sessions.clone();
            let store = self.store.clone();
            let tracker = self.tracker.clone();
            let wakes = self.events.clone();
            let complete = self.end_complete.clone();
            let started = Cell::new(false);
            match os::EndSubclass::install(&window, move || {
                if started.replace(true) {
                    return;
                }
                let clock = Instant::now();
                let mut plan = Shutdown::start(&sessions, Budget::Windows, Duration::ZERO, || {
                    save_placement(&*store, tracker.get());
                });
                while let Some(at) = plan.tick(clock.elapsed()) {
                    std::thread::sleep(at.saturating_sub(clock.elapsed()));
                }
                complete.store(true, std::sync::atomic::Ordering::Release);
                wakes.send(UserEvent::EndSession);
            }) {
                Ok(hook) => self.end_subclass = Some(hook),
                Err(_) => log::warn!("end-session: window hook unavailable"),
            }
        }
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
                change_title(
                    &mut self.last_title,
                    window_title(Some((renderer.backend(), renderer.adapter_name()))),
                    |title| window.set_title(title),
                );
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
        self.focused = window.has_focus();
        self.window = Some(window);
        self.tell_refresh();
        self.try_first_frame(event_loop);
    }

    /// Root's grid and scheme follow every frame, even while its editor is in the background.
    fn size_root(&mut self) {
        let (Some(renderer), Some(shell)) = (&mut self.renderer, &mut self.shell) else {
            return;
        };
        let (cols, rows) = renderer.grid();
        shell.resize(cols, rows);
        if let Some(name) = shell.scheme() {
            renderer.set_scheme(name);
        }
    }

    /// The animation's time now, in seconds, while the shell has it on.
    fn animation_time(&self) -> Option<f64> {
        let on = self.shell.as_ref().is_some_and(Shell::animation);
        on.then(|| self.started.elapsed().as_secs_f64())
    }

    /// Tells the input method where the cursor is, so its candidates open beside it.
    fn place_ime(&self, cursor: Option<xiu_core::shell::Cursor>) {
        let (Some(window), Some(renderer), Some(cursor)) = (&self.window, &self.renderer, cursor)
        else {
            return;
        };
        let Some((camera, grid)) = renderer.last_presented() else {
            return;
        };
        let cell = grid.cell;
        let origin = cell_origin(cursor.row, cursor.col, cell, grid.margins);
        let size = (cell.width * cursor.width as u32, cell.height);
        let Some(((x, y), (right, bottom))) = camera.project_area(origin, size) else {
            return;
        };
        window.set_ime_cursor_area(
            PhysicalPosition::new(x.floor(), y.floor()),
            PhysicalSize::new(right.ceil() - x.floor(), bottom.ceil() - y.floor()),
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
        let (layout, exclusive, _) = self.key_state(now);
        if !self.shown() || self.surfaces.owner().is_some() || self.keyboard.page.active() {
            self.cancel_pointer();
        }
        let shown = self.shown()
            && self.surfaces.owner().is_none()
            && (!self.tab_visible() || self.focused)
            && !exclusive
            && layout == xiu_term::layout::Layout::System;
        if !shown {
            self.cancel_composition();
        }
        if let Some(window) = &self.window
            && let Some(allowed) = self.ime.now(shown)
        {
            window.set_ime_allowed(allowed);
        }
    }

    fn shown(&self) -> bool {
        self.shell.as_ref().is_some_and(Shell::overlay)
    }

    fn tab_visible(&self) -> bool {
        self.surfaces.front == Front::Tab && self.shown()
    }

    fn size(&self) -> Option<Size> {
        let r = self.renderer.as_ref()?;
        let window = self.window.as_ref()?;
        let size = window.inner_size();
        if !should_draw(
            (size.width, size.height),
            window.is_minimized().unwrap_or(false),
        ) {
            return None;
        }
        Some(io::grid_size(
            (size.width, size.height),
            r.cell(),
            r.margins(),
        ))
    }

    fn resize_tab(&mut self, size: Option<Size>) {
        if let (Some(size), Some(tab)) = (size, &mut self.surfaces.tab) {
            tab.resize(self.started.elapsed().as_millis() as u64, size);
        }
    }

    fn sync_surfaces(&mut self) {
        if !self.surfaces.attempted
            && let Some(size) = self.size()
            && let Err(e) = self.surfaces.show(
                self.shown(),
                size,
                &SystemStarter,
                self.events.clone(),
                self.started,
                &mut self.keyboard,
            )
        {
            self.tell_in_root(&[e.notice()]);
        }
        self.reveal_close_notice();
        self.transfer_owner();
        self.update_title();
        self.follow_overlay();
    }

    fn reveal_close_notice(&mut self) -> bool {
        if self
            .surfaces
            .tab
            .as_mut()
            .is_some_and(Tab::take_close_notice)
        {
            self.surfaces.menu = None;
            self.surfaces.front = Front::Tab;
            self.widget_pointer = WidgetPointer::default();
            self.cancel_composition();
            return true;
        }
        false
    }

    fn transfer_owner(&mut self) {
        let active = self.tab_visible();
        if let Some(tab) = &self.surfaces.tab
            && tab
                .state
                .with(|s| self.keyboard.transfer_owner(&mut s.term, active))
        {
            self.cancel_pointer();
            self.cancel_composition();
        }
    }

    fn cancel_composition(&mut self) {
        if let Some(tab) = &mut self.surfaces.tab {
            tab.preedit = None;
        }
        if std::mem::take(&mut self.composing) {
            self.discard_ime_commit = true;
            if let Some(shell) = &mut self.shell {
                shell.set_preedit("");
            }
            if let Some(window) = &self.window
                && self.ime.now(false).is_some()
            {
                window.set_ime_allowed(false);
            }
        }
    }

    fn key_state(&mut self, now: u64) -> (xiu_term::layout::Layout, bool, bool) {
        if self.tab_visible()
            && let Some(tab) = &self.surfaces.tab
        {
            return tab.state.with(|s| {
                (
                    s.term.keyboard_layout(now),
                    s.term.keyboard_activity(now) != Activity::Idle,
                    s.term.alt_screen(),
                )
            });
        }
        (
            self.keyboard.layout(now),
            self.keyboard.exclusive(now),
            false,
        )
    }

    fn update_title(&mut self) {
        let (Some(window), Some(renderer)) = (&self.window, &self.renderer) else {
            return;
        };
        let title = match (self.surfaces.front, &self.surfaces.tab) {
            (Front::Tab, Some(tab)) => tab_window_title(Some(&tab.title), &tab.profile),
            _ => window_title(Some((renderer.backend(), renderer.adapter_name()))),
        };
        change_title(&mut self.last_title, title, |title| window.set_title(title));
    }

    fn tell_in_root(&mut self, lines: &[String]) {
        self.surfaces.front = Front::Root;
        self.transfer_owner();
        self.keyboard.dismiss();
        if let Some(shell) = &mut self.shell {
            shell.scroll_by(-(shell.scrolled() as isize));
        }
        self.keyboard.root_notice(lines);
        self.update_title();
        self.follow_overlay();
        if self.shown()
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    /// Acts on what the pointer did to the symbols, the top strip or the border: the cursor, a
    /// frame when the chrome looks different, and the action: the circle's, or the triangle's, the
    /// square's and the X's (minimise, maximise or restore, close).
    fn act(&mut self, event_loop: &ActiveEventLoop, outcome: Outcome) {
        let Some(window) = self.window.clone() else {
            return;
        };
        self.update_pointer_icon();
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
                self.open_menu();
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
                self.sync_surfaces();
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
        if self.size().is_none() {
            self.first_retry_at = None;
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        self.size_root();
        let Some(shell) = &self.shell else { return };
        let view = self
            .keyboard
            .view(shell, self.started.elapsed().as_millis() as u64);
        let animation = self.animation_time();
        let pose = self.scene_pose();
        let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return;
        };
        let overlay = self.shell.as_ref().is_none_or(Shell::overlay);
        renderer.set_scene(pose, true);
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
        self.resize_tab(self.size());
        self.size_root();
        self.follow_overlay();
        let animation = self.animation_time();
        let chrome = self
            .pointer
            .chrome(self.shell.as_ref().is_none_or(Shell::overlay));
        let shown = self.shown();
        let now = self.started.elapsed().as_millis() as u64;
        let pose = self.scene_pose();
        let renderer = self.renderer.as_mut().unwrap();
        renderer.set_scene(pose, self.motion.refresh);
        let frame = self.surfaces.frame(
            shown,
            self.focused,
            now,
            renderer,
            |renderer, term, look, extras| {
                let view = PresentedTab::new(look.identity, term, extras);
                (
                    renderer.prepare_term(term, look, extras),
                    view.cursor(term),
                    view,
                )
            },
            |renderer, (prepared, cursor, view), surfaces| {
                let outcome = surfaces.draw_chrome(
                    renderer,
                    &mut self.widget_pointer,
                    now,
                    |renderer, widgets| {
                        renderer.present_prepared(prepared, animation, chrome, widgets)
                    },
                );
                (cursor, outcome, view)
            },
        );
        let (outcome, cursor, tab_view) = match frame {
            FrameInput::Root => {
                let Some(shell) = &self.shell else { return };
                let view = self.keyboard.view(shell, now);
                let outcome = self.surfaces.draw_chrome(
                    renderer,
                    &mut self.widget_pointer,
                    now,
                    |renderer, widgets| {
                        renderer.render_with_widgets(&view, animation, chrome, widgets)
                    },
                );
                (outcome, view.cursor, None)
            }
            FrameInput::Tab((cursor, outcome, view)) => (outcome, cursor, Some(view)),
            FrameInput::Hold => return,
        };
        if outcome == FrameOutcome::Presented {
            self.place_ime(cursor);
        }
        if self.refresh.after_frame() {
            self.ask_refresh();
        }
        self.scene_frame_done(outcome, tab_view);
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
        let mut tracker = self.tracker.get();
        tracker.observe(Observed {
            position: (pos.x, pos.y),
            size: (size.width, size.height),
            minimised: window.is_minimized().unwrap_or(false),
            maximised: os::is_maximised(window),
            scale: window.scale_factor(),
        });
        self.tracker.set(tracker);
    }

    fn close(&mut self, event_loop: &ActiveEventLoop) {
        self.ask_close(event_loop, CloseTarget::Window);
    }

    fn ask_close(&mut self, event_loop: &ActiveEventLoop, target: CloseTarget) {
        let now = self.started.elapsed().as_millis() as u64;
        self.surfaces.menu = None;
        let action = self
            .surfaces
            .tab
            .as_mut()
            .map_or(CloseAction::Finish(target), |tab| {
                tab.request_close(now, target)
            });
        match action {
            CloseAction::Wait => {
                if target == CloseTarget::Tab
                    && self
                        .surfaces
                        .tab
                        .as_ref()
                        .is_some_and(|t| t.widget.is_some())
                {
                    self.surfaces.front = Front::Tab;
                }
                self.after(event_loop, Effect::Redraw);
            }
            CloseAction::Finish(target) => self.finish_close(event_loop, target),
        }
    }

    fn finish_close(&mut self, event_loop: &ActiveEventLoop, target: CloseTarget) {
        self.surfaces.front = Front::Root;
        self.transfer_owner();
        self.surfaces.remove_tab();
        if target == CloseTarget::Tab {
            if let Some(shell) = &mut self.shell {
                shell.set_overlay(true);
            }
            self.after(event_loop, Effect::Redraw);
            return;
        }
        save_placement(&*self.store, self.tracker.get());
        #[cfg(windows)]
        self.end_subclass.take();
        self.renderer = None;
        self.window = None;
        event_loop.exit();
    }

    fn focus_lost(&mut self) {
        self.focused = false;
        self.cancel_pointer();
        self.surfaces.menu = None;
        self.widget_pointer = WidgetPointer::default();
        self.cancel_composition();
        self.chrome_keys.clear();
        self.keyboard.focus_lost(&mut self.modifiers);
        if self.surfaces.front == Front::Tab
            && let Some(tab) = &mut self.surfaces.tab
        {
            tab.state.with(|s| s.term.keyboard_release());
            tab.focus(false);
        }
    }

    fn ime_event(&mut self, event: Ime) -> Effect {
        if self.surfaces.owner().is_some() {
            return Effect::None;
        }
        let description = match &event {
            Ime::Enabled => ImeDescription::Enabled,
            Ime::Preedit(text, cursor) => ImeDescription::preedit(text, *cursor),
            Ime::Commit(text) => ImeDescription::commit(text),
            Ime::Disabled => ImeDescription::Disabled,
        };
        log::debug!("ime {description}");
        match &event {
            Ime::Preedit(text, _) => {
                self.composing = !text.is_empty();
                if self.composing {
                    self.discard_ime_commit = false;
                }
            }
            Ime::Commit(_) => {
                self.composing = false;
                if std::mem::take(&mut self.discard_ime_commit) {
                    return Effect::None;
                }
            }
            Ime::Enabled | Ime::Disabled => {
                self.composing = false;
                self.discard_ime_commit = false;
            }
        }
        if self.tab_visible() {
            if let Some(tab) = &mut self.surfaces.tab {
                match event {
                    Ime::Preedit(text, range) if tab.accepts_input() && !text.is_empty() => {
                        tab.preedit = Some((text, range));
                    }
                    Ime::Commit(text) => {
                        tab.preedit = None;
                        tab.ime_commit(&text);
                    }
                    _ => tab.preedit = None,
                }
            }
            Effect::Redraw
        } else {
            self.shell
                .as_mut()
                .map_or(Effect::None, |shell| ime(shell, &event))
        }
    }

    /// Returns true when Enter requests a fresh session for an ended tab.
    fn program_stroke(&mut self, now: u64, stroke: &Stroke) -> bool {
        let Some(tab) = &mut self.surfaces.tab else {
            return false;
        };
        let enter = matches!(stroke.code.as_str(), "Enter" | "NumpadEnter");
        if self.composing && enter {
            return false;
        }
        if tab.ended() {
            return enter && stroke.pressed && !stroke.repeat;
        }
        tab.program_key(now, &stroke.raw());
        false
    }

    fn tab_wake(&mut self, id: u64) -> Option<CloseTarget> {
        let now = self.started.elapsed().as_millis() as u64;
        let visible = self.tab_visible();
        let tab = self.surfaces.get_mut(id)?;
        let update = tab.take_wake(now);
        tab.observe_foreground(now, false);
        let expired = tab.poll_io(now, true);
        if update.bell
            && tab.ring_bell(now, self.focused)
            && let Some(window) = &self.window
        {
            os::bell_attention(window);
        }
        if let Some(target) = tab.finish_close(now, update.close_ack) {
            return Some(target);
        }
        let redraw = tab.take_chrome_dirty() || (visible && (expired || !tab.held(now)));
        self.check_mouse_owner();
        if self.reveal_close_notice() {
            self.transfer_owner();
        }
        if !update.notices.is_empty() {
            self.tell_in_root(&update.notices);
        }
        self.update_title();
        self.follow_overlay();
        if redraw && let Some(window) = &self.window {
            window.request_redraw();
        }
        None
    }

    fn route_stroke(&mut self, stroke: &Stroke, exclusive: bool, alternate: bool) -> TabKey {
        let widget = self.surfaces.widget_ticket();
        if stroke.repeat {
            if self
                .chrome_keys
                .get(&stroke.code)
                .is_some_and(|owner| owner.is_none() || *owner != widget)
            {
                return TabKey::Consumed;
            }
        } else if self.chrome_keys.remove(&stroke.code).is_some() && !stroke.pressed {
            return TabKey::Consumed;
        }
        let ctx = KeyContext {
            shown: self.shown(),
            tab_exists: self.surfaces.tab.as_ref().is_some_and(|tab| !tab.failed),
            tab_front: self.surfaces.front == Front::Tab,
            page: self.keyboard.page.active(),
            confirm_close: self.surfaces.tab.is_some(),
            exclusive,
            alternate,
            platform: crate::input::Platform::native(),
        };
        let route = self.surfaces.widget_route(stroke, ctx).unwrap_or_else(|| {
            route_tab_key(stroke, ctx, || {
                self.surfaces
                    .tab
                    .as_ref()
                    .is_some_and(|tab| tab.state.with(|s| s.term.selection().is_some()))
            })
        });
        if stroke.pressed
            && !stroke.repeat
            && (widget.is_some()
                || matches!(route, TabKey::Copy | TabKey::Paste | TabKey::ResetScene))
        {
            let repeat_in = if route == TabKey::Widget {
                widget
            } else {
                None
            };
            self.chrome_keys.insert(stroke.code.clone(), repeat_in);
        }
        route
    }

    fn paste_in_tab(&mut self, now: u64, text: &str) {
        if let Some(tab) = &mut self.surfaces.tab {
            tab.paste(now, text);
        }
    }

    fn switch_surface(&mut self) {
        self.surfaces.menu = None;
        self.surfaces.front = match self.surfaces.front {
            Front::Root => Front::Tab,
            Front::Tab => Front::Root,
        };
        self.widget_pointer.layout = None;
        self.transfer_owner();
    }

    fn open_menu(&mut self) {
        if self.surfaces.owner().is_none() {
            self.cancel_pointer();
            self.surfaces.menu = Some(menu::window_menu());
            self.widget_pointer.layout = None;
            self.cancel_composition();
        }
    }

    fn dispatch_widget(&mut self, event_loop: &ActiveEventLoop, now: u64, outcome: MenuOutcome) {
        if self.surfaces.owner() == Some(Owner::Menu)
            && let MenuOutcome::Activate(choice) = outcome
        {
            self.widget_pointer.layout = None;
            if choice == menu::Action::Help {
                if let Some(menu) = &mut self.surfaces.menu {
                    menu.open_child(crate::keyboard::help_menu(
                        xiu_core::shell::Platform::Native,
                    ));
                }
                return;
            }
            self.surfaces.menu = None;
            match choice {
                menu::Action::Root => {
                    if !self.shown() {
                        self.toggle_overlay(event_loop);
                    }
                    self.surfaces.front = Front::Root;
                    self.transfer_owner();
                }
                menu::Action::ToggleText => self.toggle_overlay(event_loop),
                menu::Action::CloseWindow => self.close(event_loop),
                _ => {}
            }
        } else {
            self.answer_widget(now, outcome);
        }
    }

    fn answer_widget(&mut self, now: u64, outcome: MenuOutcome) {
        match (self.surfaces.owner(), outcome) {
            (Some(Owner::Window | Owner::Tab), MenuOutcome::Activate(action)) => {
                if action == menu::Action::AllowKeyboard
                    && !(self.focused
                        && self.tab_visible()
                        && self.widget_pointer.shows_keyboard(&self.surfaces))
                {
                    return;
                }
                if let Some(tab) = &mut self.surfaces.tab {
                    tab.answer_widget(now, action);
                }
            }
            (Some(Owner::Menu), MenuOutcome::Back) => self.surfaces.menu = None,
            _ => {}
        }
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, event: KeyEvent) {
        let now = self.started.elapsed().as_millis() as u64;
        if self.tab_visible()
            && let Some(tab) = &mut self.surfaces.tab
        {
            tab.observe_foreground(now, true);
        }
        let (layout, exclusive, alternate) = self.key_state(now);
        if exclusive {
            self.cancel_composition();
        }
        let stroke = self
            .keyboard
            .stroke_for_layout(&event, self.modifiers, layout);
        match self.route_stroke(&stroke, exclusive, alternate) {
            TabKey::ResetScene => self.reset_scene_key(),
            TabKey::Toggle => self.toggle_overlay(event_loop),
            TabKey::Switch => {
                self.switch_surface();
                self.after(event_loop, Effect::Redraw);
            }
            TabKey::Close => {
                let target = match self.surfaces.owner() {
                    Some(Owner::Window | Owner::Menu) => CloseTarget::Window,
                    _ => CloseTarget::Tab,
                };
                self.ask_close(event_loop, target);
            }
            TabKey::Paste => {
                if let Some(text) = self.clipboard.text() {
                    self.paste_in_tab(now, &text);
                    self.after(event_loop, Effect::Redraw);
                }
            }
            TabKey::Widget => {
                let outcome = self.surfaces.widget_key(&stroke);
                self.dispatch_widget(event_loop, now, outcome);
                self.after(event_loop, Effect::Redraw);
            }
            TabKey::InterruptPaste => {
                if let Some(tab) = &mut self.surfaces.tab {
                    tab.interrupt(now);
                }
                self.after(event_loop, Effect::Redraw);
            }
            TabKey::Copy => self.copy_selection(),
            TabKey::Consumed => {}
            TabKey::Scroll(motion) => {
                if let Some(tab) = &mut self.surfaces.tab {
                    tab.scroll(motion);
                }
                self.after(event_loop, Effect::Redraw);
            }
            TabKey::Program => {
                if self.program_stroke(now, &stroke)
                    && let Some(size) = self.size()
                {
                    if let Err(e) = self
                        .surfaces
                        .restart(size, &SystemStarter, self.events.clone())
                    {
                        self.tell_in_root(&[e.notice()]);
                    }
                    self.after(event_loop, Effect::Redraw);
                }
            }
            TabKey::Page | TabKey::Root => {
                let Some(shell) = &mut self.shell else { return };
                let effect = match self.keyboard.route(shell, &stroke, now) {
                    Route::Taken(effect) => effect,
                    _ if !stroke.pressed => return,
                    route
                        if matches!(route, Route::Paste)
                            || is_paste(&event.logical_key, event.physical_key, self.modifiers) =>
                    {
                        self.clipboard
                            .text()
                            .map_or(Effect::None, |text| self.keyboard.paste(shell, &text, now))
                    }
                    _ => shell_key(&event.logical_key, event.text.as_deref(), self.modifiers)
                        // R6 hook (begin)
                        .map_or(Effect::None, |k| {
                            commands::key(&mut self.keyboard, shell, k, now)
                        }),
                };
                self.after(event_loop, effect);
            }
        }
    }
}

fn save_placement(store: &dyn PlaceStore, tracker: PlaceTracker) {
    if let Some(place) = tracker.to_keep() {
        match store.save(&place) {
            Ok(()) => log::info!("kept the window place {place:?}"),
            Err(e) => log::warn!("the window place could not be kept: {e}"),
        }
    }
}

#[path = "commands.rs"]
mod commands;

impl ApplicationHandler<UserEvent> for Xiu {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        #[cfg(unix)]
        if self.shutdown.is_some() {
            return;
        }
        match event {
            UserEvent::EndSession => {
                #[cfg(windows)]
                if self.end_complete.load(std::sync::atomic::Ordering::Acquire) {
                    event_loop.exit();
                }
                #[cfg(unix)]
                {
                    self.shutdown = Some(Shutdown::start(
                        &self.surfaces.sessions,
                        Budget::Sigterm,
                        self.started.elapsed(),
                        || save_placement(&*self.store, self.tracker.get()),
                    ));
                }
            }
            other => commands::event(self, event_loop, other),
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        commands::stop();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        commands::resume(self, event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(unix)]
        if let Some(plan) = &mut self.shutdown {
            match plan.tick(self.started.elapsed()) {
                Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(self.started + at)),
                None => event_loop.exit(),
            }
            return;
        }
        commands::sync(self);
        // R6 hook (end)
        if self.window.is_some()
            && !self.revealed
            && self.exit_code == 0
            && retry_due(Instant::now(), self.first_retry_at)
        {
            self.try_first_frame(event_loop);
        }
        if self.revealed {
            let now = self.started.elapsed().as_millis() as u64;
            let mut redraw = self.keyboard.tick(now);
            redraw |= self.motion.tick(now);
            let mut deadline = [self.keyboard.deadline(), self.motion.wheel_idle]
                .into_iter()
                .flatten()
                .min();
            let visible = self.tab_visible();
            if let Some(tab) = &mut self.surfaces.tab {
                if let Some(target) = tab.finish_close(now, false) {
                    self.finish_close(event_loop, target);
                    return;
                }
                let changed = tab.poll_io(now, false);
                let (tick, keyboard_at) = tab.state.with(|s| {
                    (
                        s.term.keyboard_tick(now).is_some(),
                        s.term.keyboard_deadline(),
                    )
                });
                redraw |= visible && (changed || tick);
                redraw |= tab.poll_left_behind(now);
                redraw |= tab.take_chrome_dirty();
                deadline = [
                    deadline,
                    keyboard_at,
                    tab.io_deadline(),
                    tab.left_behind_deadline(),
                ]
                .into_iter()
                .flatten()
                .min();
            }
            if redraw {
                self.after(event_loop, Effect::Redraw);
            }
            event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, |ms| {
                ControlFlow::WaitUntil(self.started + Duration::from_millis(ms))
            }));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        #[cfg(unix)]
        if self.shutdown.is_some() {
            return;
        }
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
                self.resize_tab(self.size());
                // the border follows the edges; maximised, there is none
                if let Some(window) = self.window.clone() {
                    let now = window.inner_size();
                    self.pointer.set_size((now.width, now.height));
                    self.pointer.set_restore(os::is_maximised(&window));
                    self.update_pointer_icon();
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
                self.resize_tab(self.size());
                self.pointer.set_scale(scale_factor);
                self.update_pointer_icon();
                if let Some(window) = &self.window {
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
                self.focus_lost();
                self.after(event_loop, Effect::Redraw);
            }
            WindowEvent::Focused(true) => {
                self.focused = true;
                self.follow_overlay();
                if self.surfaces.front == Front::Tab
                    && let Some(tab) = &mut self.surfaces.tab
                {
                    tab.focus(true);
                }
                self.after(event_loop, Effect::Redraw);
            }
            WindowEvent::KeyboardInput { event, .. } => self.key(event_loop, event),
            WindowEvent::ModifiersChanged(m) => {
                log::debug!("modifiers {:?}", m.state());
                self.set_modifiers(m.state());
            }
            WindowEvent::Ime(event) => {
                let now = self.started.elapsed().as_millis() as u64;
                let (layout, exclusive, _) = self.key_state(now);
                if !self.shown() || exclusive || layout != xiu_term::layout::Layout::System {
                    return;
                }
                let effect = self.ime_event(event);
                self.after(event_loop, effect);
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::Touch(_) => {
                log::debug!("pointer {event:?}");
                let now = self.started.elapsed().as_secs_f64() * 1000.0;
                if let Some(outcome) =
                    self.widget_pointer
                        .event(&mut self.surfaces, self.pointer.layout(), &event)
                {
                    self.cancel_pointer();
                    self.dispatch_widget(event_loop, now as u64, outcome);
                    self.after(event_loop, Effect::Redraw);
                    return;
                }
                if self.surfaces.owner().is_none()
                    && self.keyboard.page.active()
                    && let Some(r) = &self.renderer
                {
                    self.keyboard
                        .pointer(now as u64, &event, r.cell(), r.margins());
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
                let outcome = pointer(&mut self.pointer, &event, now);
                self.scene_pointer(
                    &event,
                    self.renderer.as_ref().and_then(Renderer::last_presented),
                    now as u64,
                );
                if let Some(outcome) = outcome {
                    self.act(event_loop, outcome);
                }
            }
            WindowEvent::CursorEntered { .. } => log::debug!("pointer entered"),
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if self.surfaces.owner().is_some() {
                    return;
                }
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
                if self.tab_visible() {
                    self.tab_wheel(delta);
                    self.after(event_loop, Effect::Redraw);
                    return;
                }
                let Some((camera, grid)) =
                    self.renderer.as_ref().and_then(Renderer::last_presented)
                else {
                    return;
                };
                if self.hit(Some((camera, grid))).is_none() {
                    return;
                }
                let row = grid.cell.height;
                if self.scene_wheel(delta, row, false, self.started.elapsed().as_millis() as u64) {
                    return;
                }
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

/// When run() began: the first frame's line says the time since (0.22.9).
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Opens the window, the animation behind the text on or off, and runs until it is closed; the
/// process's exit code.
pub fn run(animation: bool) -> i32 {
    let _ = STARTED.set(Instant::now());
    let location = state_location(|k| std::env::var_os(k));
    log::info!("{APP_TITLE} {} starting", env!("CARGO_PKG_VERSION"));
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
    let events = WakeSender::new(event_loop.create_proxy(), |p, event| {
        p.send_event(event).is_ok()
    });
    #[cfg(unix)]
    let _sigterm = os::sigterm::install(events.clone()).map_err(|_| {
        log::warn!("end-session: signal bridge unavailable");
    });
    let mut xiu = Xiu::new(events, store, order, animation);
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tab::tests::Harness;
    use std::sync::mpsc::Receiver;
    use xiu_core::menu;
    use xiu_pty::lifecycle::Kind;
    use xiu_term::layout::Layout as KeyLayout;

    pub(super) fn ui(tab: Tab) -> Xiu<()> {
        let mut x = Xiu::new(
            WakeSender::new((), |_, _| true),
            open_store(None),
            vec![],
            false,
        );
        let mut shell = Shell::new(ShellInfo {
            version: String::new(),
            renderer: String::new(),
            adapter: String::new(),
            account: String::new(),
            platform: Platform::Native,
        });
        shell.set_overlay(true);
        shell.resize(120, 20);
        x.shell = Some(shell);
        x.focused = true;
        x.surfaces = Surfaces {
            attempted: true,
            front: Front::Tab,
            tab: Some(tab),
            menu: None,
            sessions: Sessions::default(),
        };
        x.transfer_owner();
        x
    }

    pub(super) fn stroke(code: &str, logical: &str) -> Stroke {
        Stroke {
            code: code.into(),
            scan: None,
            logical: logical.into(),
            text: None,
            pressed: true,
            repeat: false,
            mods: ModifiersState::empty(),
            altgr: false,
            caps: false,
            numlock: None,
        }
    }

    /// Exercise the same native composition and logging path as WindowEvent::Ime
    /// before returning the channel-backed tab to the capture-logger test.
    pub(crate) fn receive_preedit(tab: Tab, value: &str) -> Tab {
        let mut x = ui(tab);
        x.ime_event(Ime::Preedit(value.to_owned(), None));
        let tab = x.surfaces.tab.take().unwrap();
        assert_eq!(tab.preedit.as_ref().unwrap().0, value);
        tab
    }

    #[test]
    fn escaping_menu_restores_the_key_owner_on_either_surface() {
        let mut x = ui(Harness::new(Kind::Linux).tab);
        for (front, expected) in [(Front::Tab, TabKey::Program), (Front::Root, TabKey::Root)] {
            x.surfaces.front = front;
            x.transfer_owner();
            x.open_menu();
            assert_eq!(x.surfaces.owner(), Some(Owner::Menu));
            let key = stroke("KeyA", "a");
            assert_eq!(x.route_stroke(&key, false, false), TabKey::Widget);
            let outcome = x.surfaces.widget_key(&stroke("Escape", "Escape"));
            x.answer_widget(1, outcome);
            assert_eq!(x.surfaces.owner(), None);
            assert_eq!(x.surfaces.front, front);
            assert_eq!(x.route_stroke(&key, false, false), expected);
        }
    }

    pub(super) fn recv<T>(rx: &Receiver<T>) -> T {
        rx.recv_timeout(Duration::from_secs(4))
            .expect("stand-in event")
    }

    #[test]
    fn the_frame_uses_only_the_visible_surface_and_the_tabs_cursor_and_id() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        for front in [Front::Root, Front::Tab] {
            assert_eq!(frame_input(false, front, Some(())), FrameInput::<()>::Root);
        }
        assert_eq!(
            frame_input(true, Front::Root, Some(())),
            FrameInput::<()>::Root
        );
        for (bytes, expected) in [
            (
                b"first".as_slice(),
                FrameInput::Tab(CellLook {
                    identity: 1,
                    cursor_visible: true,
                    blink_on: true,
                }),
            ),
            (
                b"\x1b[?25l",
                FrameInput::Tab(CellLook {
                    identity: 1,
                    cursor_visible: false,
                    blink_on: true,
                }),
            ),
            (b"\x1b[?2026h", FrameInput::Hold),
        ] {
            h.output.send(bytes.to_vec()).unwrap();
            recv(&h.wakes);
            x.tab_wake(1);
            let frame = x.surfaces.frame(
                x.shown(),
                x.focused,
                0,
                &mut (),
                |_, _, look, _| look,
                |_, look, _| look,
            );
            assert_eq!(frame, expected);
        }
    }

    #[test]
    fn the_reader_enters_between_locked_prepare_and_surface_acquire() {
        use std::sync::mpsc;
        use xiu_core::frame::{Acquired, FrameSurface, present};

        struct Surface(Vec<&'static str>);
        impl FrameSurface for Surface {
            type Texture = ();
            fn acquire(&mut self) -> Acquired<()> {
                self.0.push("surface acquired");
                Acquired::Ready(())
            }
            fn reconfigure(&mut self) {
                unreachable!();
            }
            fn draw(&mut self, _: ()) {
                self.0.push("presented");
            }
        }

        let h = Harness::new(Kind::Linux);
        let lock = h.tab.state.clone();
        let mut x = ui(h.tab);
        let mut surface = Surface(Vec::new());
        let frame = x.surfaces.frame(
            true,
            true,
            0,
            &mut surface,
            |surface, term, _, _| {
                surface.0.push("lock taken");
                let cursor = term.cursor().col;
                surface.0.push("prepared");
                cursor
            },
            |surface, prepared, _| {
                let (tx, rx) = mpsc::channel();
                let reader = std::thread::spawn(move || {
                    lock.with_fair(|s| {
                        s.term.advance(b"x");
                        let _ = tx.send(s.term.cursor().col);
                    })
                });
                let new_cursor = recv(&rx);
                reader.join().unwrap();
                assert_eq!(new_cursor, prepared + 1);
                surface.0.push("lock released to reader");
                present(surface)
            },
        );
        assert_eq!(frame, FrameInput::Tab(FrameOutcome::Presented));
        assert_eq!(
            surface.0,
            [
                "lock taken",
                "prepared",
                "lock released to reader",
                "surface acquired",
                "presented"
            ]
        );
    }

    #[test]
    fn window_focus_loss_releases_a_tab_dead_key_and_dismisses_the_keyboard_page() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        x.surfaces
            .tab
            .as_ref()
            .unwrap()
            .state
            .with(|s| s.term.keyboard_restore(KeyLayout::UsInternational));
        x.program_stroke(0, &stroke("Quote", "'"));
        x.keyboard.menu();
        x.modifiers = ModifiersState::SHIFT;
        x.focus_lost();
        assert!(!x.keyboard.page.active());
        assert!(x.modifiers.is_empty());
        x.program_stroke(1, &stroke("KeyE", "e"));
        assert_eq!(recv(&h.writes), b"e");
    }

    #[test]
    fn preedit_and_its_enter_send_only_the_commit_then_enter_works_again() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        let enter = stroke("Enter", "Enter");
        x.ime_event(Ime::Preedit("word".into(), Some((4, 4))));
        assert_eq!(
            x.surfaces.tab.as_ref().unwrap().preedit.as_ref(),
            Some(&("word".to_owned(), Some((4, 4))))
        );
        x.program_stroke(0, &enter);
        assert!(h.writes.try_recv().is_err());
        x.ime_event(Ime::Preedit(String::new(), None));
        x.ime_event(Ime::Commit("語".into()));
        assert_eq!(recv(&h.writes), "語".as_bytes());
        assert!(x.surfaces.tab.as_ref().unwrap().preedit.is_none());
        x.program_stroke(1, &enter);
        assert_eq!(recv(&h.writes), b"\r");
    }

    #[test]
    fn preedit_leaves_the_tab_on_disable_switch_blur_commit_and_exit() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        for edge in ["disable", "switch", "blur", "commit", "exit"] {
            x.focused = true;
            x.ime_event(Ime::Preedit("候".into(), Some((0, 3))));
            let frame = x.surfaces.frame(
                true,
                false,
                0,
                &mut (),
                |_, _, _, extras| (extras.preedit.to_owned(), extras.focused),
                |_, view, _| view,
            );
            assert_eq!(frame, FrameInput::Tab(("候".into(), false)));
            match edge {
                "disable" => {
                    x.ime_event(Ime::Disabled);
                }
                "switch" => {
                    x.switch_surface();
                    x.switch_surface();
                }
                "blur" => x.focus_lost(),
                "commit" => {
                    x.ime_event(Ime::Commit("定".into()));
                    assert_eq!(recv(&h.writes), "定".as_bytes());
                }
                _ => {
                    h.exit.send(xiu_pty::Ended::Exit(0)).unwrap();
                    recv(&h.wakes);
                    x.tab_wake(1);
                }
            }
            assert!(x.surfaces.tab.as_ref().unwrap().preedit.is_none(), "{edge}");
        }
        assert!(h.writes.try_recv().is_err());
    }

    #[test]
    fn a_scroll_chord_moves_the_view_and_only_admitted_input_returns_it_to_bottom() {
        use crate::tab::scroll::Motion;
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        h.output.send(b"history\r\n".repeat(50)).unwrap();
        recv(&h.wakes);
        x.tab_wake(1);
        let mut up = stroke("ArrowUp", "ArrowUp");
        up.mods = ModifiersState::CONTROL | ModifiersState::SHIFT;
        assert_eq!(
            x.route_stroke(&up, false, false),
            TabKey::Scroll(Motion::Lines(1))
        );
        let t = x.surfaces.tab.as_mut().unwrap();
        t.scroll(Motion::Lines(1));
        assert!(t.state.with(|s| s.scroll.anchor.is_some()));
        let mut key = stroke("KeyA", "a");
        key.text = Some("a".into());
        x.program_stroke(2, &key);
        assert_eq!(recv(&h.writes), b"a");
        let t = x.surfaces.tab.as_mut().unwrap();
        assert!(t.state.with(|s| s.scroll.anchor.is_none()));
        t.scroll(Motion::Top);
        t.paste(3, "one\ntwo");
        assert!(t.state.with(|s| s.scroll.anchor.is_some()));
        t.answer_widget(4, menu::Action::Paste);
        assert!(t.state.with(|s| s.scroll.anchor.is_none()));
        assert_eq!(recv(&h.writes), b"one\rtwo");
    }

    #[test]
    fn a_write_failure_brings_the_notice_to_root_only_on_its_own_wake() {
        let h = Harness::new(Kind::Linux);
        drop(h.writes); // The stand-in writer returns BrokenPipe.
        let mut x = ui(h.tab);
        x.ime_event(Ime::Commit("sample".into()));
        recv(&h.wakes);
        x.tab_wake(2);
        assert_eq!(x.surfaces.front, Front::Tab);
        x.tab_wake(1);
        assert_eq!(x.surfaces.front, Front::Root);
        x.focus_lost();
        let view = x.keyboard.view(x.shell.as_ref().unwrap(), 2);
        assert_eq!(
            view.rows
                .iter()
                .filter(|r| r.text.contains("writer failed"))
                .count(),
            1
        );
    }

    #[test]
    fn a_transferred_composition_cannot_commit_into_root() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        x.ime_event(Ime::Preedit("old".into(), None));
        x.tell_in_root(&["notice".into()]);
        x.ime_event(Ime::Preedit(String::new(), None));
        x.ime_event(Ime::Commit("old".into()));
        assert_eq!(x.shell.as_ref().unwrap().input().0, "");
        x.ime_event(Ime::Preedit("new".into(), None));
        x.ime_event(Ime::Commit("new".into()));
        assert_eq!(x.shell.as_ref().unwrap().input().0, "new");
    }

    #[test]
    fn a_refused_paste_cannot_repeat_into_the_line_shell() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        let mut insert = stroke("Insert", "Insert");
        insert.mods = ModifiersState::SHIFT;
        assert_eq!(x.route_stroke(&insert, false, false), TabKey::Paste);
        x.paste_in_tab(0, "exit\n");
        assert_eq!(x.surfaces.front, Front::Tab);
        assert!(x.surfaces.widget().is_some());
        insert.repeat = true;
        assert_eq!(x.route_stroke(&insert, false, false), TabKey::Consumed);
        insert.repeat = false;
        insert.pressed = false;
        assert_eq!(x.route_stroke(&insert, false, false), TabKey::Consumed);
        insert.pressed = true;
        assert_eq!(x.route_stroke(&insert, false, false), TabKey::Paste);
    }

    #[test]
    fn repeated_titles_do_not_call_the_window() {
        let mut last = APP_TITLE.to_string();
        let mut calls = vec![];
        for name in [APP_TITLE, "one", "one", "two"] {
            change_title(&mut last, name.into(), |value| calls.push(value.to_owned()));
        }
        assert_eq!(calls, ["one", "two"]);
    }

    #[test]
    fn a_close_failure_over_root_reveals_the_tabs_notice_once_even_when_hidden() {
        for on_worker_wake in [false, true] {
            let h = Harness::new(Kind::Linux);
            let mut x = ui(h.tab);
            x.switch_surface();
            assert_eq!(x.surfaces.front, Front::Root);
            x.shell.as_mut().unwrap().set_overlay(false);
            let tab = x.surfaces.tab.as_mut().unwrap();
            *h.running.lock().unwrap() = None;
            tab.request_close(0, CloseTarget::Window);
            assert_eq!(x.surfaces.owner(), Some(Owner::Window));
            x.surfaces
                .tab
                .as_mut()
                .unwrap()
                .show_close_error("The tab could not close.".into());
            if on_worker_wake {
                x.tab_wake(1);
            } else {
                // Both the X and the widget answer redraw via sync_surfaces.
                x.sync_surfaces();
            }
            assert!(!x.shown());
            assert_eq!(x.surfaces.front, Front::Tab);
            assert_eq!(x.surfaces.owner(), Some(Owner::Tab));
            assert_eq!(
                x.route_stroke(&stroke("Enter", "Enter"), false, false),
                TabKey::Widget
            );
            x.switch_surface();
            x.sync_surfaces();
            assert_eq!(x.surfaces.front, Front::Root);
            assert!(x.surfaces.owner().is_none());
        }
    }

    #[test]
    fn a_dismissed_widget_owns_every_held_key_until_its_physical_release() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        for menu in [false, true] {
            if menu {
                x.open_menu();
            } else {
                x.paste_in_tab(0, "one\ntwo");
            }
            let mut held = vec![stroke("KeyA", "a"), stroke("ArrowDown", "ArrowDown")];
            for key in &held {
                assert_eq!(x.route_stroke(key, false, false), TabKey::Widget);
                assert_eq!(x.surfaces.widget_key(key), MenuOutcome::Stay);
            }
            held[1].repeat = true;
            assert_eq!(x.route_stroke(&held[1], false, false), TabKey::Widget);
            assert_eq!(x.surfaces.widget_key(&held[1]), MenuOutcome::Stay);
            if menu {
                let escape = stroke("Escape", "Escape");
                assert_eq!(x.route_stroke(&escape, false, false), TabKey::Widget);
                let outcome = x.surfaces.widget_key(&escape);
                x.answer_widget(1, outcome);
                held.push(escape);
            } else {
                // The pointer's Cancel has no keyboard release of its own.
                x.answer_widget(1, MenuOutcome::Activate(menu::Action::Cancel));
            }
            assert!(x.surfaces.owner().is_none());
            for mut key in held {
                key.repeat = true;
                assert_eq!(x.route_stroke(&key, false, false), TabKey::Consumed);
                key.repeat = false;
                key.pressed = false;
                assert_eq!(x.route_stroke(&key, false, false), TabKey::Consumed);
                key.pressed = true;
                assert_eq!(x.route_stroke(&key, false, false), TabKey::Program);
            }
        }
        assert!(h.writes.try_recv().is_err());
    }

    #[test]
    fn a_hidden_paste_question_takes_enter_and_releases_no_program_keys() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        x.paste_in_tab(0, "alpha\nbeta");
        x.shell.as_mut().unwrap().set_overlay(false);
        x.focus_lost();
        let enter = stroke("Enter", "Enter");
        assert_eq!(x.route_stroke(&enter, true, false), TabKey::Widget);
        assert_eq!(x.ime_event(Ime::Commit("x".into())), Effect::None);
        let answer = x.surfaces.widget_key(&enter);
        assert_eq!(answer, MenuOutcome::Activate(menu::Action::Cancel));
        x.answer_widget(2, answer);
        assert!(x.surfaces.owner().is_none());
        assert!(h.writes.try_recv().is_err());
        assert_eq!(x.surfaces.front, Front::Tab);
    }

    #[test]
    fn overlay_switch_close_and_paste_chords_follow_the_questions_scope() {
        let h = Harness::new(Kind::Linux);
        *h.running.lock().unwrap() = None;
        let mut x = ui(h.tab);
        let chord = |code, name, mods| Stroke {
            mods,
            ..stroke(code, name)
        };
        let ctrl = ModifiersState::CONTROL;
        let both = ctrl | ModifiersState::SHIFT;
        let overlay = chord("Backquote", "`", both);
        let switch = chord("Tab", "Tab", ctrl);
        let prev = chord("Tab", "Tab", both);
        let close = chord("KeyW", "W", both);
        let paste = chord("KeyV", "V", both);
        let other = stroke("KeyA", "a");
        x.paste_in_tab(0, "old\nline");
        assert_eq!(x.route_stroke(&paste, false, false), TabKey::Paste);
        x.paste_in_tab(1, "replacement\nline");
        assert!(
            x.surfaces
                .widget()
                .unwrap()
                .title_lines
                .iter()
                .any(|l| l == "replacement")
        );
        for scope in [Owner::Tab, Owner::Window] {
            let target = if scope == Owner::Tab {
                CloseTarget::Tab
            } else {
                CloseTarget::Window
            };
            let t = x.surfaces.tab.as_mut().unwrap();
            t.request_close(2, target);
            let question = t.widget.clone().unwrap();
            t.request_close(3, CloseTarget::Tab);
            assert_eq!(t.widget.as_ref(), Some(&question));
            assert_eq!(x.surfaces.owner(), Some(scope));
            for (key, want) in [
                (&overlay, TabKey::Toggle),
                (&prev, TabKey::Switch),
                (&switch, TabKey::Switch),
                (&close, TabKey::Close),
                (&paste, TabKey::Widget),
                (&other, TabKey::Widget),
            ] {
                assert_eq!(x.route_stroke(key, true, false), want);
            }
            x.switch_surface();
            assert_eq!(
                x.surfaces.owner(),
                (scope == Owner::Window).then_some(scope)
            );
            x.switch_surface();
            assert_eq!(x.surfaces.owner(), Some(scope));
        }
        x.answer_widget(4, MenuOutcome::Activate(menu::Action::Cancel));
        let plain = || Menu::new(menu::Identity::Menu, vec![], vec![], 0);
        x.surfaces.menu = Some(plain());
        assert_eq!(x.route_stroke(&paste, false, false), TabKey::Widget);
        x.switch_surface();
        assert!(x.surfaces.menu.is_none());
        x.surfaces.menu = Some(plain());
        x.focus_lost();
        assert!(x.surfaces.menu.is_none());
        assert!(h.writes.try_recv().is_err());
        assert_eq!(h.forced.load(std::sync::atomic::Ordering::SeqCst), 0);
        x.surfaces.tab = None;
        x.surfaces.menu = Some(plain());
        assert_eq!(x.route_stroke(&switch, false, false), TabKey::Widget);
    }

    #[test]
    fn a_keyboard_grant_needs_the_current_question_drawn_in_full() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        let request = |x: &mut Xiu<()>, op: &str| {
            h.output
                .send(format!("\x1b]20463;xiu-keyboard;1;{op}\x07").into_bytes())
                .unwrap();
            recv(&h.wakes);
            x.tab_wake(1);
            let menu = x.surfaces.widget().unwrap();
            assert_eq!(
                menu.identity,
                menu::Identity::Reserved(menu::Reserved::Keyboard)
            );
            assert_eq!(menu.items[menu.focus].action, menu::Action::Cancel);
        };
        let draw = |x: &mut Xiu<()>, viewport| {
            let layout = menu::layout(
                x.surfaces.widget().unwrap(),
                viewport,
                xiu_core::grid::CellSize {
                    width: 8,
                    height: 16,
                },
                1.0,
                menu::Anchor::Center,
                |_| 1,
            );
            x.widget_pointer.presented(&x.surfaces, Some(layout));
        };
        let allow = MenuOutcome::Activate(menu::Action::AllowKeyboard);
        request(&mut x, "scan");
        x.answer_widget(1, allow);
        assert!(x.surfaces.widget().is_some());
        draw(&mut x, (80, 40));
        x.answer_widget(2, allow);
        assert!(x.surfaces.widget().is_some());
        draw(&mut x, (480, 240));
        // A replacement with the same words needs its own presented frame.
        let up = stroke("ArrowUp", "ArrowUp");
        assert_eq!(x.route_stroke(&up, false, false), TabKey::Widget);
        assert_eq!(x.surfaces.widget_key(&up), MenuOutcome::Stay);
        request(&mut x, "scan");
        let repeated = Stroke { repeat: true, ..up };
        assert_eq!(x.route_stroke(&repeated, false, false), TabKey::Consumed);
        let released = Stroke {
            repeat: false,
            pressed: false,
            ..repeated
        };
        assert_eq!(x.route_stroke(&released, false, false), TabKey::Consumed);
        x.answer_widget(3, allow);
        assert!(x.surfaces.widget().is_some());
        draw(&mut x, (480, 240));
        request(&mut x, "set;german");
        x.answer_widget(3, allow);
        assert_eq!(x.key_state(3).0, KeyLayout::System);
        assert!(h.writes.try_recv().is_err());
        draw(&mut x, (480, 240));
        let enter = stroke("Enter", "Enter");
        let decline = x.surfaces.widget_key(&enter);
        assert_eq!(decline, MenuOutcome::Activate(menu::Action::Cancel));
        x.answer_widget(4, decline);
        assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 error "));
        assert_eq!(x.key_state(4).0, KeyLayout::System);

        request(&mut x, "scan");
        assert!(!x.key_state(5).1);
        draw(&mut x, (480, 240));
        assert_eq!(
            x.surfaces.widget_key(&stroke("ArrowUp", "ArrowUp")),
            MenuOutcome::Stay
        );
        assert_eq!(x.route_stroke(&enter, false, false), TabKey::Widget);
        let selected = x.surfaces.widget_key(&enter);
        assert_eq!(selected, allow);
        x.answer_widget(5, selected);
        assert!(recv(&h.writes).starts_with(b"#xiu-keyboard-v1 scan "));
        assert!(x.key_state(6).1);
        let release = Stroke {
            pressed: false,
            ..enter
        };
        assert_eq!(x.route_stroke(&release, true, false), TabKey::Consumed);
        assert!(h.writes.try_recv().is_err());
    }

    #[test]
    fn a_click_consents_only_to_the_paste_visible_when_the_press_began() {
        use winit::event::{DeviceId, ElementState, MouseButton};
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        x.paste_in_tab(0, "old\nline");
        let layout = menu::layout(
            x.surfaces.widget().unwrap(),
            (400, 264),
            xiu_core::grid::CellSize {
                width: 8,
                height: 16,
            },
            1.0,
            menu::Anchor::Center,
            |c| xiu_term::width::Widths::default().width(c),
        );
        let row = layout.rows[0];
        x.widget_pointer.point = Some((row.x as f64 + 1., row.y as f64 + 1.));
        x.widget_pointer
            .presented(&x.surfaces, Some(layout.clone()));
        let click = |x: &mut Xiu<()>, state| {
            x.widget_pointer.event(
                &mut x.surfaces,
                x.pointer.layout(),
                &WindowEvent::MouseInput {
                    device_id: DeviceId::dummy(),
                    button: MouseButton::Left,
                    state,
                },
            )
        };
        assert_eq!(
            click(&mut x, ElementState::Pressed),
            Some(MenuOutcome::Stay)
        );
        x.paste_in_tab(1, "new\nline");
        x.widget_pointer.presented(&x.surfaces, Some(layout));
        assert_eq!(
            click(&mut x, ElementState::Released),
            Some(MenuOutcome::Stay)
        );
        assert_eq!(
            click(&mut x, ElementState::Pressed),
            Some(MenuOutcome::Stay)
        );
        let pick = click(&mut x, ElementState::Released).unwrap();
        assert_eq!(pick, MenuOutcome::Activate(menu::Action::Paste));
        x.answer_widget(2, pick);
        assert_eq!(recv(&h.writes), b"new\rline");
    }

    #[test]
    fn hiding_transfers_input_to_root_but_the_tab_keeps_its_new_grid() {
        let h = Harness::new(Kind::Linux);
        let mut x = ui(h.tab);
        let key = stroke("KeyA", "a");
        x.shell.as_mut().unwrap().set_overlay(false);
        x.sync_surfaces();
        x.resize_tab(Some(Size::cells(59, 12)));
        let tab = x.surfaces.tab.as_ref().unwrap();
        tab.state.with(|s| {
            assert_eq!((s.term.cols(), s.term.rows()), (59, 12));
            assert!(s.term.pty_key(1, &key.raw()).is_empty());
        });
        x.shell.as_mut().unwrap().set_overlay(true);
        x.sync_surfaces();
        assert_eq!(
            x.surfaces
                .tab
                .unwrap()
                .state
                .with(|s| s.term.pty_key(2, &key.raw())),
            b"a"
        );
    }
}
