//! The OSC reader in front of `vte` (design §5.1).
//!
//! `vte` 0.15 keeps an OSC string in a `Vec` with no limit, dispatches a partial one at CAN or SUB, and keeps at most
//! 16 parameters. So Xiu takes OSC strings out of the stream before `vte` sees them:
//! - **Its rule is `vte`'s own.** ESC moves every `vte` state to Escape, and in Escape `]` begins an OSC string.
//!   Between the two `vte` stays in Escape through C0 controls other than CAN and SUB (it executes them), a further
//!   ESC, DEL and bytes 0x80 to 0xFF; the reader passes those on and waits through them. Any other byte means no OSC.
//! - At that `]` the reader hands `vte` a CAN instead (Escape to ground; Xiu's `execute` ignores CAN) and collects the
//!   string itself.
//! - **The string ends** at BEL, or at ESC (ST, or a new sequence: the ESC goes on to `vte`). CAN or SUB cancel it
//!   unhandled (and go on to `vte`, as without the reader). Other C0 controls inside it are dropped.
//! - **Caps** (question 5): 1 MiB for OSC 52, 4 KiB for the others. Past its cap a string's bytes are dropped until
//!   its end, then it is counted, never handled: nothing of it reaches the screen or `vte`.
//! - Its state carries across chunks.
//! - **A character split across two reads reaches `vte` whole.** `vte` 0.15 drops the next character when a split
//!   one's rest arrives with a further incomplete one behind it (`advance_partial_utf8` answers the bytes it parsed,
//!   not the first character's), so the reader holds an incomplete sequence at a chunk's end until it is whole. A pty
//!   read can end anywhere, so this is the terminal's own need, found by the differential test.

use memchr::memchr3;

/// OSC 52's cap: a program's copy (question 5).
pub const CAP_CLIPBOARD: usize = 1 << 20;
/// Every other OSC string's cap.
pub const CAP_OTHER: usize = 4 << 10;

/// What the reader hands on, beside `vte`'s own callbacks.
pub trait OscSink {
    /// A run of printable ASCII bytes (`0x20..=0x7E`) in Ground state. Returns `true` if handled,
    /// or `false` to fall back to `vte::Parser`.
    #[inline]
    fn print_ascii(&mut self, _bytes: &[u8]) -> bool {
        false
    }
    /// ESC left Ground, including sequences that `vte` will ignore without a dispatch callback.
    fn escape(&mut self) {}
    /// An OSC string begins: the reader hands `vte` a CAN in place of its `]` next.
    fn osc_begin(&mut self) {}
    /// A whole string within its cap; `bel` when BEL ended it (an answer ends as its query did).
    fn osc(&mut self, data: &[u8], bel: bool);
    /// A string past its cap, discarded at its end: its number when it began with one, and its length.
    fn osc_capped(&mut self, num: Option<u32>, len: usize);
    /// A string cut by CAN or SUB.
    fn osc_cancelled(&mut self) {}
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// `vte` is in `Ground` (with no partial UTF-8 sequence buffered in `vte`).
    Ground,
    /// After an ESC that `vte` has: waiting for `]` or an escape transition.
    Escape,
    /// `vte` is in `EscapeIntermediate` (`ESC` followed by `0x20..=0x2F`).
    EscapeIntermediate,
    /// `vte` is in a CSI state (`CsiEntry`, `CsiParam`, `CsiIntermediate`, or `CsiIgnore`).
    Csi,
    /// `vte` is in a DCS or SOS/PM/APC string (`Dcs*` or `SosPmApcString`).
    String,
    /// Collecting an OSC string (`vte` was reset to `Ground` via CAN).
    Osc,
}

/// The reader's number state: the digits before the first `;`.
#[derive(Clone, Copy, Debug)]
enum Num {
    /// the number so far and its count of digits
    Digits(u32, u8),
    Done(Option<u32>),
}

/// The OSC reader: put [`OscReader::advance`] where `vte::Parser::advance` was.
pub struct OscReader {
    state: State,
    buf: Vec<u8>,
    len: usize,
    over: bool,
    num: Num,
    /// An incomplete UTF-8 sequence held from the last chunk's end (at most 3 bytes, a 4th completes it).
    carry: [u8; 4],
    carry_len: usize,
}

impl Default for OscReader {
    fn default() -> Self {
        OscReader {
            state: State::Ground,
            buf: Vec::new(),
            len: 0,
            over: false,
            num: Num::Digits(0, 0),
            carry: [0; 4],
            carry_len: 0,
        }
    }
}

/// The bytes a UTF-8 sequence takes by its first byte; 0 when it is not a lead.
fn utf8_len(lead: u8) -> usize {
    match lead {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    }
}

/// The length of an incomplete UTF-8 sequence at the end of `b`, 0 when there is none.
fn incomplete_tail(b: &[u8]) -> usize {
    let n = b.len();
    for back in 1..=n.min(3) {
        let x = b[n - back];
        if x & 0xC0 == 0x80 {
            continue;
        }
        return if utf8_len(x) > back { back } else { 0 };
    }
    0
}

/// The bytes through which `vte` stays in Escape (and so the reader waits for `]`).
#[inline]
fn stays_in_escape(b: u8) -> bool {
    matches!(b, 0x00..=0x17 | 0x19 | 0x1B..=0x1F | 0x7F..=0xFF)
}

/// Length of the leading contiguous run of printable ASCII bytes (`0x20..=0x7E`), given `bytes` is
/// non-empty and `bytes[0]` is already known to be printable ASCII.
#[inline]
fn ascii_run_len(bytes: &[u8]) -> usize {
    const HI: u64 = 0x8080_8080_8080_8080;
    const LO_20: u64 = 0x2020_2020_2020_2020;
    const LO_01: u64 = 0x0101_0101_0101_0101;
    let n = bytes.len();
    let mut j = 1;
    if j < n && bytes[j].wrapping_sub(0x20) < 0x5F {
        j = 2;
        while j + 8 <= n {
            let w = u64::from_ne_bytes(bytes[j..j + 8].try_into().unwrap());
            if (w | w.wrapping_sub(LO_20) | w.wrapping_add(LO_01)) & HI != 0 {
                break;
            }
            j += 8;
        }
        while j < n && bytes[j].wrapping_sub(0x20) < 0x5F {
            j += 1;
        }
    }
    j
}

/// Scans a CSI sequence from `start` until a byte that exits CSI (`Ground` or `Escape`).
/// Returns `Some((index, next_state))` for the exiting byte, or `None` if CSI stays open.
#[inline]
fn scan_csi(bytes: &[u8], start: usize) -> Option<(usize, State)> {
    let mut j = start;
    let n = bytes.len();
    while j < n {
        let b = bytes[j];
        if matches!(b, 0x18 | 0x1A | 0x40..=0x7E) {
            return Some((j, State::Ground));
        }
        if b == 0x1B {
            return Some((j, State::Escape));
        }
        j += 1;
    }
    None
}

impl OscReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether an OSC string is being collected (for tests and the bench).
    pub fn in_string(&self) -> bool {
        self.state == State::Osc
    }

    fn cap(&self) -> usize {
        match self.num {
            Num::Done(Some(52)) => CAP_CLIPBOARD,
            _ => CAP_OTHER,
        }
    }

    fn feed_num(&mut self, chunk: &[u8]) {
        let Num::Digits(mut n, mut k) = self.num else {
            return;
        };
        for &b in chunk {
            match b {
                b'0'..=b'9' if k < 10 => {
                    n = n.saturating_mul(10).saturating_add((b - b'0') as u32);
                    k += 1;
                }
                b';' => {
                    self.num = Num::Done((k > 0).then_some(n));
                    return;
                }
                _ => {
                    self.num = Num::Done(None);
                    return;
                }
            }
        }
        self.num = Num::Digits(n, k);
    }

    fn take(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        self.feed_num(chunk);
        self.len += chunk.len();
        if self.over {
            return;
        }
        if self.buf.len() + chunk.len() > self.cap() {
            self.over = true;
            self.buf.clear();
        } else {
            self.buf.extend_from_slice(chunk);
        }
    }

    fn finish<S: OscSink>(&mut self, sink: &mut S, bel: bool) {
        if let Num::Digits(n, k) = self.num {
            self.num = Num::Done((k > 0).then_some(n));
        }
        if self.over {
            let num = match self.num {
                Num::Done(n) => n,
                Num::Digits(..) => None,
            };
            sink.osc_capped(num, self.len);
        } else {
            sink.osc(&self.buf, bel);
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.buf.clear();
        if self.buf.capacity() > 64 << 10 {
            self.buf.shrink_to(CAP_OTHER);
        }
        self.len = 0;
        self.over = false;
        self.num = Num::Digits(0, 0);
    }

    /// Feeds `bytes` through the reader into `parser` and `perf`.
    pub fn advance<P: vte::Perform + OscSink>(
        &mut self,
        parser: &mut vte::Parser,
        perf: &mut P,
        bytes: &[u8],
    ) {
        let n = bytes.len();
        let mut i = 0;
        if self.carry_len > 0 {
            debug_assert_eq!(self.state, State::Ground);
            let need = utf8_len(self.carry[0]);
            while i < n && self.carry_len < need && bytes[i] & 0xC0 == 0x80 {
                self.carry[self.carry_len] = bytes[i];
                self.carry_len += 1;
                i += 1;
            }
            if i == n && self.carry_len < need {
                return;
            }
            // whole, or cut by a byte that is not a continuation: vte gets it in one call either way
            let held = self.carry;
            let k = std::mem::take(&mut self.carry_len);
            parser.advance(perf, &held[..k]);
            if k < need && bytes[i] < 0x80 && bytes[i] != 0x1B {
                // `held[..k]` may have left `vte` in its partial-UTF-8 state; hand it the cutting
                // ASCII byte so `vte` flushes U+FFFD, handles the byte, and returns to Ground.
                parser.advance(perf, &bytes[i..i + 1]);
                i += 1;
            }
        }
        while i < n {
            match self.state {
                State::Ground => {
                    let b = bytes[i];
                    if b.wrapping_sub(0x20) < 0x5F {
                        let len = ascii_run_len(&bytes[i..]);
                        let run = &bytes[i..i + len];
                        if !perf.print_ascii(run) {
                            parser.advance(perf, run);
                        }
                        i += len;
                    } else if b == 0x1B {
                        perf.escape();
                        match bytes.get(i + 1).copied() {
                            Some(b'[') => match scan_csi(bytes, i + 2) {
                                Some((end, next_state)) => {
                                    parser.advance(perf, &bytes[i..=end]);
                                    self.state = next_state;
                                    i = end + 1;
                                }
                                None => {
                                    parser.advance(perf, &bytes[i..n]);
                                    self.state = State::Csi;
                                    return;
                                }
                            },
                            Some(
                                0x18
                                | 0x1A
                                | 0x30..=0x4F
                                | 0x51..=0x57
                                | 0x59
                                | 0x5A
                                | 0x5C
                                | 0x60..=0x7E,
                            ) => {
                                // Single-byte ESC dispatch (e.g. ESC \, ESC 7, ESC 8, ESC M, ESC c)
                                // or ESC CAN/SUB: `vte` handles both and stays in Ground.
                                parser.advance(perf, &bytes[i..i + 2]);
                                i += 2;
                            }
                            _ => {
                                parser.advance(perf, &bytes[i..i + 1]);
                                self.state = State::Escape;
                                i += 1;
                            }
                        }
                    } else if b < 0x20 {
                        // C0 controls in Ground (not ESC): `vte` executes each and stays in Ground.
                        perf.execute(b);
                        i += 1;
                        while i < n && bytes[i] < 0x20 && bytes[i] != 0x1B {
                            perf.execute(bytes[i]);
                            i += 1;
                        }
                    } else if b == 0x7F {
                        // DEL in Ground: `vte` 0.15 prints it (as U+007F) and stays in Ground, so hand it on.
                        parser.advance(perf, &bytes[i..i + 1]);
                        i += 1;
                    } else {
                        // Non-ASCII (`0x80..=0xFF`) in Ground: scan contiguous non-ASCII bytes and
                        // hand them to `vte` as one UTF-8 chunk, holding an incomplete tail across
                        // chunk boundaries.
                        let mut j = i + 1;
                        while j < n && bytes[j] >= 0x80 {
                            j += 1;
                        }
                        if j == n {
                            let rest = &bytes[i..n];
                            let tail = incomplete_tail(rest);
                            if tail < rest.len() {
                                parser.advance(perf, &rest[..rest.len() - tail]);
                            }
                            self.carry[..tail].copy_from_slice(&rest[rest.len() - tail..]);
                            self.carry_len = tail;
                            return;
                        }
                        let tail = incomplete_tail(&bytes[i..j]);
                        if tail > 0 && bytes[j] != 0x1B {
                            // Include the single following ASCII byte (not ESC) so `vte` flushes
                            // U+FFFD, handles that byte, and is guaranteed back in Ground.
                            parser.advance(perf, &bytes[i..=j]);
                            i = j + 1;
                        } else {
                            // Either `&bytes[i..j]` ends in Ground (`tail == 0`), or `bytes[j]` is
                            // ESC (the next iteration hands ESC to `vte`, which flushes U+FFFD and
                            // enters Escape).
                            parser.advance(perf, &bytes[i..j]);
                            i = j;
                        }
                    }
                }
                State::Escape => {
                    let b = bytes[i];
                    if b == b']' {
                        perf.osc_begin();
                        parser.advance(perf, &[0x18]);
                        self.reset();
                        self.state = State::Osc;
                        i += 1;
                    } else if stays_in_escape(b) {
                        let mut j = i + 1;
                        while j < n && stays_in_escape(bytes[j]) {
                            j += 1;
                        }
                        parser.advance(perf, &bytes[i..j]);
                        i = j;
                    } else if b == b'[' {
                        match scan_csi(bytes, i + 1) {
                            Some((end, next_state)) => {
                                parser.advance(perf, &bytes[i..=end]);
                                self.state = next_state;
                                i = end + 1;
                            }
                            None => {
                                parser.advance(perf, &bytes[i..n]);
                                self.state = State::Csi;
                                return;
                            }
                        }
                    } else if matches!(b, b'P' | b'X' | b'^' | b'_') {
                        parser.advance(perf, &bytes[i..i + 1]);
                        self.state = State::String;
                        i += 1;
                    } else if matches!(b, 0x20..=0x2F) {
                        parser.advance(perf, &bytes[i..i + 1]);
                        self.state = State::EscapeIntermediate;
                        i += 1;
                    } else {
                        // CAN, SUB, or any single-byte ESC final: `vte` returns to Ground.
                        parser.advance(perf, &bytes[i..i + 1]);
                        self.state = State::Ground;
                        i += 1;
                    }
                }
                State::EscapeIntermediate => {
                    let mut j = i;
                    while j < n {
                        let b = bytes[j];
                        if matches!(b, 0x18 | 0x1A | 0x30..=0x7E) {
                            parser.advance(perf, &bytes[i..=j]);
                            self.state = State::Ground;
                            i = j + 1;
                            break;
                        }
                        if b == 0x1B {
                            parser.advance(perf, &bytes[i..=j]);
                            self.state = State::Escape;
                            i = j + 1;
                            break;
                        }
                        j += 1;
                    }
                    if j == n {
                        parser.advance(perf, &bytes[i..n]);
                        return;
                    }
                }
                State::Csi => match scan_csi(bytes, i) {
                    Some((end, next_state)) => {
                        parser.advance(perf, &bytes[i..=end]);
                        self.state = next_state;
                        i = end + 1;
                    }
                    None => {
                        parser.advance(perf, &bytes[i..n]);
                        return;
                    }
                },
                State::String => match memchr3(0x1B, 0x18, 0x1A, &bytes[i..]) {
                    None => {
                        parser.advance(perf, &bytes[i..]);
                        return;
                    }
                    Some(k) => {
                        let end = i + k;
                        parser.advance(perf, &bytes[i..=end]);
                        self.state = if bytes[end] == 0x1B {
                            State::Escape
                        } else {
                            State::Ground
                        };
                        i = end + 1;
                    }
                },
                State::Osc => {
                    let mut j = i;
                    while j < n && bytes[j] >= 0x20 {
                        j += 1;
                    }
                    self.take(&bytes[i..j]);
                    if j == n {
                        return;
                    }
                    match bytes[j] {
                        0x07 => {
                            self.finish(perf, true);
                            self.state = State::Ground;
                            i = j + 1;
                        }
                        0x1B => {
                            self.finish(perf, false);
                            // the ESC goes on to vte: ST's `\` then, or a new sequence
                            self.state = State::Ground;
                            i = j;
                        }
                        0x18 | 0x1A => {
                            self.reset();
                            perf.osc_cancelled();
                            parser.advance(perf, &bytes[j..j + 1]);
                            self.state = State::Ground;
                            i = j + 1;
                        }
                        _ => i = j + 1,
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use vte::{Params, Perform};

    /// Every callback, as data.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Ev {
        Print(char),
        Exec(u8),
        Hook(Vec<Vec<u16>>, Vec<u8>, bool, char),
        Put(u8),
        Unhook,
        Csi(Vec<Vec<u16>>, Vec<u8>, bool, char),
        Esc(Vec<u8>, bool, u8),
        /// vte's own OSC (without the reader): its parameters joined by `;` again
        VteOsc(Vec<u8>, bool),
        /// the reader's
        Osc(Vec<u8>, bool),
        Capped(Option<u32>, usize),
        Cancelled,
    }

    #[derive(Default)]
    pub struct Rec {
        pub ev: Vec<Ev>,
        drop_can: bool,
    }

    fn params(p: &Params) -> Vec<Vec<u16>> {
        p.iter().map(|s| s.to_vec()).collect()
    }

    impl Perform for Rec {
        fn print(&mut self, c: char) {
            self.ev.push(Ev::Print(c));
        }
        fn execute(&mut self, b: u8) {
            if self.drop_can && b == 0x18 {
                self.drop_can = false;
                return;
            }
            self.ev.push(Ev::Exec(b));
        }
        fn hook(&mut self, p: &Params, i: &[u8], ig: bool, a: char) {
            self.ev.push(Ev::Hook(params(p), i.to_vec(), ig, a));
        }
        fn put(&mut self, b: u8) {
            self.ev.push(Ev::Put(b));
        }
        fn unhook(&mut self) {
            self.ev.push(Ev::Unhook);
        }
        fn osc_dispatch(&mut self, p: &[&[u8]], bel: bool) {
            self.ev.push(Ev::VteOsc(p.join(&b';'), bel));
        }
        fn csi_dispatch(&mut self, p: &Params, i: &[u8], ig: bool, a: char) {
            self.ev.push(Ev::Csi(params(p), i.to_vec(), ig, a));
        }
        fn esc_dispatch(&mut self, i: &[u8], ig: bool, b: u8) {
            self.ev.push(Ev::Esc(i.to_vec(), ig, b));
        }
    }

    impl OscSink for Rec {
        fn print_ascii(&mut self, bytes: &[u8]) -> bool {
            for &b in bytes {
                self.ev.push(Ev::Print(b as char));
            }
            true
        }
        fn osc_begin(&mut self) {
            self.drop_can = true;
        }
        fn osc(&mut self, data: &[u8], bel: bool) {
            self.ev.push(Ev::Osc(data.to_vec(), bel));
        }
        fn osc_capped(&mut self, num: Option<u32>, len: usize) {
            self.ev.push(Ev::Capped(num, len));
        }
        fn osc_cancelled(&mut self) {
            self.ev.push(Ev::Cancelled);
        }
    }

    pub fn through_reader(chunks: &[&[u8]]) -> Vec<Ev> {
        let mut parser = vte::Parser::new();
        let mut reader = OscReader::new();
        let mut rec = Rec::default();
        for c in chunks {
            reader.advance(&mut parser, &mut rec, c);
        }
        rec.ev
    }

    fn vte_alone(bytes: &[u8]) -> Vec<Ev> {
        vte_alone_chunked(&[bytes])
    }

    /// vte 0.15 alone loses a character after one split across chunks (the reason the reader holds a split
    /// character back); with the reader in front nothing is lost.
    #[test]
    fn a_character_split_across_reads_is_never_lost() {
        let s = "\u{303}e\u{301}x".as_bytes();
        let prints = |ev: Vec<Ev>| -> String {
            ev.iter()
                .filter_map(|e| match e {
                    Ev::Print(c) => Some(*c),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            prints(vte_alone_chunked(&[&s[..1], &s[1..]])),
            "\u{303}\u{301}x"
        );
        for k in 0..=s.len() {
            assert_eq!(
                prints(through_reader(&[&s[..k], &s[k..]])),
                "\u{303}e\u{301}x",
                "split at {k}"
            );
        }
        // an incomplete sequence cut by another byte is vte's to replace, as when whole
        let bad = b"a\xe2\x82xb\xe2";
        assert_eq!(
            not_osc(&through_reader(&[&bad[..2], &bad[2..]])),
            not_osc(&vte_alone(bad))
        );
    }

    fn vte_alone_chunked(chunks: &[&[u8]]) -> Vec<Ev> {
        let mut parser = vte::Parser::new();
        let mut rec = Rec::default();
        for c in chunks {
            parser.advance(&mut rec, c);
        }
        rec.ev
    }

    fn not_osc(ev: &[Ev]) -> Vec<Ev> {
        ev.iter()
            .filter(|e| {
                !matches!(
                    e,
                    Ev::VteOsc(..) | Ev::Osc(..) | Ev::Capped(..) | Ev::Cancelled
                )
            })
            .cloned()
            .collect()
    }

    fn oscs(ev: &[Ev]) -> Vec<Ev> {
        ev.iter()
            .filter(|e| matches!(e, Ev::Osc(..) | Ev::Capped(..) | Ev::Cancelled))
            .cloned()
            .collect()
    }

    #[test]
    fn each_terminator() {
        let ev =
            through_reader(&[b"a\x1b]2;bel\x07b\x1b]2;st\x1b\\c\x1b]2;cut\x18d\x1b]2;sub\x1ae"]);
        assert_eq!(
            oscs(&ev),
            vec![
                Ev::Osc(b"2;bel".to_vec(), true),
                Ev::Osc(b"2;st".to_vec(), false),
                Ev::Cancelled,
                Ev::Cancelled
            ]
        );
        // what is not OSC is exactly vte's
        let alone = vte_alone(b"a\x1b]2;bel\x07b\x1b]2;st\x1b\\c\x1b]2;cut\x18d\x1b]2;sub\x1ae");
        assert_eq!(not_osc(&ev), not_osc(&alone));
        // an ESC that ends a string begins the next sequence
        let ev = through_reader(&[b"\x1b]0;t\x1b[1m"]);
        assert_eq!(
            ev,
            vec![
                Ev::Osc(b"0;t".to_vec(), false),
                Ev::Csi(vec![vec![1]], vec![], false, 'm')
            ]
        );
    }

    #[test]
    fn split_at_every_byte() {
        let s: &[u8] = b"x\x1b]8;id=a;https://h/a;b\x1b\\y\x1b\r]0;t\x07\x1b(]z\x1b]52;c;QUJD\x07";
        let whole = through_reader(&[s]);
        for k in 0..=s.len() {
            assert_eq!(through_reader(&[&s[..k], &s[k..]]), whole, "split at {k}");
        }
        let one: Vec<&[u8]> = s.chunks(1).collect();
        assert_eq!(through_reader(&one), whole);
        // `ESC (` then `]` is no OSC (vte dispatches `ESC ( ]`)
        assert!(whole.contains(&Ev::Esc(vec![b'('], false, b']')));
        // CR between ESC and `]` is executed and the OSC still begins
        assert!(whole.contains(&Ev::Osc(b"0;t".to_vec(), true)));
    }

    /// ESC followed by each kind of byte before `]`: exactly vte's own rule.
    #[test]
    fn esc_then_each_byte_before_the_bracket() {
        for b in 0u8..=255 {
            let s = [b'a', 0x1B, b, b']', b'0', b';', b'T', 0x07, b'z'];
            let ev = through_reader(&[&s]);
            let alone = vte_alone(&s);
            assert_eq!(not_osc(&ev), not_osc(&alone), "byte {b:#04x}");
            let theirs: Vec<Ev> = alone
                .iter()
                .filter_map(|e| match e {
                    Ev::VteOsc(d, bel) => Some(Ev::Osc(d.clone(), *bel)),
                    _ => None,
                })
                .collect();
            assert_eq!(oscs(&ev), theirs, "byte {b:#04x}");
        }
    }

    #[test]
    fn caps_hold_and_nothing_past_one_reaches_vte() {
        let mut s = b"\x1b]2;".to_vec();
        s.extend(std::iter::repeat_n(b'A', CAP_OTHER + 10));
        s.extend_from_slice(b"\x07ok");
        let ev = through_reader(&[&s]);
        assert_eq!(
            ev,
            vec![
                Ev::Capped(Some(2), CAP_OTHER + 12),
                Ev::Print('o'),
                Ev::Print('k')
            ]
        );
        // exactly at the cap is kept
        let mut s = b"\x1b]2;".to_vec();
        s.extend(std::iter::repeat_n(b'A', CAP_OTHER - 2));
        s.push(0x07);
        assert!(matches!(&through_reader(&[&s])[..], [Ev::Osc(d, true)] if d.len() == CAP_OTHER));
        // OSC 52 may take 1 MiB, then is capped too
        let mut s = b"\x1b]52;c;".to_vec();
        s.extend(std::iter::repeat_n(b'Q', CAP_CLIPBOARD - 5));
        s.push(0x07);
        assert!(
            matches!(&through_reader(&[&s])[..], [Ev::Osc(d, true)] if d.len() == CAP_CLIPBOARD)
        );
        let mut s = b"\x1b]52;c;".to_vec();
        s.extend(std::iter::repeat_n(b'Q', 8 << 20));
        s.push(0x07);
        assert!(matches!(
            &through_reader(&[&s])[..],
            [Ev::Capped(Some(52), _)]
        ));
    }

    /// The differential run (design §5.1): generated streams through the reader and through vte alone; every callback
    /// but the OSC ones is the same, and every OSC within its cap is the same string.
    #[test]
    fn differential_against_vte_alone() {
        let mut rng = crate::testing::Rng(0x5EED_0231);
        for round in 0..300 {
            let s = crate::testing::structured(&mut rng, 4000);
            let chunks: Vec<&[u8]> = s.chunks(1 + (round % 97)).collect();
            // vte alone gets the stream whole: the reader in front of it, in chunks, must give the same
            let alone = vte_alone(&s);
            let ev = through_reader(&chunks);
            let (a, b) = (not_osc(&ev), not_osc(&alone));
            if a != b {
                let k = a
                    .iter()
                    .zip(&b)
                    .position(|(x, y)| x != y)
                    .unwrap_or(a.len().min(b.len()));
                let lo = k.saturating_sub(6);
                panic!(
                    "round {round} at {k}: ours {:?} vte {:?}",
                    &a[lo..(k + 4).min(a.len())],
                    &b[lo..(k + 4).min(b.len())]
                );
            }
            // vte also dispatches a string CAN or SUB cut, then executes the CAN; the reader cancels it. A string that
            // ESC ended, with a CAN after the ESC, looks the same from vte's side: either may be missing from ours.
            let theirs: Vec<(Vec<u8>, bool)> = alone
                .iter()
                .enumerate()
                .filter_map(|(k, e)| match (e, alone.get(k + 1)) {
                    (Ev::VteOsc(d, false), Some(Ev::Exec(0x18 | 0x1A))) => Some((d.clone(), true)),
                    (Ev::VteOsc(d, _), _) => Some((d.clone(), false)),
                    _ => None,
                })
                .collect();
            let ours: Vec<Vec<u8>> = ev
                .iter()
                .filter_map(|e| match e {
                    Ev::Osc(d, _) => Some(d.clone()),
                    _ => None,
                })
                .collect();
            // ours must be theirs with some of the doubtful ones left out
            let (n, m) = (theirs.len(), ours.len());
            let mut can = vec![vec![false; m + 1]; n + 1];
            can[n][m] = true;
            for i in (0..n).rev() {
                for j in (0..=m).rev() {
                    let take = j < m && theirs[i].0 == ours[j] && can[i + 1][j + 1];
                    let skip = theirs[i].1 && can[i + 1][j];
                    can[i][j] = take || skip;
                }
            }
            assert!(can[0][0], "round {round}: the OSC strings differ");
        }
    }

    /// `ascii_run_len` stops at every non-printable byte (control, DEL, non-ASCII) across SWAR
    /// word boundaries, and `OscReader` hands only Ground printable ASCII runs to `print_ascii`.
    #[test]
    fn ascii_run_len_and_span_routing_boundaries() {
        for stop in [0x00u8, 0x0A, 0x0D, 0x1B, 0x1F, 0x7F, 0x80, 0xC2, 0xFF] {
            for pos in 1..24 {
                let mut buf = vec![b'~'; 32];
                buf[0] = b' ';
                buf[pos] = stop;
                assert_eq!(ascii_run_len(&buf), pos, "stop={stop:#04x} at pos={pos}");
            }
        }
        let all = vec![b'A'; 25];
        assert_eq!(ascii_run_len(&all), 25);

        #[derive(Default)]
        struct SpanRec {
            spans: Vec<Vec<u8>>,
            prints: Vec<char>,
        }
        impl Perform for SpanRec {
            fn print(&mut self, c: char) {
                self.prints.push(c);
            }
        }
        impl OscSink for SpanRec {
            fn print_ascii(&mut self, bytes: &[u8]) -> bool {
                self.spans.push(bytes.to_vec());
                true
            }
            fn osc(&mut self, _data: &[u8], _bel: bool) {}
            fn osc_capped(&mut self, _num: Option<u32>, _len: usize) {}
        }

        let mut parser = vte::Parser::new();
        let mut reader = OscReader::new();
        let mut rec = SpanRec::default();
        reader.advance(
            &mut parser,
            &mut rec,
            b"hello world\x1b[31mred\r\n\x1b]2;title\x07\x1bP$qm\x1b\\\x1b_apc\x1b\\next",
        );
        assert_eq!(
            rec.spans,
            vec![b"hello world".to_vec(), b"red".to_vec(), b"next".to_vec()]
        );
        assert!(rec.prints.is_empty());
    }
}
