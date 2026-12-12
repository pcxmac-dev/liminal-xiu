//! Liminal Xiu's stream (O7·T10, design §4.4; Xiu 0.23.2): the framed messages between a window (or, later, a page)
//! and the pty host `liminal-xiu-pty`, which holds a tab's pty where the window cannot open one itself (WSL now, a
//! browser later). No I/O, no threads and no clock: it builds natively and for wasm32 (design §3.1), and the caller
//! carries the bytes and gives the times.
//!
//! - [`frame`]: a frame is a u32 length (big-endian, at most [`FRAME_MAX`]), one type byte and its payload;
//!   [`frame::Reader`] takes bytes in any cuts and gives whole frames;
//! - [`msg`]: the messages of design §4.4's table, both ways, encoded and decoded; the types objects reserve (their
//!   design §15, 2.2) are refused unless both hellos agreed a capability that names them (2.1);
//! - [`flow`]: the host's window of unacknowledged output (2 MiB, counting output alone: objects' 2.3) and the
//!   client's acknowledgements;
//! - [`hello`]: the capability lists, what both sides agree, the protocol's check and the deadlines (the host's
//!   hello at once, the client's within 5 s; the client waits 30 s for the host's).
//!
//! What a frame carries (typed text, a program's output, titles, arguments) is never logged here or by its users
//! (design §15): records name a frame's type and length only.

pub mod flow;
pub mod frame;
pub mod hello;
pub mod msg;
pub mod spawn;

pub use flow::{Acker, InputCredit, InputWindow, Window};
pub use frame::{FRAME_MAX, Reader};
pub use hello::{Agreed, CAPABILITIES, Deadline, PROTOCOL};
pub use msg::{Cells, Client, CloseMode, EndKind, Host, LogLevel};

/// The most a frame's output (0x02) carries: the host reads the pty in chunks of this size (design §4.4).
pub const OUTPUT_CHUNK: usize = 64 * 1024;

/// Why a stream was refused: said in words in the tab's chrome, then the stream is closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A frame's length is 0 or over [`FRAME_MAX`].
    Length(u64),
    /// A type outside the protocol's table.
    UnknownType(u8),
    /// A type objects reserve, which the hellos did not agree.
    NotAgreed(u8),
    /// A type of the other way (a host's type from a client, or the reverse).
    WrongWay(u8),
    /// A payload that does not read as its type says: the type and what was wrong.
    Malformed(u8, &'static str),
    /// The other side speaks another protocol.
    Protocol(u16),
    /// A message that may come only once came again, or one came before the hellos.
    OutOfOrder(u8),
    /// The client sent more input than its credit allows (review B1): the bytes the host then held.
    PastCredit(u64),
}

impl Refused {
    /// The words for the tab's chrome and the record (names and numbers only, never a payload's bytes).
    pub fn words(&self) -> String {
        match self {
            Refused::Length(n) => format!(
                "a frame of {n} bytes: frames are 1 to {FRAME_MAX} bytes; the stream is closed"
            ),
            Refused::UnknownType(t) => {
                format!("a message of unknown type 0x{t:02X}; the stream is closed")
            }
            Refused::NotAgreed(t) => format!(
                "a message of type 0x{t:02X}, reserved and not agreed in the hellos; the stream is closed"
            ),
            Refused::WrongWay(t) => {
                format!("a message of type 0x{t:02X} sent the wrong way; the stream is closed")
            }
            Refused::Malformed(t, what) => {
                format!("a malformed message of type 0x{t:02X} ({what}); the stream is closed")
            }
            Refused::Protocol(p) => format!(
                "the other side speaks protocol {p}, this one {PROTOCOL}; the stream is closed"
            ),
            Refused::OutOfOrder(t) => {
                format!("a message of type 0x{t:02X} out of its order; the stream is closed")
            }
            Refused::PastCredit(n) => format!(
                "input past its credit ({n} bytes held, at most {}); the stream is closed",
                flow::INPUT_WINDOW
            ),
        }
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.words())
    }
}

impl std::error::Error for Refused {}
