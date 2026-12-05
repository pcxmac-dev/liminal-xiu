//! Liminal Xiu's pseudo-terminals (O7·T10, design §3 and §4). 0.23.0 brings the Windows half, the ConPTY spike:
//!
//! - [`Pty`]: what a tab holds of its pty: resize, the child's identity, what still runs, the wait for its exit, a
//!   graceful close and a forced end that only you can order. A fake stands in for it in the tests;
//! - [`session`]: a tab's reader, writer, waiter and closer threads and §3.2's eight rules, whose decisions are
//!   [`rules`]'s, each testable by its order without a thread or a process;
//! - [`env`]: the child's environment block (§4.3), [`cmdline`]: Windows' command-line quoting, [`resolve`]: a
//!   profile's program by its full path (§4.1, step 1), [`status`]: how a child's end is said, [`running`]: "what
//!   still runs" read from a process list, [`size`]: the console's size and its clamp;
//! - `windows` (Windows only): ConPTY (inbox, or Microsoft's `conpty.dll` loaded by its full path), the pipes, the
//!   job object per tab, the environment from the account, the program's folder and `SetDefaultDllDirectories`.
//!
//! The Unix pty (rustix 1.1) and the sessions' states come with 0.23.2. Nothing here logs what a program writes,
//! what you type, a title or a program's arguments (§15).

pub mod cmdline;
pub mod env;
pub mod resolve;
pub mod rules;
pub mod running;
pub mod session;
pub mod size;
pub mod status;

#[cfg(windows)]
pub mod windows;

pub use running::Proc;
pub use size::Size;
pub use status::Ended;

/// What a tab holds of its pty once the child runs, shared by its threads (design §4: "read, write, resize, the
/// child's identity, what still runs in this tab, a graceful close, and a forced end that only you can order"). The
/// bytes themselves move through the reader and writer handed out beside it ([`Spawned`]).
pub trait Pty: Send + Sync {
    /// The child's process id.
    fn pid(&self) -> u32;
    /// A new size: `ResizePseudoConsole` on Windows. Called by the writer thread only, between writes (§3.2).
    fn resize(&self, size: Size) -> std::io::Result<()>;
    /// Blocks until the child has ended, and says how (the waiter thread's call).
    fn wait(&self) -> Ended;
    /// The graceful close: `ClosePseudoConsole` on Windows. Called once, by the closer thread only (§3.2, rule 6).
    fn close(&self);
    /// The processes of this tab: the job's on Windows.
    fn running(&self) -> Vec<Proc>;
    /// Ends every process of the tab (`TerminateJobObject`). Only ever at your order, never by Xiu itself (§14).
    fn end_forcibly(&self) -> std::io::Result<()>;
}

/// A child started in a pty: its output to read, its input to write, and the pty itself.
pub struct Spawned {
    pub reader: Box<dyn std::io::Read + Send>,
    pub writer: Box<dyn std::io::Write + Send>,
    pub pty: std::sync::Arc<dyn Pty>,
}
