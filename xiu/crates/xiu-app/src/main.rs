//! liminal-xiu: Liminal Xiu, "Liminal 修" (O3·T5, 0.22.0). With no argument it opens its window,
//! a text shell drawn with Vulkan or else OpenGL; `--version` and `--help` print to the terminal
//! it was started from and end; `--snapshot FILE.png` draws the shell off-screen into a PNG.
//! Built for wasm32 the same shell runs in a browser's canvas (`web.rs`), drawn with WebGPU or
//! else WebGL.
//!
//! A release build on Windows is a GUI program: no console window opens with it, and it prints
//! through the console of the terminal it was started from (`console.rs`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod input;
mod keyboard;
mod keyboard_page;
mod schemes;
#[cfg(any(test, target_arch = "wasm32"))]
mod web_keyboard_settings;
#[cfg(any(test, target_arch = "wasm32"))]
mod web_keys;

#[cfg(not(target_arch = "wasm32"))]
mod account;
#[cfg(not(target_arch = "wasm32"))]
mod console;
#[cfg(not(target_arch = "wasm32"))]
mod monitors;
#[cfg(not(target_arch = "wasm32"))]
mod notice;
#[cfg(not(target_arch = "wasm32"))]
mod os;
#[cfg(not(target_arch = "wasm32"))]
mod page;
#[cfg(not(target_arch = "wasm32"))]
mod snapshot;
#[cfg(not(target_arch = "wasm32"))]
mod tab;
#[cfg(not(target_arch = "wasm32"))]
mod window;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_input;

/// The exit code of a command line that cannot be read.
#[cfg(not(target_arch = "wasm32"))]
const EXIT_USAGE: i32 = 64;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    #[cfg(windows)]
    let dll_directories = xiu_pty::windows::default_dll_directories();
    xiu_core::Deployment::current();

    use xiu_core::cli::{Command, help_text, parse, version_line};

    let init = |level| {
        init_log(level);
        #[cfg(windows)]
        log::info!("SetDefaultDllDirectories: {dll_directories}");
    };
    let version = env!("CARGO_PKG_VERSION");
    let command = parse(std::env::args().skip(1));
    if !matches!(command, Ok(Command::Window { .. })) {
        // what is printed reaches the terminal Xiu was started from
        console::attach_to_terminal();
    }
    let code = match command {
        Ok(Command::Version) => {
            console::say(&version_line(version));
            0
        }
        Ok(Command::Help) => {
            console::say(&help_text(version));
            0
        }
        Ok(Command::Snapshot(args)) => {
            // quiet: what went wrong, not the Vulkan loader's notes on this machine's layers
            // the snapshot's own time (xiu_core::timed, at info) shown among the warnings
            init("warn,wgpu_hal::vulkan::instance=error,xiu_core::timed=info");
            snapshot::run(&args)
        }
        Ok(Command::Window { animation, page }) => {
            init("info");
            match page.as_deref().map(page::load).transpose() {
                Ok(source) => {
                    if let Some(source) = source {
                        xiu_render::page::open_at_start(source);
                    }
                    window::run(animation)
                }
                Err(why) => {
                    console::attach_to_terminal();
                    console::complain(&format!("liminal-xiu: {why}"));
                    1
                }
            }
        }
        Err(why) => {
            console::complain(&format!("liminal-xiu: {why}"));
            EXIT_USAGE
        }
    };
    if code != 0 {
        std::process::exit(code);
    }
}

/// Logs to standard error at `level` unless RUST_LOG says otherwise, each line in the logs' form (0.22.9):
/// `2026-12-04T00:49:16.123456-08:00 [pid 1234 xiu] INFO target: message` (xiu_core::stamp).
#[cfg(not(target_arch = "wasm32"))]
fn init_log(level: &str) {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(level))
        .format(|buf, record| xiu_core::stamp::write_record(buf, "xiu", record))
        .init();
}

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

/// web_input.rs is built for wasm32 only, and the repo runs no test in a browser: what its
/// listeners are declared to receive is pinned here by its source, natively (0.22.3). A listener
/// typed as InputEvent drops a script's plain `input` Event (0.22.2's form-fill bug), so every
/// textarea event is received as a DOM `Event`, an `input` is read by `dyn_ref` (a plain one as
/// no InputEvent), a `change` as nobody's input, and a composition's start with what the
/// textarea holds.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod web_input_source {
    const SOURCE: &str = include_str!("web_input.rs");

    #[test]
    fn every_textarea_event_is_received_as_a_plain_event() {
        assert!(SOURCE.contains("\"input\",\r\n") || SOURCE.contains("\"input\",\n"));
        assert!(SOURCE.contains("\"change\","));
        assert!(SOURCE.contains("for name in EVENTS {"));
        assert!(SOURCE.contains("move |event: Event| {"));
        assert!(SOURCE.contains(
            "fn listen(target: &web_sys::EventTarget, name: &str, act: impl FnMut(Event) + 'static)"
        ));
        assert!(SOURCE.contains("\"input\" => {"));
        // a change is read as nobody's input, and a blur and the take's timer are listened to
        assert!(SOURCE.contains("\"change\" => state.on(TextareaEvent::Change),"));
        // what the textarea holds is read at a composition's start, a beforeinput and a paste:
        // text left there is typed before what they bring
        assert!(SOURCE.contains(
            "\"compositionstart\" => state.on(TextareaEvent::CompositionStart(&area.value())),"
        ));
        assert!(SOURCE.contains(
            "let (input_type, data, value) = (event.input_type(), event.data(), area.value());"
        ));
        assert!(SOURCE.contains("text: &text,") && SOURCE.contains("value: &area.value(),"));
        assert!(SOURCE.contains("\"blur\",\r\n") || SOURCE.contains("\"blur\",\n"));
        assert!(SOURCE.contains("set_timeout_with_callback_and_timeout_and_arguments_0"));
        // full screen's change is followed again (0.23.3, the user's pick 4: the square's restore
        // mark), by its standard name and WebKit's, each asking for a frame
        let flat = SOURCE.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains(
            "pub fn follow_full_screen(window: &Arc<Window>) { let Some(document) = \
             web_sys::window().and_then(|w| w.document()) else { return; }; for name in \
             [\"fullscreenchange\", \"webkitfullscreenchange\"] { listen(&document, name, { let \
             window = window.clone(); move |_: Event| window.request_redraw() }); } }"
        ));
        assert!(
            SOURCE.contains(".dyn_ref::<InputEvent>()\n")
                || SOURCE.contains(".dyn_ref::<InputEvent>()\r\n")
        );
        for typed in [
            "|event: InputEvent|",
            "|event: KeyboardEvent|",
            "dyn_into::<InputEvent>",
            "fn listen<",
        ] {
            assert!(!SOURCE.contains(typed), "{typed}");
        }
    }
}

/// window.rs and web.rs need a window, and the repo opens none in a test: how they act on the
/// pointer's actions (0.22.7, `xiu_core::controls`; the symbols as the controls 2026-12-07) is
/// pinned here by their source, as `web_input_source` pins the textarea's listeners. Natively the
/// window has no OS decorations and is never smaller than the symbols need; each action does what
/// its symbol says (the triangle minimises, the square maximises or restores, the X closes the way
/// the OS's close request goes); in a browser the square switches full screen and nothing else
/// acts.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod controls_source {
    const WINDOW: &str = include_str!("window.rs");
    const WEB: &str = include_str!("web.rs");

    #[test]
    fn session_end_hooks_use_the_bounded_planner_and_restore_the_window_procedure() {
        let window = flat(&code(WINDOW)).replace(' ', "");
        let os = flat(&code(include_str!("os.rs"))).replace(' ', "");
        let open = window
            .split_once("fnopen(")
            .unwrap()
            .1
            .split_once("self.window=Some(window)")
            .unwrap()
            .0;
        for pin in [
            "os::EndSubclass::install(",
            "Shutdown::start(",
            "Budget::Windows",
            "complete.store(true,",
            "wakes.send(UserEvent::EndSession)",
        ] {
            assert!(open.contains(pin), "missing {pin}");
        }
        let close = window.split_once("fnfinish_close(").unwrap().1;
        assert!(
            close.find("self.end_subclass.take()").unwrap()
                < close.find("self.window=None").unwrap()
        );
        assert!(window.contains("UserEvent::EndSession=>{"));
        assert!(window.contains("os::sigterm::install(events.clone())"));
        assert!(os.contains("SetWindowSubclass(handle,Some(procedure),1,0)"));
        assert!(os.contains("EndMsg::Forward=>unsafe{DefSubclassProc(window,msg,wparam,lparam)}"));
        assert!(os.contains("implDropforEndSubclass{fndrop(&mutself){ifletSome(window)=hwnd(&self.0){unsafe{RemoveWindowSubclass(window,Some(procedure),1)};"));
        let handler = os
            .split_once("fnon_term(_:libc::c_int){")
            .unwrap()
            .1
            .split_once("fnpipe()")
            .unwrap()
            .0;
        assert_eq!(
            handler,
            "RECEIVED.store(true,Ordering::Release);unsafe{libc::write(WRITE.load(Ordering::Relaxed),[1_u8].as_ptr().cast(),1)};}"
        );
    }

    /// The source with its line breaks and indentation folded to single spaces.
    fn flat(source: &str) -> String {
        source.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The source without its line comments (a `//` outside a string to the line's end), so a
    /// comment reworded does not fail a pin.
    fn code(source: &str) -> String {
        source
            .lines()
            .map(|line| {
                let cut = line
                    .match_indices("//")
                    .map(|(i, _)| i)
                    .find(|i| line[..*i].matches('"').count() % 2 == 0);
                cut.map_or(line, |i| &line[..i])
            })
            .collect::<Vec<_>>()
            .join(
                "
",
            )
    }

    #[test]
    fn a_comment_is_not_code() {
        assert_eq!(
            code(
                "let a = 1; // one
// two
let b = \"//\"; // three"
            ),
            "let a = 1; 

let b = \"//\"; "
        );
    }

    #[test]
    fn the_window_is_undecorated_and_each_action_does_what_its_symbol_says() {
        let w = flat(&code(WINDOW));
        for pinned in [
            ".with_decorations(false) .with_min_inner_size(LogicalSize::new(min_w, min_h));",
            "Action::ToggleOverlay => self.toggle_overlay(event_loop),",
            "Action::Menu => { self.open_menu(); self.follow_overlay(); window.request_redraw(); }",
            // the triangle, the square and the X (2026-12-07)
            "Action::Minimise => { log::info!(\"minimising\"); window.set_minimized(true); }",
            "Action::MaximiseRestore => { let maximised = os::is_maximised(&window);",
            "window.set_maximized(!maximised);",
            "Action::Close => { log::info!(\"the X: closing\"); self.close(event_loop); }",
            "WindowEvent::CloseRequested => { log::debug!(\"close requested\"); self.close(event_loop); }",
            "Action::Drag => { if let Err(e) = window.drag_window() {",
            "Action::Resize(edge) => { if let Err(e) = window.drag_resize_window(direction(edge)) {",
            "let outcome = renderer.render(&view, animation, self.pointer.chrome(overlay));",
            "self.pointer.set_restore(os::is_maximised(&window)); self.update_pointer_icon();",
            // 0.23.3 (pick 3; the review's m2): the frames drawn with the pointer's chrome, which
            // carries the hover, and a pointer outcome that changes it draws a frame
            "let chrome = self .pointer .chrome(self.shell.as_ref().is_none_or(Shell::overlay));",
            "self.update_pointer_icon(); if outcome.redraw { self.misses.rearm(); window.request_redraw(); }",
            "pointer: Pointer::new(Layout::new(Host::Native), os::double_click()),",
            "if !decorated { return Frame::default(); }",
            // two presses on the strip are compared on the screen: the window's place at open and
            // at each move reaches the pointer
            "} if let Ok(at) = window.outer_position() { let _ = self.pointer.window_at(f64::from(at.x), f64::from(at.y)); } self.tracker",
            "WindowEvent::Moved(pos) => { log::debug!(\"moved to {},{}\", pos.x, pos.y); self.observe(); self.tell_refresh(); let _ = pointer(&mut self.pointer, &event, 0.0); }",
        ] {
            assert!(w.contains(pinned), "window.rs: {pinned}");
        }
        // the caption buttons' state and the symbols' lit state are gone (2026-12-07)
        for never in [
            "ToggleControls",
            "ToggleSquare",
            "ToggleCross",
            "pointer.controls()",
            "pointer.square()",
            "pointer.cross()",
        ] {
            assert!(!w.contains(never), "window.rs: {never}");
        }
    }

    #[test]
    fn the_window_tells_the_schemes_its_monitors_refresh_and_the_page_says_nothing() {
        // 0.22.8: natively winit's rate of the monitor the window is on, at the open (once the
        // window is kept), at the reveal, and after a move, a resize, a change of scale or the
        // window seen again (another monitor, maybe); while the monitor names none (a Wayland
        // surface before it is mapped), the next drawn frames ask again; said again only when it
        // changed; a browser has no way to know its display's rate
        let w = flat(&code(WINDOW));
        for pinned in [
            "let rate = window .current_monitor() .and_then(|m| m.refresh_rate_millihertz());",
            "if !self.refresh.heard(rate) { return; } match crate::schemes::tell_refresh(rate) {",
            "fn tell_refresh(&mut self) { self.refresh.rearm(); self.ask_refresh(); }",
            "self.window = Some(window); self.tell_refresh(); self.try_first_frame(event_loop);",
            "self.revealed = true; event_loop.set_control_flow(ControlFlow::Wait); if animation.is_some() { window.request_redraw(); } self.tell_refresh(); }",
            "renderer.present_prepared(prepared, animation, chrome, widgets)",
            "renderer.render_with_widgets(&view, animation, chrome, widgets)",
            "(outcome, view.cursor, None)",
            "FrameInput::Tab((cursor, outcome, view)) => (outcome, cursor, Some(view)), FrameInput::Hold => return, }; if outcome == FrameOutcome::Presented { self.place_ime(cursor); } if self.refresh.after_frame() { self.ask_refresh(); }",
            "self.observe(); self.tell_refresh(); self.misses.rearm(); if self.revealed {",
            "self.observe(); self.tell_refresh(); let _ = pointer(&mut self.pointer, &event, 0.0);",
            "log::debug!(\"scale factor now {scale_factor}\"); self.tell_refresh();",
            "self.occluded = occluded; if !occluded { self.tell_refresh(); }",
            "refresh: crate::schemes::RefreshAsk::default(),",
        ] {
            assert!(w.contains(pinned), "window.rs: {pinned}");
        }
        let web = code(WEB);
        for never in ["tell_refresh", "set_refresh", "refresh_rate"] {
            assert!(!web.contains(never), "web.rs: {never}");
        }
    }

    // R6 hook (begin)
    #[test]
    fn the_tab_prepares_under_its_lock_and_presents_the_owned_frame_after_unlock() {
        let w = flat(&code(WINDOW));
        let (locked, unlocked) = w
            .split_once("let frame = tab.state.with(|s| {")
            .unwrap()
            .1
            .split_once("}); if let Some(hold)")
            .unwrap();
        assert!(locked.contains("let prepared = prepare(renderer, &s.term, look, &extras);"));
        assert!(!locked.contains("present(renderer"));
        assert!(unlocked.contains("let outcome = present(renderer, prepared, self);"));
        let draw = w.split_once("fn draw(&mut self) {").unwrap().1;
        let after_prepare = draw
            .split_once("renderer.prepare_term(term, look, extras)")
            .unwrap()
            .1;
        assert!(draw.contains("let view = PresentedTab::new(look.identity, term, extras);"));
        assert!(after_prepare.contains("|renderer, (prepared, cursor, view), surfaces|"));
        assert!(after_prepare.contains("self.scene_frame_done(outcome, tab_view);"));
        assert!(
            after_prepare
                .contains("renderer.present_prepared(prepared, animation, chrome, widgets)")
        );
        assert!(!w.contains(".render_term("));
        let renderer = flat(&code(include_str!("../../xiu-render/src/lib.rs")));
        assert!(renderer.contains("let prepared = self.prepare_term(term, look, &TermExtras::default()); self.present_prepared(prepared, animation, chrome, Widgets::default())"));
    }

    #[test]
    fn the_native_window_receives_tab_wakes_and_releases_keys_on_focus_loss() {
        let w = flat(&code(WINDOW));
        let glue = flat(&code(include_str!("commands.rs")));
        assert!(w.contains("UserEvent::EndSession => {"));
        assert!(w.contains("other => commands::event(self, event_loop, other)"));
        assert!(glue.contains("UserEvent::PtyOutput { tab } | UserEvent::ChildExited { tab, .. } => { if let Some(target) = xiu.tab_wake(tab)"));
        assert!(w.contains("WindowEvent::Focused(false) => { self.focus_lost();"));
        let wheel = w
            .split_once("WindowEvent::MouseWheel { delta, phase, .. } => {")
            .unwrap()
            .1;
        assert!(wheel.contains("if self.tab_visible() { self.tab_wheel(delta); self.after(event_loop, Effect::Redraw); return; }"));
    }

    #[test]
    fn command_server_follows_the_window() {
        let w = flat(&code(WINDOW));
        let glue = flat(&code(include_str!("commands.rs")));
        assert!(w.contains("commands::resume(self, event_loop)"));
        assert!(w.contains("commands::sync(self)"));
        assert!(w.contains("commands::key("));
        assert!(w.contains("fn exiting(&mut self, _: &ActiveEventLoop) { commands::stop();"));
        assert!(glue.contains("Server::start("));
        assert!(glue.contains("window.set_title("));
        assert!(glue.contains("UserEvent::Command { ticket } =>"));
    }
    // R6 hook (end)

    #[test]
    fn the_dll_search_is_set_before_the_first_startup_operation() {
        let src = flat(&code(include_str!("main.rs")));
        let main = src.split_once("fn main() {").unwrap().1;
        assert!(main.starts_with(
            " #[cfg(windows)] let dll_directories = xiu_pty::windows::default_dll_directories();"
        ));
        assert!(main.contains("init_log(level); #[cfg(windows)] log::info!(\"SetDefaultDllDirectories: {dll_directories}\");"));
    }

    #[test]
    fn the_windows_system_menu_assumptions_match_the_audited_winit() {
        assert!(
            flat(include_str!("../../../Cargo.lock"))
                .contains("name = \"winit\" version = \"0.30.13\"")
        );
        for source in [WINDOW, include_str!("os.rs")] {
            let code = code(source);
            for api in ["with_menu(", "SetMenu(", "CreateMenu("] {
                assert!(
                    !code.contains(api),
                    "recheck F10 and Alt before attaching a menu"
                );
            }
        }
    }

    #[test]
    fn in_a_browser_maximise_switches_full_screen_and_nothing_else_acts() {
        let w = flat(&code(WEB));
        for pinned in [
            "pointer: Pointer::new(Layout::new(Host::Browser), DoubleClick::default()),",
            "Some(Action::ToggleOverlay) => self.toggle_overlay(), Some(Action::MaximiseRestore) => {",
            "let full = full_screen();",
            "if let Err(e) = set_full_screen(!full) {",
            "let root = document.document_element().ok_or(\"no document element\")?; call_full_screen(&root, &REQUEST_FULL_SCREEN, \"full screen refused\")",
            "} else if full_screen() { call_full_screen(&document, &EXIT_FULL_SCREEN, \"full screen not left\")",
            // the standard name first, then WebKit's (Safari before 16.4)
            "const FULL_SCREEN_ELEMENT: [&str; 2] = [\"fullscreenElement\", \"webkitFullscreenElement\"];",
            "const FULL_SCREEN_ENABLED: [&str; 2] = [\"fullscreenEnabled\", \"webkitFullscreenEnabled\"];",
            "const REQUEST_FULL_SCREEN: [&str; 2] = [\"requestFullscreen\", \"webkitRequestFullscreen\"];",
            "const EXIT_FULL_SCREEN: [&str; 2] = [\"exitFullscreen\", \"webkitExitFullscreen\"];",
            // a refusal is followed and logged, never an uncaught rejection
            "if let Ok(promise) = returned.dyn_into::<Promise>() { wasm_bindgen_futures::spawn_local(async move { if let Err(e) = JsFuture::from(promise).await { log::warn!(\"{refused}: {e:?}\"); } }); }",
            "self.pointer.set_maximise(allowed);",
            ".and_then(|d| member(&d, &FULL_SCREEN_ENABLED)) .is_some_and(|v| v.as_bool() == Some(true))",
            "Some(other) => log::debug!(\"{other:?}: not in a browser\"),",
            "let outcome = renderer.render(&view, animation, self.pointer.chrome(overlay));",
            // 0.23.3 (pick 4): full screen followed, the square's restore mark while in it
            "web_input::follow_full_screen(&window); let allowed = full_screen_allowed();",
            "let mut moved = self.pointer.set_size((size.width, size.height)); let restore = self.pointer.set_restore(full_screen()); moved.cursor = restore.cursor.or(moved.cursor); if restore.redraw {",
            // 0.23.3 (pick 3; the review's m2): a pointer outcome that changes the chrome draws a
            // frame
            "show_cursor(&window, outcome); if outcome.redraw { self.after(Effect::Redraw); }",
            // 0.23.3 (the review's m3): the canvas moved under a still mouse, by full screen in or
            // out or a resize, forgets the mouse's place, so nothing stays lit where it is not
            "if restore.redraw { let forgot = self.pointer.forget_place(); moved.cursor = forgot.cursor.or(moved.cursor); } show_cursor(window, moved);",
            "WindowEvent::Resized(size) => { log::debug!(\"resized to {}x{}\", size.width, size.height); let forgot = self.pointer.forget_place(); self.misses.rearm(); if let Some(window) = &self.window { show_cursor(window, forgot); window.request_redraw(); } }",
        ] {
            assert!(w.contains(pinned), "web.rs: {pinned}");
        }
        for never in [
            // winit's full screen is the canvas's alone, and the textarea beside it then loses
            // the keyboard (0.22.7 stage 2's review)
            "set_fullscreen",
            "window.fullscreen()",
            "set_minimized",
            "drag_window",
            "drag_resize_window",
            "close(",
            // web-sys's calls drop the promise, so a refusal is an uncaught rejection
            "request_fullscreen()",
            "exit_fullscreen()",
            // the caption buttons' state and the symbols' lit state are gone (2026-12-07)
            "ToggleControls",
            "ToggleSquare",
            "ToggleCross",
            "pointer.controls()",
        ] {
            assert!(!w.contains(never), "web.rs: {never}");
        }
    }
}
