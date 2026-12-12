//! Xiu's compiled-in commands (terminal design §11, logging design Q20).
//! The host authenticates the caller, schedules the command and delivers its output.

mod builtin;
mod registry;
pub mod wire;

pub use builtin::{DEFAULT_MARK, builtins, current_scheme, format_help};
pub use registry::{Caller, LocalRegistry, Principal, RegisterError, Registry, check};

/// The authorization a command requires (design §11.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rating {
    Query,
    Act,
    Log,
}

/// The host calls window commands on its UI thread and long-running commands on a worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    UiThread,
    Worker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Done = 0,
    Failed = 1,
    Usage = 2,
    /// The CLI could not connect to a window.
    NoWindow = 3,
    Refused = 4,
}

impl Status {
    pub const fn code(self) -> u8 {
        self as u8
    }
}

impl TryFrom<u8> for Status {
    type Error = ();

    fn try_from(code: u8) -> Result<Self, Self::Error> {
        match code {
            0 => Ok(Self::Done),
            1 => Ok(Self::Failed),
            2 => Ok(Self::Usage),
            3 => Ok(Self::NoWindow),
            4 => Ok(Self::Refused),
            _ => Err(()),
        }
    }
}

/// A plug-in can keep its own state. Its metadata stays constant while registered.
pub trait Command: Send + Sync {
    /// The leading argument words that select this command, e.g. `&["scheme", "set"]`.
    fn name(&self) -> &'static [&'static str];
    /// One line for the registry listing.
    fn help(&self) -> &'static str;
    fn usage(&self) -> &'static str;
    fn rating(&self) -> Rating;
    fn runs_on(&self) -> Where;
    /// `args` begins after the matched name path.
    fn run(&self, ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Status;
}

/// An output sink accepts bytes on either channel. A closed sink ends a streaming command.
pub trait Output {
    fn stdout(&mut self, bytes: &[u8]) -> Result<(), OutputClosed>;
    fn stderr(&mut self, bytes: &[u8]) -> Result<(), OutputClosed>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputClosed;

/// Read-only command descriptions for `help` and `help COMMAND`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Help {
    pub name: &'static [&'static str],
    pub help: &'static str,
    pub usage: &'static str,
    pub rating: Rating,
}

/// Presentation settings and window metadata available to a command.
/// It cannot write to a pty or read the screen, scrollback, selection or clipboard.
pub trait Context {
    fn command_help(&self) -> Vec<Help>;
    fn version(&self) -> &str;
    fn backend_text(&self) -> String;
    /// Scheme names and descriptions in display order. The first is the default.
    fn schemes(&self) -> &[(String, String)];
    fn active_scheme(&self) -> Option<&str>;
    /// Select a scheme by name (case-insensitive). Return false for an unknown name.
    fn set_scheme(&mut self, name: &str) -> bool;
    fn mystify(&self) -> bool;
    fn set_mystify(&mut self, on: bool);
    fn overlay(&self) -> bool;
    fn set_overlay(&mut self, shown: bool);
    fn set_title(&mut self, title: &str);
    /// Queue a return to flat, or report the scene model's static usage error.
    fn reset_scene(&mut self, args: &[String]) -> Result<(), &'static str>;
}
