//! The messages (design §4.4's table), both ways. Payloads are big-endian integers, and bytes and text each after a
//! u32 length; a list is a u16 count, then its items. A message reads to its payload's end or is refused.
//!
//! Objects' design §15 reserves 0x09 to 0x0F (host to client) and 0x88 to 0x8F (client to host): no 0.23 message
//! takes them ([`TABLE`] is pinned), and one arrives as [`Host::Agreed`] or [`Client::Agreed`] only when both hellos
//! agreed a capability naming it ([`crate::hello`]); otherwise the stream is refused in words.

use crate::frame::{FRAME_MAX, Get, LIST_MAX, Put, encode};
use crate::hello::Agreed;
use crate::spawn::SpawnToken;
use crate::{OUTPUT_CHUNK, Refused};

/// The types, host to client.
pub mod host {
    pub const HELLO: u8 = 0x01;
    pub const OUTPUT: u8 = 0x02;
    pub const ENDED: u8 = 0x03;
    pub const NOTICE: u8 = 0x04;
    pub const COMMAND: u8 = 0x05;
    pub const BUSY: u8 = 0x06;
    pub const LOG: u8 = 0x07;
    pub const STARTED: u8 = 0x08;
    /// The input credit (review B1): past objects' reserved 0x09 to 0x0F.
    pub const INPUT_TAKEN: u8 = 0x10;
}

/// The types, client to host.
pub mod client {
    pub const HELLO: u8 = 0x81;
    pub const INPUT: u8 = 0x82;
    pub const RESIZE: u8 = 0x83;
    pub const ACK: u8 = 0x84;
    pub const CLOSE: u8 = 0x85;
    pub const COMMAND_RESULT: u8 = 0x86;
    pub const BUSY_QUERY: u8 = 0x87;
}

/// Every type 0.23 speaks, both ways (design §4.4).
pub const TABLE: [u8; 16] = [
    host::HELLO,
    host::OUTPUT,
    host::ENDED,
    host::NOTICE,
    host::COMMAND,
    host::BUSY,
    host::LOG,
    host::STARTED,
    host::INPUT_TAKEN,
    client::HELLO,
    client::INPUT,
    client::RESIZE,
    client::ACK,
    client::CLOSE,
    client::COMMAND_RESULT,
    client::BUSY_QUERY,
];

/// The types objects reserve, host to client (object data, cancel; objects' design §15, 2.2).
pub const RESERVED_HOST: std::ops::RangeInclusive<u8> = 0x09..=0x0F;
/// The types objects reserve, client to host (credit, range pull, key-frame request, cancel).
pub const RESERVED_CLIENT: std::ops::RangeInclusive<u8> = 0x88..=0x8F;

/// A tab's size: cells, and the text area's pixels (0 when unknown).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    pub cols: u16,
    pub rows: u16,
    pub px_width: u16,
    pub px_height: u16,
}

/// How a shell ended, as `ended` says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndKind {
    /// It exited with the status.
    Exit,
    /// A signal ended it (Linux): the status is its number.
    Signal,
    /// Windows ended it with the status, an NTSTATUS.
    NtStatus,
    /// Its end could not be read.
    Unknown,
    /// No shell started: the host refused (an unknown profile, another protocol, a hello that never came).
    NotStarted,
}

impl EndKind {
    fn code(self) -> u8 {
        match self {
            EndKind::Exit => 0,
            EndKind::Signal => 1,
            EndKind::NtStatus => 2,
            EndKind::Unknown => 3,
            EndKind::NotStarted => 4,
        }
    }
    fn from_code(ty: u8, c: u8) -> Result<EndKind, Refused> {
        Ok(match c {
            0 => EndKind::Exit,
            1 => EndKind::Signal,
            2 => EndKind::NtStatus,
            3 => EndKind::Unknown,
            4 => EndKind::NotStarted,
            _ => return Err(Refused::Malformed(ty, "an unknown kind of end")),
        })
    }
}

/// How the client asks the host to close (design §14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseMode {
    /// Ctrl+C, a wait of up to 10 s for the job to end, then the hang-up.
    InterruptThenClose,
    /// The hang-up now.
    Now,
    /// The close called off (§14's Cancel, asked again after a job outlived Ctrl+C): the job keeps running.
    Cancel,
}

/// The most log fields a record carries.
pub const LOG_FIELDS_MAX: usize = 64;
/// The input a frame carries at most ([`input_frames`]).
pub const INPUT_CHUNK: usize = 64 * 1024;

/// A log record's level (a `log` record's, carried by number).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl LogLevel {
    fn from_code(ty: u8, c: u8) -> Result<LogLevel, Refused> {
        Ok(match c {
            1 => LogLevel::Error,
            2 => LogLevel::Warn,
            3 => LogLevel::Info,
            4 => LogLevel::Debug,
            5 => LogLevel::Trace,
            _ => return Err(Refused::Malformed(ty, "an unknown log level")),
        })
    }
}

/// What the host sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Host {
    /// At once: the protocol, the host's version, its capabilities.
    Hello {
        protocol: u16,
        version: String,
        caps: Vec<String>,
    },
    /// The pty's bytes, exactly as read (at most [`OUTPUT_CHUNK`] a frame).
    Output(Vec<u8>),
    /// The shell ended (or never started): its status, the kind, a line of text.
    Ended {
        status: i32,
        kind: EndKind,
        text: String,
    },
    /// A line for the tab's chrome.
    Notice(String),
    /// An `xiu` call made in the shell (design §11.4): its id and arguments (relayed from 0.23.3).
    Command { call: u32, args: Vec<String> },
    /// The names of what runs besides the idle shell (the answer to [`Client::BusyQuery`]).
    Busy(Vec<String>),
    /// A record of the host's own (design §15): fields only, never a payload.
    Log {
        level: LogLevel,
        target: String,
        message: String,
        fields: Vec<(String, String)>,
    },
    /// The shell started: the accepted size, the profile's display name.
    Started { cols: u16, rows: u16, name: String },
    /// The host handed this many more bytes of input to the pty (or dropped them at a close): the client's credit
    /// ([`crate::flow::InputWindow`]). Unasked, as input is taken.
    InputTaken(u32),
    /// A reserved type both hellos agreed (none in 0.23): its type and payload, untouched.
    Agreed { ty: u8, payload: Vec<u8> },
}

/// What the client sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Client {
    /// Within 5 s of the host's: the protocol, the client's version, the size, the profile's name (never a program
    /// or a command line), the start folder (required when hosted), capabilities and the
    /// parent's signature. The trusted parent constructs this with [`crate::spawn::Grant::hello`].
    Hello {
        protocol: u16,
        version: String,
        size: Cells,
        profile: String,
        folder: Option<String>,
        caps: Vec<String>,
        spawn_token: SpawnToken,
    },
    /// Bytes for the pty: keys, paste, and the emulator's replies.
    Input(Vec<u8>),
    /// A new size (the host clamps it).
    Resize(Cells),
    /// Output bytes parsed since the last ack (the host clamps it to what it sent).
    Ack(u32),
    /// Close the tab (design §14).
    Close(CloseMode),
    /// An `xiu` call's result: its id, status and output (from 0.23.3).
    CommandResult {
        call: u32,
        status: i32,
        output: Vec<u8>,
    },
    /// What runs besides the idle shell?
    BusyQuery,
    /// A reserved type both hellos agreed (none in 0.23).
    Agreed { ty: u8, payload: Vec<u8> },
}

fn put_cells(p: &mut Put, c: Cells) {
    p.u16(c.cols).u16(c.rows).u16(c.px_width).u16(c.px_height);
}

fn get_cells(g: &mut Get) -> Result<Cells, Refused> {
    Ok(Cells {
        cols: g.u16()?,
        rows: g.u16()?,
        px_width: g.u16()?,
        px_height: g.u16()?,
    })
}

impl Host {
    /// The message's type byte.
    pub fn ty(&self) -> u8 {
        match self {
            Host::Hello { .. } => host::HELLO,
            Host::Output(_) => host::OUTPUT,
            Host::Ended { .. } => host::ENDED,
            Host::Notice(_) => host::NOTICE,
            Host::Command { .. } => host::COMMAND,
            Host::Busy(_) => host::BUSY,
            Host::Log { .. } => host::LOG,
            Host::Started { .. } => host::STARTED,
            Host::InputTaken(_) => host::INPUT_TAKEN,
            Host::Agreed { ty, .. } => *ty,
        }
    }

    /// The message as one frame (output as frames of at most [`OUTPUT_CHUNK`], one after the other); never past
    /// [`FRAME_MAX`]: texts and lists are capped, and a `busy` list past [`LIST_MAX`] ends "and N more".
    pub fn encode(&self) -> Vec<u8> {
        let mut p = Put::default();
        match self {
            Host::Hello {
                protocol,
                version,
                caps,
            } => {
                p.u16(*protocol).text(version).texts(caps);
            }
            Host::Output(b) => return output_frames(b).flatten().collect(),
            Host::Ended { status, kind, text } => {
                p.i32(*status).u8(kind.code()).text(text);
            }
            Host::Notice(t) => {
                p.text(t);
            }
            Host::Command { call, args } => {
                p.u32(*call).texts(args);
            }
            Host::Busy(names) => {
                if names.len() > LIST_MAX {
                    let mut kept = names[..LIST_MAX - 1].to_vec();
                    kept.push(format!("and {} more", names.len() - (LIST_MAX - 1)));
                    p.texts(&kept);
                } else {
                    p.texts(names);
                }
            }
            Host::Log {
                level,
                target,
                message,
                fields,
            } => {
                p.u8(*level as u8).text(target).text(message);
                p.u16(fields.len().min(LOG_FIELDS_MAX) as u16);
                for (k, v) in fields.iter().take(LOG_FIELDS_MAX) {
                    p.text(k).text(v);
                }
            }
            Host::Started { cols, rows, name } => {
                p.u16(*cols).u16(*rows).text(name);
            }
            Host::InputTaken(n) => {
                p.u32(*n);
            }
            Host::Agreed { ty, payload } => return encode(*ty, payload),
        }
        debug_assert!(p.0.len() < FRAME_MAX);
        encode(self.ty(), &p.0)
    }

    /// Reads a frame the host sent. `agreed` is what both hellos agreed (nothing before them).
    pub fn decode(ty: u8, payload: &[u8], agreed: &Agreed) -> Result<Host, Refused> {
        let mut g = Get::new(ty, payload);
        let m = match ty {
            host::HELLO => Host::Hello {
                protocol: g.u16()?,
                version: g.text()?,
                caps: g.texts()?,
            },
            host::OUTPUT => {
                if payload.len() > OUTPUT_CHUNK {
                    return Err(Refused::Malformed(ty, "output past 64 KiB"));
                }
                Host::Output(g.rest().to_vec())
            }
            host::ENDED => Host::Ended {
                status: g.i32()?,
                kind: EndKind::from_code(ty, g.u8()?)?,
                text: g.text()?,
            },
            host::NOTICE => Host::Notice(g.text()?),
            host::COMMAND => Host::Command {
                call: g.u32()?,
                args: g.texts()?,
            },
            host::BUSY => Host::Busy(g.texts()?),
            host::LOG => {
                let level = LogLevel::from_code(ty, g.u8()?)?;
                let target = g.text()?;
                let message = g.text()?;
                let n = g.u16()? as usize;
                let fields = (0..n)
                    .map(|_| Ok((g.text()?, g.text()?)))
                    .collect::<Result<_, Refused>>()?;
                Host::Log {
                    level,
                    target,
                    message,
                    fields,
                }
            }
            host::STARTED => Host::Started {
                cols: g.u16()?,
                rows: g.u16()?,
                name: g.text()?,
            },
            host::INPUT_TAKEN => Host::InputTaken(g.u32()?),
            t if RESERVED_HOST.contains(&t) => {
                if !agreed.allows(t) {
                    return Err(Refused::NotAgreed(t));
                }
                Host::Agreed {
                    ty: t,
                    payload: g.rest().to_vec(),
                }
            }
            t if TABLE.contains(&t) || RESERVED_CLIENT.contains(&t) => {
                return Err(Refused::WrongWay(t));
            }
            t => return Err(Refused::UnknownType(t)),
        };
        g.end()?;
        Ok(m)
    }
}

impl Client {
    /// The message's type byte.
    pub fn ty(&self) -> u8 {
        match self {
            Client::Hello { .. } => client::HELLO,
            Client::Input(_) => client::INPUT,
            Client::Resize(_) => client::RESIZE,
            Client::Ack(_) => client::ACK,
            Client::Close(_) => client::CLOSE,
            Client::CommandResult { .. } => client::COMMAND_RESULT,
            Client::BusyQuery => client::BUSY_QUERY,
            Client::Agreed { ty, .. } => *ty,
        }
    }

    /// The message as one frame (input as frames of at most [`INPUT_CHUNK`], one after the other); never past
    /// [`FRAME_MAX`]: texts and lists are capped, and a command's output is cut to fit.
    pub fn encode(&self) -> Vec<u8> {
        let mut p = Put::default();
        match self {
            Client::Hello {
                protocol,
                version,
                size,
                profile,
                folder,
                caps,
                spawn_token,
            } => {
                p.u16(*protocol).text(version);
                put_cells(&mut p, *size);
                p.text(profile);
                match folder {
                    Some(f) => p.u8(1).text(f),
                    None => p.u8(0),
                };
                p.texts(caps);
                p.0.extend_from_slice(&spawn_token.0);
            }
            Client::Input(b) => return input_frames(b).flatten().collect(),
            Client::Resize(c) => put_cells(&mut p, *c),
            Client::Ack(n) => {
                p.u32(*n);
            }
            Client::Close(mode) => {
                p.u8(match mode {
                    CloseMode::InterruptThenClose => 0,
                    CloseMode::Now => 1,
                    CloseMode::Cancel => 2,
                });
            }
            Client::CommandResult {
                call,
                status,
                output,
            } => {
                p.u32(*call)
                    .i32(*status)
                    .bytes(&output[..output.len().min(FRAME_MAX - 64)]);
            }
            Client::BusyQuery => {}
            Client::Agreed { ty, payload } => return encode(*ty, payload),
        }
        debug_assert!(p.0.len() < FRAME_MAX);
        encode(self.ty(), &p.0)
    }

    /// Reads a frame the client sent. `agreed` is what both hellos agreed (nothing before them).
    pub fn decode(ty: u8, payload: &[u8], agreed: &Agreed) -> Result<Client, Refused> {
        let mut g = Get::new(ty, payload);
        let m = match ty {
            client::HELLO => Client::Hello {
                protocol: g.u16()?,
                version: g.text()?,
                size: get_cells(&mut g)?,
                profile: g.text()?,
                folder: match g.u8()? {
                    0 => None,
                    1 => Some(g.text()?),
                    _ => return Err(Refused::Malformed(ty, "a folder's mark")),
                },
                caps: g.texts()?,
                spawn_token: SpawnToken(
                    g.rest()
                        .try_into()
                        .map_err(|_| Refused::Malformed(ty, "spawn token length"))?,
                ),
            },
            client::INPUT => Client::Input(g.rest().to_vec()),
            client::RESIZE => Client::Resize(get_cells(&mut g)?),
            client::ACK => Client::Ack(g.u32()?),
            client::CLOSE => Client::Close(match g.u8()? {
                0 => CloseMode::InterruptThenClose,
                1 => CloseMode::Now,
                2 => CloseMode::Cancel,
                _ => return Err(Refused::Malformed(ty, "an unknown close")),
            }),
            client::COMMAND_RESULT => Client::CommandResult {
                call: g.u32()?,
                status: g.i32()?,
                output: g.bytes()?,
            },
            client::BUSY_QUERY => Client::BusyQuery,
            t if RESERVED_CLIENT.contains(&t) => {
                if !agreed.allows(t) {
                    return Err(Refused::NotAgreed(t));
                }
                Client::Agreed {
                    ty: t,
                    payload: g.rest().to_vec(),
                }
            }
            t if TABLE.contains(&t) || RESERVED_HOST.contains(&t) => {
                return Err(Refused::WrongWay(t));
            }
            t => return Err(Refused::UnknownType(t)),
        };
        g.end()?;
        Ok(m)
    }
}

/// The pty's bytes as output frames of at most [`OUTPUT_CHUNK`] each (no bytes: one empty frame).
pub fn output_frames(bytes: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let empty = bytes.is_empty().then(|| encode(host::OUTPUT, &[]));
    bytes
        .chunks(OUTPUT_CHUNK)
        .map(|c| encode(host::OUTPUT, c))
        .chain(empty)
}

/// Input for the pty as frames of at most [`INPUT_CHUNK`] each (review m5: a paste of 1 MiB with its brackets is
/// past one frame's limit); no bytes: one empty frame.
pub fn input_frames(bytes: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let empty = bytes.is_empty().then(|| encode(client::INPUT, &[]));
    bytes
        .chunks(INPUT_CHUNK)
        .map(|c| encode(client::INPUT, c))
        .chain(empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Reader;

    fn none() -> Agreed {
        Agreed::none()
    }

    fn round_host(m: Host) {
        let f = m.encode();
        let mut r = Reader::new();
        r.push(&f);
        let (ty, p) = r.next_frame().unwrap().unwrap();
        assert_eq!(Host::decode(ty, &p, &none()), Ok(m));
    }

    fn round_client(m: Client) {
        let f = m.encode();
        let mut r = Reader::new();
        r.push(&f);
        let (ty, p) = r.next_frame().unwrap().unwrap();
        assert_eq!(Client::decode(ty, &p, &none()), Ok(m));
    }

    #[test]
    fn every_message_of_the_table_round_trips() {
        round_host(Host::Hello {
            protocol: 1,
            version: "0.23.2".into(),
            caps: vec![],
        });
        round_host(Host::Output(vec![0, 0x1b, 0xff]));
        round_host(Host::Output(vec![]));
        for kind in [
            EndKind::Exit,
            EndKind::Signal,
            EndKind::NtStatus,
            EndKind::Unknown,
            EndKind::NotStarted,
        ] {
            round_host(Host::Ended {
                status: -1073741510,
                kind,
                text: "ended".into(),
            });
        }
        round_host(Host::Notice("starting".into()));
        round_host(Host::Command {
            call: 7,
            args: vec!["scheme".into(), "list".into()],
        });
        round_host(Host::Busy(vec!["vim".into(), "make".into()]));
        round_host(Host::Log {
            level: LogLevel::Warn,
            target: "xiu-pty".into(),
            message: "pty.host".into(),
            fields: vec![("pid".into(), "42".into())],
        });
        round_host(Host::Started {
            cols: 120,
            rows: 30,
            name: "login shell".into(),
        });
        round_host(Host::InputTaken(4096));
        round_client(Client::Hello {
            protocol: 1,
            version: "0.23.2".into(),
            size: Cells {
                cols: 80,
                rows: 24,
                px_width: 640,
                px_height: 480,
            },
            profile: "login".into(),
            folder: Some("/home/x".into()),
            caps: vec!["later".into()],
            spawn_token: SpawnToken([0; 32]),
        });
        round_client(Client::Hello {
            protocol: 1,
            version: "0.23.2".into(),
            size: Cells::default(),
            profile: "login".into(),
            folder: None,
            caps: vec![],
            spawn_token: SpawnToken([0; 32]),
        });
        round_client(Client::Input(b"ls\r".to_vec()));
        round_client(Client::Resize(Cells {
            cols: 1,
            rows: 2,
            px_width: 3,
            px_height: 4,
        }));
        round_client(Client::Ack(u32::MAX));
        round_client(Client::Close(CloseMode::InterruptThenClose));
        round_client(Client::Close(CloseMode::Now));
        round_client(Client::Close(CloseMode::Cancel));
        round_client(Client::CommandResult {
            call: 3,
            status: -2,
            output: b"done".to_vec(),
        });
        round_client(Client::BusyQuery);
    }

    #[test]
    fn the_type_bytes_are_the_designs() {
        assert_eq!(
            [
                host::HELLO,
                host::OUTPUT,
                host::ENDED,
                host::NOTICE,
                host::COMMAND,
                host::BUSY,
                host::LOG,
                host::STARTED,
                host::INPUT_TAKEN
            ],
            [1, 2, 3, 4, 5, 6, 7, 8, 0x10]
        );
        assert_eq!(
            [
                client::HELLO,
                client::INPUT,
                client::RESIZE,
                client::ACK,
                client::CLOSE,
                client::COMMAND_RESULT,
                client::BUSY_QUERY
            ],
            [0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87]
        );
    }

    /// Objects' 2.2: the table is the wire, and no 0.23 message takes a reserved number.
    #[test]
    fn no_message_of_023_falls_in_the_reserved_ranges() {
        for t in TABLE {
            assert!(
                !RESERVED_HOST.contains(&t) && !RESERVED_CLIENT.contains(&t),
                "0x{t:02X}"
            );
        }
        assert_eq!(RESERVED_HOST, 0x09..=0x0F);
        assert_eq!(RESERVED_CLIENT, 0x88..=0x8F);
    }

    /// Objects' 2.1: a reserved type that the hellos did not agree is refused in words, both ways; a type of the
    /// other way and an unknown one too.
    #[test]
    fn a_reserved_type_not_agreed_is_refused_in_words() {
        let e = Host::decode(0x09, b"x", &none()).unwrap_err();
        assert_eq!(e, Refused::NotAgreed(0x09));
        assert!(e.words().contains("0x09") && e.words().contains("not agreed"));
        assert_eq!(
            Client::decode(0x8F, b"", &none()),
            Err(Refused::NotAgreed(0x8F))
        );
        assert_eq!(
            Host::decode(0x82, b"", &none()),
            Err(Refused::WrongWay(0x82))
        );
        assert_eq!(
            Client::decode(0x02, b"", &none()),
            Err(Refused::WrongWay(0x02))
        );
        assert_eq!(
            Host::decode(0x8A, b"", &none()),
            Err(Refused::WrongWay(0x8A))
        );
        assert_eq!(
            Host::decode(0x40, b"", &none()),
            Err(Refused::UnknownType(0x40))
        );
        assert_eq!(
            Client::decode(0xC0, b"", &none()),
            Err(Refused::UnknownType(0xC0))
        );
    }

    #[test]
    fn a_reserved_type_agreed_arrives_untouched() {
        let table: &[(&str, &[u8])] = &[("test-objects", &[0x09, 0x88])];
        let agreed = Agreed::between(&["test-objects"], &["test-objects".into()], table);
        assert_eq!(
            Host::decode(0x09, b"obj", &agreed),
            Ok(Host::Agreed {
                ty: 0x09,
                payload: b"obj".to_vec()
            })
        );
        assert_eq!(
            Client::decode(0x88, b"", &agreed),
            Ok(Client::Agreed {
                ty: 0x88,
                payload: vec![]
            })
        );
        // one the capability does not name stays refused
        assert_eq!(
            Host::decode(0x0A, b"", &agreed),
            Err(Refused::NotAgreed(0x0A))
        );
    }

    #[test]
    fn a_message_with_bytes_past_its_end_or_too_few_is_refused() {
        let mut f = Client::Ack(5).encode();
        f.push(0);
        assert!(matches!(
            Client::decode(f[4], &f[5..], &none()),
            Err(Refused::Malformed(0x84, _))
        ));
        assert!(Client::decode(client::RESIZE, &[0, 1], &none()).is_err());
        assert!(Client::decode(client::CLOSE, &[3], &none()).is_err());
        assert!(Host::decode(host::ENDED, &[0, 0, 0, 0, 9, 0, 0, 0, 0], &none()).is_err());
        assert!(Host::decode(host::OUTPUT, &vec![0; OUTPUT_CHUNK + 1], &none()).is_err());
    }

    #[test]
    fn output_is_cut_into_frames_of_64_kib() {
        let bytes = vec![b'x'; OUTPUT_CHUNK * 2 + 1];
        let frames: Vec<_> = output_frames(&bytes).collect();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].len(), 5 + OUTPUT_CHUNK);
        assert_eq!(frames[2].len(), 5 + 1);
    }

    /// Review m5: no message passes the frame's limit, in release builds too: output and input go as frames of
    /// 64 KiB; a long `busy` list ends "and N more"; texts, log fields and a command's output are capped.
    #[test]
    fn no_message_passes_the_frames_limit() {
        fn frames(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
            let mut r = Reader::new();
            r.push(bytes);
            let mut out = Vec::new();
            while let Some(f) = r.next_frame().unwrap() {
                out.push(f);
            }
            assert_eq!(r.pending(), 0);
            out
        }
        let paste = [
            b"\x1b[200~".as_slice(),
            &vec![b'p'; 1024 * 1024],
            b"\x1b[201~",
        ]
        .concat();
        let f = frames(&Client::Input(paste.clone()).encode());
        assert_eq!(f.len(), 17);
        let joined: Vec<u8> = f
            .iter()
            .flat_map(|(ty, p)| {
                assert_eq!(*ty, client::INPUT);
                assert!(p.len() <= INPUT_CHUNK);
                p.clone()
            })
            .collect();
        assert_eq!(joined, paste);
        assert_eq!(input_frames(&paste).count(), 17);
        let f = frames(&Host::Output(vec![1; OUTPUT_CHUNK * 3]).encode());
        assert_eq!(f.len(), 3);
        // 65,535 names of 15 bytes: 1.245 MB as one list
        let names: Vec<String> = (0..65_535).map(|i| format!("{i:015}")).collect();
        let f = frames(&Host::Busy(names).encode());
        let Ok(Host::Busy(got)) = Host::decode(f[0].0, &f[0].1, &none()) else {
            panic!()
        };
        assert_eq!(got.len(), LIST_MAX);
        assert_eq!(
            got.last().unwrap(),
            &format!("and {} more", 65_535 - (LIST_MAX - 1))
        );
        let long = "x".repeat(2 * FRAME_MAX);
        // texts past the cap, in lists past theirs: over the limit uncapped (300 x 10 KB), small to build
        let mid = "y".repeat(10_000);
        for m in [
            Host::Ended {
                status: 0,
                kind: EndKind::NotStarted,
                text: long.clone(),
            },
            Host::Notice(long.clone()),
            Host::Log {
                level: LogLevel::Info,
                target: long.clone(),
                message: long.clone(),
                fields: vec![(mid.clone(), mid.clone()); 300],
            },
            Host::Command {
                call: 1,
                args: vec![mid.clone(); 300],
            },
        ] {
            let f = m.encode();
            assert!(f.len() - 4 <= FRAME_MAX, "{}", m.ty());
            assert_eq!(frames(&f).len(), 1);
        }
        let f = Client::CommandResult {
            call: 1,
            status: 0,
            output: vec![0; 2 * FRAME_MAX],
        }
        .encode();
        assert!(f.len() - 4 <= FRAME_MAX);
    }
}
