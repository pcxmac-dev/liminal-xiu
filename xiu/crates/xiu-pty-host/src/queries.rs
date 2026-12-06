//! The queries that reach the recorder, found across chunk boundaries, and the answers Xiu will give (design
//! §5.12), so C1 records who answers what: if the program then reads the recorder's answer (its cursor answer is a
//! marker position, not a real one), the query reached Xiu; if it reads another, conhost answered it itself.
//!
//! Every answer is built from parsed numbers, never from bytes copied out of the stream (§5.12).

/// A query seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// CSI c, CSI 0 c.
    Da1,
    /// CSI > c, CSI > 0 c.
    Da2,
    /// CSI 5 n.
    Status,
    /// CSI 6 n.
    Cursor,
    /// CSI ? 6 n.
    CursorDec,
    /// OSC 10 ; ?
    Foreground,
    /// OSC 11 ; ?
    Background,
    /// OSC 4 ; N ; ?
    Palette(u8),
    /// OSC 20462 ; q: objects' question (the C1 addendum; planning/logs/2026-12-05/terminal-objects/design.md §3.2).
    Objects,
}

/// Objects' answer to `OSC 20462 ; q`, from that design's constants (§3.2, question 5): the in-band cap of 1 MiB,
/// the kinds carried in band, one cell a placeholder. The cell size is the recorder's stand-in: it has no window.
const OBJECTS_IN: u32 = 1 << 20;
const OBJECTS_KINDS: &str = "png,qoi,table";
const RECORDER_CELL: (u16, u16) = (10, 20);

impl Query {
    pub fn name(&self) -> String {
        match self {
            Query::Da1 => "DA1".into(),
            Query::Da2 => "DA2".into(),
            Query::Status => "DSR5".into(),
            Query::Cursor => "CPR".into(),
            Query::CursorDec => "DECXCPR".into(),
            Query::Foreground => "OSC10?".into(),
            Query::Background => "OSC11?".into(),
            Query::Palette(n) => format!("OSC4;{n}?"),
            Query::Objects => "OSC20462;q".into(),
        }
    }

    /// Xiu's answer; the cursor's is `cursor` (row, column), the recorder's marker or its start position.
    pub fn answer(&self, cursor: (u16, u16)) -> Vec<u8> {
        let (row, col) = cursor;
        match self {
            Query::Da1 => b"\x1b[?62;22c".to_vec(),
            Query::Da2 => b"\x1b[>1;277;0c".to_vec(),
            Query::Status => b"\x1b[0n".to_vec(),
            Query::Cursor => format!("\x1b[{row};{col}R").into_bytes(),
            Query::CursorDec => format!("\x1b[?{row};{col};1R").into_bytes(),
            Query::Foreground => b"\x1b]10;rgb:d0d0/d0d0/d0d0\x1b\\".to_vec(),
            Query::Background => b"\x1b]11;rgb:1010/1010/1010\x1b\\".to_vec(),
            Query::Palette(n) => format!("\x1b]4;{n};rgb:8080/0000/0000\x1b\\").into_bytes(),
            Query::Objects => {
                let (w, h) = RECORDER_CELL;
                format!(
                    "\x1b]20462;ok;v=1;in={OBJECTS_IN};k={OBJECTS_KINDS};cell={w}x{h};pw=1\x1b\\"
                )
                .into_bytes()
            }
        }
    }
}

/// The longest sequence followed; a longer one is let go.
const MAX: usize = 256;

#[derive(Debug, Default)]
enum State {
    #[default]
    Ground,
    Esc,
    Csi(Vec<u8>),
    Osc(Vec<u8>),
    OscEsc(Vec<u8>),
}

/// Follows the output chunk by chunk.
#[derive(Debug, Default)]
pub struct Scanner {
    state: State,
}

impl Scanner {
    /// The queries ended in `chunk`, in order.
    pub fn scan(&mut self, chunk: &[u8]) -> Vec<Query> {
        let mut found = Vec::new();
        for &b in chunk {
            self.state = match std::mem::take(&mut self.state) {
                State::Ground => {
                    if b == 0x1b {
                        State::Esc
                    } else {
                        State::Ground
                    }
                }
                State::Esc => match b {
                    b'[' => State::Csi(Vec::new()),
                    b']' => State::Osc(Vec::new()),
                    0x1b => State::Esc,
                    _ => State::Ground,
                },
                State::Csi(mut buf) => match b {
                    0x40..=0x7e => {
                        found.extend(csi(&buf, b));
                        State::Ground
                    }
                    0x1b => State::Esc,
                    0x20..=0x3f if buf.len() < MAX => {
                        buf.push(b);
                        State::Csi(buf)
                    }
                    _ => State::Ground,
                },
                State::Osc(mut buf) => match b {
                    0x07 => {
                        found.extend(osc(&buf));
                        State::Ground
                    }
                    0x1b => State::OscEsc(buf),
                    0x18 | 0x1a => State::Ground,
                    _ if buf.len() < MAX => {
                        buf.push(b);
                        State::Osc(buf)
                    }
                    _ => State::Ground,
                },
                State::OscEsc(buf) => match b {
                    b'\\' => {
                        found.extend(osc(&buf));
                        State::Ground
                    }
                    b'[' => State::Csi(Vec::new()),
                    b']' => State::Osc(Vec::new()),
                    _ => State::Ground,
                },
            };
        }
        found
    }
}

fn csi(params: &[u8], fin: u8) -> Option<Query> {
    match (params, fin) {
        (b"" | b"0", b'c') => Some(Query::Da1),
        (b">" | b">0", b'c') => Some(Query::Da2),
        (b"5", b'n') => Some(Query::Status),
        (b"6", b'n') => Some(Query::Cursor),
        (b"?6", b'n') => Some(Query::CursorDec),
        _ => None,
    }
}

fn osc(body: &[u8]) -> Option<Query> {
    match body {
        b"10;?" => Some(Query::Foreground),
        b"11;?" => Some(Query::Background),
        b"20462;q" => Some(Query::Objects),
        _ => {
            let rest = body.strip_prefix(b"4;")?.strip_suffix(b";?")?;
            let n: u8 = std::str::from_utf8(rest).ok()?.parse().ok()?;
            Some(Query::Palette(n))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_query_is_found_and_answered_as_xiu_will() {
        let mut s = Scanner::default();
        let q = s.scan(b"a\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?6n\x1b]10;?\x07\x1b]11;?\x1b\\\x1b]4;1;?\x07\x1b[0c");
        assert_eq!(
            q,
            [
                Query::Da1,
                Query::Da2,
                Query::Status,
                Query::Cursor,
                Query::CursorDec,
                Query::Foreground,
                Query::Background,
                Query::Palette(1),
                Query::Da1
            ]
        );
        assert_eq!(Query::Da1.answer((7, 7)), b"\x1b[?62;22c");
        assert_eq!(Query::Da2.answer((7, 7)), b"\x1b[>1;277;0c");
        assert_eq!(Query::Cursor.answer((12, 1)), b"\x1b[12;1R");
        assert_eq!(Query::CursorDec.answer((7, 7)), b"\x1b[?7;7;1R");
        assert_eq!(
            Query::Palette(200).answer((1, 1)),
            b"\x1b]4;200;rgb:8080/0000/0000\x1b\\"
        );
    }

    /// The C1 addendum: objects' `q` is found and answered as Xiu will answer it once objects land; their other
    /// verbs (a 4 KiB chunk among them) are not questions, and what follows a string past the limit is still read.
    #[test]
    fn objects_q_is_answered_and_their_other_verbs_are_not_questions() {
        let mut s = Scanner::default();
        assert_eq!(s.scan(b"\x1b]20462;q\x1b\\"), [Query::Objects]);
        assert_eq!(s.scan(b"\x1b]20462;q\x07"), [Query::Objects]);
        assert_eq!(
            Query::Objects.answer((7, 7)),
            b"\x1b]20462;ok;v=1;in=1048576;k=png,qoi,table;cell=10x20;pw=1\x1b\\"
        );
        assert_eq!(Query::Objects.name(), "OSC20462;q");
        let mut run = b"\x1b]20462;d;i=1;o=0;".to_vec();
        run.extend("QUJD".repeat(1000).as_bytes());
        run.extend(
            b"\x1b\\\x1b]20462;b;i=1;t=png\x07\x1b]20462;qq\x07\x1b]20462;q;x\x07\x1b]20462;q\x07",
        );
        assert_eq!(s.scan(&run), [Query::Objects]);
    }

    #[test]
    fn a_query_split_across_chunks_is_found_once() {
        let stream = b"x\x1b[?6n y \x1b]11;?\x1b\\\x1b]20462;q\x1b\\";
        for cut in 0..stream.len() {
            let mut s = Scanner::default();
            let mut q = s.scan(&stream[..cut]);
            q.extend(s.scan(&stream[cut..]));
            let want = [Query::CursorDec, Query::Background, Query::Objects];
            assert_eq!(q, want, "cut at {cut}");
        }
    }

    #[test]
    fn other_sequences_and_answers_are_not_queries() {
        let mut s = Scanner::default();
        let q = s.scan(b"\x1b[?62;22c\x1b[12;1R\x1b[1;5n\x1b]0;title\x07\x1b]4;1;rgb:0/0/0\x07\x1b[2J\x1b]4;999;?\x07");
        assert!(q.is_empty(), "{q:?}");
        // an OSC string past the limit is let go, and what follows is read again
        let mut long = b"\x1b]10;".to_vec();
        long.extend(vec![b'x'; 1000]);
        long.extend(b"\x07\x1b[c");
        assert_eq!(s.scan(&long), [Query::Da1]);
    }
}
