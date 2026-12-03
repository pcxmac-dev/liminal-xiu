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
mod schemes;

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
mod snapshot;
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
    use xiu_core::cli::{Command, help_text, parse, version_line};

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
            init_log("warn,wgpu_hal::vulkan::instance=error");
            snapshot::run(&args)
        }
        Ok(Command::Window { animation }) => {
            init_log("info");
            window::run(animation)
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

/// Logs to standard error at `level` unless RUST_LOG says otherwise.
#[cfg(not(target_arch = "wasm32"))]
fn init_log(level: &str) {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(level)).init();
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
