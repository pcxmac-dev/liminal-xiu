//! The decisions behind a tab's threads (design §3.2), kept apart from the threads so each is tested by its order,
//! with no thread, pipe or process:
//!
//! - [`Outbox`]: what the writer sends next. Rule 3: putting something in a queue never blocks (replies drop and are
//!   counted when their 64 KiB are full; your input passes an admission rule against its 1 MiB). Rule 4: replies
//!   only between input items, never inside a paste, nor between a paste cut short and its closing bracket. Rule 5:
//!   Ctrl+C behind a queued paste drops its unsent rest, finishes its bracket if one is open (the unsent rest of it,
//!   never a second one), then sends 0x03. A resize goes ahead of the next write, and the close waits for a resize
//!   in flight;
//! - [`CloseGate`]: rule 6, `ClosePseudoConsole` only once the session has produced output or [`CLOSE_AFTER`] has
//!   passed;
//! - [`WakeFlag`]: rule 8, one wake of the UI pending at a time, however fast output comes;
//! - [`FairLock`]: rule 2, the tab's lock let go fairly after each chunk, so a flood never starves the UI thread;
//! - [`Clock`]: the time the rules read, a fake one in the tests.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::size::Size;

/// The most the reader takes in one read, and parses under the tab's lock at once (rule 2).
pub const READ_CHUNK: usize = 64 * 1024;
/// The input queue: your keys and pastes (rule 3).
pub const INPUT_CAP: usize = 1024 * 1024;
/// The reply queue: the emulator's answers to DA, DSR, CPR, DECRQM and the OSC queries (rule 3).
pub const REPLY_CAP: usize = 64 * 1024;
/// The largest paste (question 5 (a)): a larger one is refused in words.
pub const PASTE_CAP: usize = 1024 * 1024;
/// The most the writer writes at once, so Ctrl+C and a resize can come between two parts of a paste.
pub const WRITE_CHUNK: usize = 4096;
/// How long a session may go without output before its pseudoconsole may be closed anyway (rule 6). C1 closed 4 of 4
/// sessions wrongly before any output (0xC0000142 inbox; a close Microsoft's ConPTY ignored), so this fallback is
/// long: a host silent for 10 s is broken rather than slow, and [`CLOSE_WATCH`] then catches a close that did
/// nothing. The close waits on the closer thread; the tab can leave the screen at once.
pub const CLOSE_AFTER: Duration = Duration::from_secs(10);
/// How long a child may outlive its pseudoconsole's close before the session says so
/// ([`crate::session::Event::CloseIgnored`]): the window then asks you before it ends the tab's job.
pub const CLOSE_WATCH: Duration = Duration::from_secs(10);

/// Bracketed paste's start and end (mode 2004).
pub const PASTE_START: &[u8] = b"\x1b[200~";
pub const PASTE_END: &[u8] = b"\x1b[201~";
/// Ctrl+C.
pub const INTERRUPT: u8 = 0x03;

/// The time the rules read: monotonic, from any start.
pub trait Clock: Send + Sync {
    fn now(&self) -> Duration;
}

/// The real clock.
pub struct SystemClock(Instant);

impl SystemClock {
    pub fn new() -> Self {
        Self(Instant::now())
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// What the UI thread's admission rule said of a key or a paste (rule 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    /// Queued.
    Queued,
    /// A paste that does not fit yet: it waits for room, which the tab's chrome shows.
    Wait,
    /// A paste larger than question 5's cap: refused in words.
    Refused,
    /// A key that did not fit: dropped, and the tab flashes once.
    Dropped,
}

/// What the writer does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `ResizePseudoConsole` (or `TIOCSWINSZ`).
    Resize(Size),
    /// These bytes to the pty.
    Write(Vec<u8>),
}

/// An input item: its bytes as they go to the pty (a bracketed paste's brackets included), how many are sent, and
/// whether it is a paste (bracketed or not).
#[derive(Debug)]
struct Item {
    bytes: Vec<u8>,
    sent: usize,
    paste: Option<bool>,
    /// A pty host's raw input from its stream ([`Outbox::raw`]): counted in [`Outbox::raw_taken`].
    raw: bool,
}

/// Where the raw input written so far stands with bracketed paste's markers: whether a paste is open, and the end of
/// what was written when it is the start of a marker cut by a part's edge. The host's own Ctrl+C reads it to finish
/// a paste it cuts short ([`Outbox::interrupt_raw`]).
#[derive(Debug, Default)]
struct Marks {
    open: bool,
    tail: Vec<u8>,
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

impl Marks {
    fn feed(&mut self, bytes: &[u8]) {
        if self.tail.is_empty() && !bytes.contains(&0x1b) {
            return;
        }
        let mut buf = std::mem::take(&mut self.tail);
        buf.extend_from_slice(bytes);
        match (rfind(&buf, PASTE_START), rfind(&buf, PASTE_END)) {
            (Some(s), Some(e)) => self.open = s > e,
            (Some(_), None) => self.open = true,
            (None, Some(_)) => self.open = false,
            (None, None) => {}
        }
        for k in (1..PASTE_START.len().min(buf.len() + 1)).rev() {
            let end = &buf[buf.len() - k..];
            if PASTE_START.starts_with(end) || PASTE_END.starts_with(end) {
                self.tail = end.to_vec();
                break;
            }
        }
    }

    /// What finishes the paste when the raw input from `head` on (its first bytes) is dropped: the rest of a marker
    /// cut at the edge, then the closing bracket if a paste is open.
    fn ending(&self, head: &[u8]) -> Vec<u8> {
        let mut ending = Vec::new();
        let mut open = self.open;
        if !self.tail.is_empty() {
            let need = PASTE_START.len() - self.tail.len();
            if head.len() >= need {
                let whole = [self.tail.as_slice(), &head[..need]].concat();
                if whole == PASTE_START || whole == PASTE_END {
                    ending.extend_from_slice(&head[..need]);
                    open = whole == PASTE_START;
                }
            }
        }
        if open {
            ending.extend_from_slice(PASTE_END);
        }
        ending
    }
}

/// What the writer sends, in the order §3.2 sets.
#[derive(Debug, Default)]
pub struct Outbox {
    input: VecDeque<Item>,
    /// Bytes of the input queue not yet written (the item being written included).
    input_bytes: usize,
    /// The item being written, once its first part has gone.
    current: Option<Item>,
    replies: VecDeque<Vec<u8>>,
    reply_bytes: usize,
    resize: Option<Size>,
    /// A size handed to the writer and not yet applied: the close waits for it (`ResizePseudoConsole` and
    /// `ClosePseudoConsole` must never overlap on one pseudoconsole).
    resizing: bool,
    stopped: bool,
    /// Raw input handed to the writer or dropped ([`Outbox::raw_taken`]).
    raw_taken: u64,
    marks: Marks,
    /// Replies dropped because their queue was full, and their bytes (`term.cap`); never those refused after
    /// [`Outbox::stop`], which the close drained rather than the queue dropped.
    pub replies_dropped: u64,
    pub reply_bytes_dropped: u64,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// A key's bytes: queued when they fit, else dropped.
    pub fn key(&mut self, bytes: &[u8]) -> Admit {
        if self.stopped || self.input_bytes + bytes.len() > INPUT_CAP {
            return Admit::Dropped;
        }
        self.push_input(bytes.to_vec(), None);
        Admit::Queued
    }

    /// Raw bytes for the pty (a pty host's input from its stream: keys, pastes and replies the client already put in
    /// order): queued when they fit or when the queue is empty, else they wait for room; never dropped. The client
    /// keeps its input within the host's credit (`xiu-stream`'s input window), so little ever waits. Rule 5's Ctrl+C
    /// is the client's; the host's own (a close, a shutdown) is [`Outbox::interrupt_raw`].
    pub fn raw(&mut self, bytes: &[u8]) -> Admit {
        if self.stopped {
            return Admit::Dropped;
        }
        if self.input_bytes != 0 && self.input_bytes + bytes.len() > INPUT_CAP {
            return Admit::Wait;
        }
        self.push_input(bytes.to_vec(), None);
        if let Some(item) = self.input.back_mut() {
            item.raw = true;
        }
        Admit::Queued
    }

    /// Raw input handed to the writer (it is in the pty, or being written) or dropped, so far: what a pty host tells
    /// its client it has taken.
    pub fn raw_taken(&self) -> u64 {
        self.raw_taken
    }

    /// The pty host's own Ctrl+C (a close's, a shutdown's; review M1): every raw byte not yet handed to the writer is
    /// dropped, a paste it cuts short gets the rest of its marker and its closing bracket, and 0x03 goes next, never
    /// through admission, so it is neither queued behind the input nor lost to a full queue. Returns the raw bytes
    /// dropped. Bytes already in the pty's own buffer stay (rule 5).
    pub fn interrupt_raw(&mut self) -> usize {
        if self.stopped {
            return 0;
        }
        let mut head = Vec::new();
        let mut dropped = 0;
        let take_head = |head: &mut Vec<u8>, rest: &[u8]| {
            let want = PASTE_START.len().saturating_sub(head.len());
            head.extend(rest.iter().take(want));
        };
        if let Some(item) = self.current.take() {
            if item.raw {
                let rest = &item.bytes[item.sent..];
                take_head(&mut head, rest);
                dropped += rest.len();
                self.input_bytes -= rest.len();
            } else {
                self.current = Some(item);
            }
        }
        let mut kept = VecDeque::with_capacity(self.input.len());
        for item in self.input.drain(..) {
            if item.raw {
                take_head(&mut head, &item.bytes);
                dropped += item.bytes.len();
                self.input_bytes -= item.bytes.len();
            } else {
                kept.push_back(item);
            }
        }
        self.input = kept;
        self.raw_taken += dropped as u64;
        let ending = self.marks.ending(&head);
        self.marks = Marks::default();
        // 0x03 first, behind only the bracket's ending (the item being written, so no reply comes inside it)
        self.input_bytes += 1;
        self.input.push_front(Item {
            bytes: vec![INTERRUPT],
            sent: 0,
            paste: None,
            raw: false,
        });
        if !ending.is_empty() {
            self.input_bytes += ending.len();
            let item = Item {
                bytes: ending,
                sent: 0,
                paste: None,
                raw: false,
            };
            if self.current.is_none() {
                self.current = Some(item);
            } else {
                self.input.push_front(item);
            }
        }
        dropped
    }

    /// A paste: refused over the cap; queued when it fits, or when the queue is empty (so a paste at the cap is never
    /// kept waiting by its own brackets); else it waits for room.
    pub fn paste(&mut self, text: &[u8], bracketed: bool) -> Admit {
        if text.len() > PASTE_CAP {
            return Admit::Refused;
        }
        if self.stopped {
            return Admit::Dropped;
        }
        let mut bytes = Vec::with_capacity(text.len() + 12);
        if bracketed {
            bytes.extend_from_slice(PASTE_START);
        }
        bytes.extend_from_slice(text);
        if bracketed {
            bytes.extend_from_slice(PASTE_END);
        }
        if self.input_bytes != 0 && self.input_bytes + bytes.len() > INPUT_CAP {
            return Admit::Wait;
        }
        self.push_input(bytes, Some(bracketed));
        Admit::Queued
    }

    fn push_input(&mut self, bytes: Vec<u8>, paste: Option<bool>) {
        self.input_bytes += bytes.len();
        self.input.push_back(Item {
            bytes,
            sent: 0,
            paste,
            raw: false,
        });
    }

    /// A reply from the emulator: queued, or dropped and counted when the queue is full. Never blocks (rule 3).
    pub fn reply(&mut self, bytes: Vec<u8>) -> bool {
        if self.stopped {
            return false;
        }
        if self.reply_bytes + bytes.len() > REPLY_CAP {
            self.replies_dropped += 1;
            self.reply_bytes_dropped += bytes.len() as u64;
            return false;
        }
        self.reply_bytes += bytes.len();
        self.replies.push_back(bytes);
        true
    }

    /// A new size: it goes ahead of the next write; a later size replaces one not yet applied.
    pub fn resize(&mut self, size: Size) {
        if !self.stopped {
            self.resize = Some(size.clamped());
        }
    }

    /// Ctrl+C (rule 5): every paste not yet fully sent is dropped; if one is being written its bracket is finished
    /// at once, before anything else (rule 4: no reply comes between); then 0x03 follows the keys typed before it.
    /// Returns the paste bytes dropped (text only, never brackets). Bytes already in the pty's own buffer cannot be
    /// taken back.
    pub fn interrupt(&mut self) -> usize {
        if self.stopped {
            return 0;
        }
        let mut dropped = 0;
        if let Some(item) = self.current.take() {
            match item.paste {
                Some(bracketed) => {
                    let rest = item.bytes.len() - item.sent;
                    self.input_bytes -= rest;
                    if bracketed {
                        let (ending, text_dropped) = paste_ending(&item.bytes, item.sent);
                        dropped += text_dropped;
                        if !ending.is_empty() {
                            // the rest of the bracket structure completes the paste being written: it stays the
                            // item being written, so neither a reply nor a key comes before it
                            self.input_bytes += ending.len();
                            self.current = Some(Item {
                                bytes: ending,
                                sent: 0,
                                paste: None,
                                raw: false,
                            });
                        }
                    } else {
                        dropped += rest;
                    }
                }
                None => self.current = Some(item), // a key's bytes finish: they are small and were typed before
            }
        }
        let before = self.input.len();
        let mut kept = VecDeque::with_capacity(before);
        for item in self.input.drain(..) {
            if item.paste.is_some() {
                self.input_bytes -= item.bytes.len();
                let brackets = if item.paste == Some(true) {
                    PASTE_START.len() + PASTE_END.len()
                } else {
                    0
                };
                dropped += item.bytes.len() - brackets;
            } else {
                kept.push_back(item);
            }
        }
        self.input = kept;
        // 0x03 in the order you typed it: after the keys queued before it
        self.push_input(vec![INTERRUPT], None);
        dropped
    }

    /// No more input, replies or sizes: the session is closing. Everything queued is dropped; a size already handed
    /// to the writer is still in flight until [`Outbox::resized`].
    pub fn stop(&mut self) {
        self.stopped = true;
        let unsent: usize = self
            .current
            .iter()
            .chain(self.input.iter())
            .filter(|i| i.raw)
            .map(|i| i.bytes.len() - i.sent)
            .sum();
        self.raw_taken += unsent as u64;
        self.input.clear();
        self.current = None;
        self.input_bytes = 0;
        self.replies.clear();
        self.reply_bytes = 0;
        self.resize = None;
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// The writer applied (or failed to apply) the size [`Outbox::next_action`] handed it.
    pub fn resized(&mut self) {
        self.resizing = false;
    }

    /// Whether a size handed to the writer is still being applied: the close waits until it is not.
    pub fn is_resizing(&self) -> bool {
        self.resizing
    }

    /// Bytes of input queued and not yet written.
    pub fn input_bytes(&self) -> usize {
        self.input_bytes
    }

    /// Bytes of replies queued.
    pub fn reply_bytes(&self) -> usize {
        self.reply_bytes
    }

    /// What the writer does next, if anything: a pending size first; then the rest of the item being written
    /// (nothing comes inside it); then a reply, only between items; then the next item's first part. A size handed
    /// out is in flight until [`Outbox::resized`].
    pub fn next_action(&mut self) -> Option<Action> {
        if let Some(size) = self.resize.take() {
            self.resizing = true;
            return Some(Action::Resize(size));
        }
        if self.current.is_none() {
            if let Some(reply) = self.replies.pop_front() {
                self.reply_bytes -= reply.len();
                return Some(Action::Write(reply));
            }
            self.current = self.input.pop_front();
        }
        let item = self.current.as_mut()?;
        let end = (item.sent + WRITE_CHUNK).min(item.bytes.len());
        let part = item.bytes[item.sent..end].to_vec();
        item.sent = end;
        if item.raw {
            self.raw_taken += part.len() as u64;
            self.marks.feed(&part);
        }
        self.input_bytes -= part.len();
        if item.sent == item.bytes.len() {
            self.current = None;
        }
        Some(Action::Write(part))
    }
}

/// What finishes a bracketed paste that Ctrl+C cuts short once `sent` of its `bytes` (the opening bracket, the text,
/// the closing bracket) are written: the unsent rest of the opening bracket, then the unsent rest of the closing one
/// (all of it when none of it went), so the program sees one well-formed pair and never `\e[2\e[201~`. Also the
/// text bytes dropped.
fn paste_ending(bytes: &[u8], sent: usize) -> (Vec<u8>, usize) {
    let text_end = bytes.len() - PASTE_END.len();
    let mut ending = Vec::new();
    if sent < PASTE_START.len() {
        ending.extend_from_slice(&PASTE_START[sent..]);
    }
    if sent > text_end {
        ending.extend_from_slice(&bytes[sent..]);
    } else {
        ending.extend_from_slice(PASTE_END);
    }
    let text_sent = sent.clamp(PASTE_START.len(), text_end);
    (ending, text_end - text_sent)
}

/// Rule 6's gate: the pseudoconsole is closed only once the session has produced output or [`CLOSE_AFTER`] has
/// passed since its start, since closing one whose child is still starting ends the child with 0xC0000142 (inbox;
/// an error dialog unless errors are quiet) or is ignored (Microsoft's ConPTY 1.25), as C1 recorded.
#[derive(Clone, Copy, Debug)]
pub struct CloseGate {
    started: Duration,
    output_seen: bool,
}

impl CloseGate {
    /// A gate for a session started at `now`.
    pub fn new(now: Duration) -> Self {
        Self {
            started: now,
            output_seen: false,
        }
    }

    /// The session wrote its first bytes.
    pub fn output(&mut self) {
        self.output_seen = true;
    }

    /// Whether the pseudoconsole may be closed at `now`.
    pub fn open(&self, now: Duration) -> bool {
        self.output_seen || now.saturating_sub(self.started) >= CLOSE_AFTER
    }

    /// How long until it may be closed without output, at `now`.
    pub fn remaining(&self, now: Duration) -> Duration {
        if self.output_seen {
            Duration::ZERO
        } else {
            CLOSE_AFTER.saturating_sub(now.saturating_sub(self.started))
        }
    }
}

/// Rule 8: at most one wake of the UI pending. The reader raises it after each chunk; only the raise that finds it
/// lowered sends the wake; the UI lowers it when it takes the frame.
#[derive(Debug, Default)]
pub struct WakeFlag(AtomicBool);

impl WakeFlag {
    /// Raises the flag: true when this call should send the wake (no wake was pending).
    pub fn raise(&self) -> bool {
        !self.0.swap(true, Ordering::AcqRel)
    }

    /// The UI took the frame: the next output wakes it again.
    pub fn lower(&self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Rule 2: the tab's state under a lock that is let go fairly, so a thread waiting for it (the UI's) gets it before
/// the reader takes it again for the next chunk.
#[derive(Debug, Default)]
pub struct FairLock<T>(parking_lot::Mutex<T>);

impl<T> FairLock<T> {
    pub fn new(value: T) -> Self {
        Self(parking_lot::Mutex::new(value))
    }

    /// Runs `f` under the lock, then lets the lock go fairly.
    pub fn with_fair<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut guard = self.0.lock();
        let r = f(&mut guard);
        parking_lot::MutexGuard::unlock_fair(guard);
        r
    }

    /// Runs `f` under the lock (the UI's short copy of what changed).
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0.lock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(out: &mut Outbox) -> Vec<Action> {
        std::iter::from_fn(|| out.next_action()).collect()
    }

    fn bytes(actions: &[Action]) -> Vec<u8> {
        actions
            .iter()
            .flat_map(|a| match a {
                Action::Write(b) => b.clone(),
                Action::Resize(_) => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn a_reply_never_lands_inside_a_paste_only_between_items() {
        let mut out = Outbox::new();
        let text = vec![b'x'; WRITE_CHUNK * 3];
        assert_eq!(out.key(b"a"), Admit::Queued);
        assert_eq!(out.paste(&text, true), Admit::Queued);
        assert_eq!(out.key(b"b"), Admit::Queued);
        // the key goes, then the paste's first part
        assert_eq!(out.next_action(), Some(Action::Write(b"a".to_vec())));
        let first = out.next_action().unwrap();
        // the program asks something while the paste is being written
        assert!(out.reply(b"\x1b[0n".to_vec()));
        let mut rest = vec![first];
        rest.extend(drain(&mut out));
        let all = bytes(&rest);
        let mut want = PASTE_START.to_vec();
        want.extend(&text);
        want.extend(PASTE_END);
        want.extend(b"\x1b[0n");
        want.push(b'b');
        assert_eq!(
            all, want,
            "the reply comes after the whole paste, before the next item"
        );
    }

    #[test]
    fn raw_input_waits_for_room_and_is_never_dropped() {
        let mut out = Outbox::new();
        assert_eq!(out.raw(&vec![b'a'; INPUT_CAP]), Admit::Queued);
        assert_eq!(out.raw(b"b"), Admit::Wait);
        drain(&mut out);
        assert_eq!(out.raw(b"b"), Admit::Queued);
        // larger than the queue, into an empty one: taken whole
        let mut out = Outbox::new();
        assert_eq!(out.raw(&vec![b'c'; INPUT_CAP + 1]), Admit::Queued);
        out.stop();
        assert_eq!(out.raw(b"d"), Admit::Dropped);
    }

    #[test]
    fn replies_go_first_between_items() {
        let mut out = Outbox::new();
        out.key(b"a");
        out.reply(b"R".to_vec());
        assert_eq!(bytes(&drain(&mut out)), b"Ra");
    }

    #[test]
    fn a_full_reply_queue_drops_and_counts_and_never_blocks() {
        let mut out = Outbox::new();
        let reply = vec![b'r'; 1024];
        let mut queued = 0;
        for _ in 0..100 {
            if out.reply(reply.clone()) {
                queued += 1;
            }
        }
        assert_eq!(queued, REPLY_CAP / 1024);
        assert_eq!(out.replies_dropped, 100 - queued as u64);
        assert_eq!(out.reply_bytes_dropped, (100 - queued as u64) * 1024);
        assert!(out.reply_bytes() <= REPLY_CAP);
    }

    #[test]
    fn the_admission_rule_queues_waits_refuses_and_drops() {
        let mut out = Outbox::new();
        assert_eq!(out.paste(&vec![b'p'; PASTE_CAP + 1], true), Admit::Refused);
        // at the cap, into an empty queue: admitted though its brackets pass the queue's size
        assert_eq!(out.paste(&vec![b'p'; PASTE_CAP], true), Admit::Queued);
        assert!(out.input_bytes() > INPUT_CAP);
        assert_eq!(out.paste(b"more", false), Admit::Wait);
        assert_eq!(out.key(b"k"), Admit::Dropped);
        drain(&mut out);
        assert_eq!(out.input_bytes(), 0);
        assert_eq!(out.paste(b"more", false), Admit::Queued);
        assert_eq!(out.key(b"k"), Admit::Queued);
    }

    #[test]
    fn ctrl_c_behind_a_queued_paste_drops_its_rest_closes_the_bracket_and_sends_0x03() {
        let mut out = Outbox::new();
        let text = vec![b'x'; WRITE_CHUNK * 4];
        out.paste(&text, true);
        out.paste(b"second paste", false);
        let first = out.next_action().unwrap(); // the bracket and part of the text have gone
        let dropped = out.interrupt();
        let mut sent = vec![first];
        sent.extend(drain(&mut out));
        let all = bytes(&sent);
        let mut want = PASTE_START.to_vec();
        want.extend(&text[..WRITE_CHUNK - PASTE_START.len()]);
        want.extend(PASTE_END);
        want.push(INTERRUPT);
        assert_eq!(all, want);
        assert_eq!(
            dropped,
            text.len() - (WRITE_CHUNK - PASTE_START.len()) + b"second paste".len()
        );
        assert_eq!(out.input_bytes(), 0);
    }

    #[test]
    fn ctrl_c_before_a_paste_starts_drops_it_whole_with_no_bracket() {
        let mut out = Outbox::new();
        out.key(b"ls");
        out.paste(b"rm -rf x\n", true);
        out.interrupt();
        assert_eq!(bytes(&drain(&mut out)), b"ls\x03");
    }

    #[test]
    fn a_resize_goes_ahead_of_the_next_write_even_inside_a_paste() {
        let mut out = Outbox::new();
        out.paste(&vec![b'x'; WRITE_CHUNK * 2], false);
        out.next_action();
        out.resize(Size::cells(80, 24));
        out.resize(Size::cells(100, 30)); // the later size replaces the one not yet applied
        assert_eq!(
            out.next_action(),
            Some(Action::Resize(Size::cells(100, 30)))
        );
        assert!(matches!(out.next_action(), Some(Action::Write(_))));
        assert_eq!(out.next_action(), None);
        out.resize(Size::cells(5000, 0));
        assert_eq!(
            out.next_action(),
            Some(Action::Resize(Size::cells(1000, 1)))
        );
    }

    #[test]
    fn a_stopped_outbox_sends_nothing_and_takes_nothing() {
        let mut out = Outbox::new();
        out.key(b"a");
        out.reply(b"r".to_vec());
        out.stop();
        assert_eq!(out.next_action(), None);
        assert_eq!(out.key(b"a"), Admit::Dropped);
        assert!(!out.reply(b"r".to_vec()));
        assert_eq!(out.interrupt(), 0);
        assert_eq!(out.next_action(), None);
    }

    #[test]
    fn the_close_gate_opens_on_output_or_after_ten_seconds() {
        assert_eq!(CLOSE_AFTER, Duration::from_secs(10));
        let start = Duration::from_millis(500);
        let mut gate = CloseGate::new(start);
        assert!(!gate.open(start));
        assert!(!gate.open(start + Duration::from_millis(9999)));
        assert_eq!(
            gate.remaining(start + Duration::from_millis(9500)),
            Duration::from_millis(500)
        );
        assert!(gate.open(start + CLOSE_AFTER));
        let mut early = CloseGate::new(start);
        early.output();
        assert!(early.open(start));
        assert_eq!(early.remaining(start), Duration::ZERO);
        gate.output();
        assert!(gate.open(start));
    }

    #[test]
    fn one_wake_is_pending_however_many_chunks_come() {
        let flag = WakeFlag::default();
        assert!(flag.raise());
        assert!(!flag.raise());
        assert!(!flag.raise());
        flag.lower();
        assert!(flag.raise());
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    #[test]
    fn after_ctrl_c_the_cut_pastes_closing_bracket_goes_before_any_reply() {
        let mut out = Outbox::new();
        let text = vec![b'x'; WRITE_CHUNK * 3];
        out.paste(&text, true);
        out.key(b"k");
        let first = out.next_action().unwrap(); // the opening bracket and part of the text are written
        assert!(out.reply(b"\x1b[0n".to_vec())); // the program asked something meanwhile
        out.interrupt();
        let mut all = vec![first];
        all.extend(drain(&mut out));
        let b = bytes(&all);
        let end = find(&b, PASTE_END).expect("the bracket is closed");
        let reply = find(&b, b"\x1b[0n").expect("the reply is sent");
        let tail = String::from_utf8_lossy(&b[b.len() - 16..]).into_owned();
        assert!(
            end < reply,
            "the reply went inside the bracketed paste: {tail:?}"
        );
        // then, between items, the reply; the key typed before Ctrl+C; 0x03
        assert!(b.ends_with(b"x\x1b[201~\x1b[0nk\x03"), "{tail:?}");
    }

    #[test]
    fn ctrl_c_at_every_cut_point_finishes_the_brackets_once() {
        // every length whose first part ends before, inside or after the closing bracket
        for len in 0..=WRITE_CHUNK + PASTE_START.len() + PASTE_END.len() {
            let text: Vec<u8> = (0..len).map(|i| b'a' + (i % 26) as u8).collect();
            let mut out = Outbox::new();
            out.paste(&text, true);
            let first = out.next_action().unwrap();
            let dropped = out.interrupt();
            let mut all = vec![first];
            all.extend(drain(&mut out));
            let kept = len.min(WRITE_CHUNK - PASTE_START.len());
            let mut want = PASTE_START.to_vec();
            want.extend(&text[..kept]);
            want.extend(PASTE_END);
            want.push(INTERRUPT);
            let got = bytes(&all);
            assert!(
                got == want,
                "a {len}-byte paste cut after its first part ends {:?}",
                String::from_utf8_lossy(&got[got.len().saturating_sub(16)..])
            );
            assert_eq!(
                dropped,
                len - kept,
                "the text dropped of a {len}-byte paste"
            );
            assert_eq!(out.input_bytes(), 0);
        }
    }

    #[test]
    fn replies_refused_after_the_stop_are_not_counted_as_dropped() {
        let mut out = Outbox::new();
        out.stop();
        assert!(!out.reply(b"r".to_vec()));
        assert_eq!((out.replies_dropped, out.reply_bytes_dropped), (0, 0));
    }

    #[test]
    fn a_size_handed_to_the_writer_is_in_flight_until_applied_even_after_the_stop() {
        let mut out = Outbox::new();
        assert!(!out.is_resizing());
        out.resize(Size::cells(80, 25));
        assert!(!out.is_resizing(), "queued is not yet in flight");
        assert_eq!(out.next_action(), Some(Action::Resize(Size::cells(80, 25))));
        assert!(out.is_resizing());
        out.stop();
        assert!(
            out.is_resizing(),
            "the stop does not end a resize in flight"
        );
        out.resized();
        assert!(!out.is_resizing());
    }

    /// parking_lot shows no waiters, so no test can know the other thread is parked: rule 2 is pinned by its source,
    /// and by the hand-off below.
    #[test]
    fn the_fair_lock_is_let_go_fairly_by_its_source() {
        const SOURCE: &str = include_str!("rules.rs");
        let body = SOURCE
            .split("pub fn with_fair<R>")
            .nth(1)
            .and_then(|rest| rest.split("pub fn with<R>").next())
            .unwrap();
        assert!(body.contains("parking_lot::MutexGuard::unlock_fair(guard);"));
        assert!(!body.contains("drop(guard)"));
    }

    /// The holder lets the lock go fairly with a thread parked on it: the lock is handed over, so the holder's
    /// immediate `try_lock` fails. It can fail falsely only when the other thread had not yet parked (a loaded
    /// machine), so 18 of 20 are asked.
    #[test]
    fn a_waiting_thread_gets_the_fair_lock_before_its_holder_can_take_it_again() {
        use std::sync::Arc;
        let mut handed = 0;
        for _ in 0..20 {
            let lock = Arc::new(FairLock::new(()));
            let asking = Arc::new(AtomicBool::new(false));
            let tried = Arc::new(AtomicBool::new(false));
            let (l, a, t) = (lock.clone(), asking.clone(), tried.clone());
            let other = lock.with_fair(|_| {
                let other = std::thread::spawn(move || {
                    a.store(true, Ordering::Release);
                    l.with(|_| {
                        while !t.load(Ordering::Acquire) {
                            std::thread::yield_now();
                        }
                    });
                });
                while !asking.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                std::thread::sleep(Duration::from_millis(10)); // time to park
                other
            });
            let again = lock.0.try_lock();
            if again.is_none() {
                handed += 1;
            }
            drop(again);
            tried.store(true, Ordering::Release);
            other.join().unwrap();
        }
        assert!(
            handed >= 18,
            "the lock was handed over {handed} times of 20"
        );
    }

    /// Review M1: the host's own Ctrl+C drops the raw input not yet written and goes next, even when the queue is
    /// exactly full; what was dropped and written counts as taken.
    #[test]
    fn the_hosts_ctrl_c_drops_the_unsent_raw_input_and_goes_first() {
        let mut out = Outbox::new();
        assert_eq!(out.raw(&vec![b'p'; WRITE_CHUNK]), Admit::Queued);
        assert_eq!(out.raw(&vec![b'q'; INPUT_CAP - WRITE_CHUNK]), Admit::Queued);
        assert_eq!(out.input_bytes(), INPUT_CAP, "the queue is exactly full");
        // the writer holds its first part
        assert_eq!(
            out.next_action(),
            Some(Action::Write(vec![b'p'; WRITE_CHUNK]))
        );
        assert_eq!(out.raw_taken(), WRITE_CHUNK as u64);
        let dropped = out.interrupt_raw();
        assert_eq!(dropped, INPUT_CAP - WRITE_CHUNK);
        assert_eq!(out.raw_taken(), INPUT_CAP as u64);
        assert_eq!(bytes(&drain(&mut out)), [INTERRUPT]);
        // with keys queued behind raw input mid-write: 0x03 still before both the rest and the keys
        let mut out = Outbox::new();
        out.raw(&vec![b'a'; 3 * WRITE_CHUNK]);
        out.next_action();
        out.raw(b"later");
        assert_eq!(out.key(b"k"), Admit::Queued);
        out.interrupt_raw();
        assert_eq!(bytes(&drain(&mut out)), [INTERRUPT, b'k']);
        assert_eq!(out.input_bytes(), 0);
    }

    /// Review M1: a paste the host's Ctrl+C cuts short is finished first (the rest of a cut marker, then the closing
    /// bracket), wherever the cut falls, so 0x03 is never read as pasted text.
    #[test]
    fn the_hosts_ctrl_c_finishes_a_paste_it_cuts_at_any_point() {
        let paste = [PASTE_START, &vec![b'x'; 2 * WRITE_CHUNK], PASTE_END].concat();
        // the raw input as the client framed it: the paste after some keys, cut into frames anywhere
        let stream = [b"ls\r".as_slice(), &paste, b"after"].concat();
        for frame in [1, 5, 7, WRITE_CHUNK - 2, WRITE_CHUNK + 3, stream.len()] {
            for parts in 0..=3 {
                let mut out = Outbox::new();
                for f in stream.chunks(frame) {
                    assert_eq!(out.raw(f), Admit::Queued);
                }
                let mut written = Vec::new();
                for _ in 0..parts {
                    if let Some(Action::Write(b)) = out.next_action() {
                        written.extend(b);
                    }
                }
                let cut = written.len();
                out.interrupt_raw();
                written.extend(bytes(&drain(&mut out)));
                let at = written.iter().rposition(|&b| b == INTERRUPT).unwrap();
                let before = &written[..at];
                // verify r1 (M1e): every ESC before 0x03 starts a whole marker, never one cut by a part's edge
                for (i, _) in before.iter().enumerate().filter(|(_, b)| **b == 0x1b) {
                    assert!(
                        before[i..].starts_with(PASTE_START) || before[i..].starts_with(PASTE_END),
                        "frame {frame}, cut {cut}: a marker cut in half before 0x03"
                    );
                }
                let starts = before.windows(6).filter(|w| *w == PASTE_START).count();
                let ends = before.windows(6).filter(|w| *w == PASTE_END).count();
                assert_eq!(
                    starts, ends,
                    "frame {frame}, cut {cut}: a paste left open before 0x03"
                );
                assert_eq!(&written[at + 1..], b"", "frame {frame}, cut {cut}");
                assert!(written.starts_with(&stream[..cut]));
            }
        }
    }

    /// Verify r1 (M1e): Ctrl+C after a part that ends inside the paste's opening marker, or inside its closing one:
    /// the program sees each marker whole and the paste closed, never a cut marker in front of 0x03.
    #[test]
    fn a_marker_cut_by_a_part_is_finished_before_ctrl_c() {
        let paste = [PASTE_START, &[b'x'; 100][..], PASTE_END].concat();
        let stream = [b"ls\r".as_slice(), &paste].concat();
        let mut out = Outbox::new();
        for f in stream.chunks(5) {
            assert_eq!(out.raw(f), Admit::Queued);
        }
        let mut written = bytes(&[out.next_action().unwrap()]);
        assert_eq!(
            written, b"ls\r\x1b[",
            "the first part ends inside the marker"
        );
        out.interrupt_raw();
        written.extend(bytes(&drain(&mut out)));
        assert_eq!(written, b"ls\r\x1b[200~\x1b[201~\x03");
        // the closing marker cut: "x" then "\x1b[20" in one part of 5 (the stream from its 101st byte on)
        let stream = [&[b'x'; 101][..], PASTE_END].concat();
        let mut out = Outbox::new();
        out.raw(PASTE_START);
        out.next_action();
        for f in stream.chunks(5) {
            assert_eq!(out.raw(f), Admit::Queued);
        }
        let mut written = Vec::new();
        for _ in 0..21 {
            written.extend(bytes(&[out.next_action().unwrap()]));
        }
        assert_eq!(&written[written.len() - 5..], b"x\x1b[20");
        out.interrupt_raw();
        written.extend(bytes(&drain(&mut out)));
        assert!(written.ends_with(b"x\x1b[201~\x03"), "{written:?}");
    }

    /// The stop counts the raw input it drops as taken (a host then tells its client all of it).
    #[test]
    fn the_stop_counts_the_raw_input_it_drops() {
        let mut out = Outbox::new();
        out.raw(&[1; 10]);
        out.key(b"k");
        out.stop();
        assert_eq!(out.raw_taken(), 10);
    }
}
