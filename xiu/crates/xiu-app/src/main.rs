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
