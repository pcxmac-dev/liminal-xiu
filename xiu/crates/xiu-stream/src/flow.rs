//! Flow control (design §4.4): "the host keeps at most 2 MiB unacknowledged and stops reading the pty beyond that.
//! The pty's buffer then fills, and the program waits." The client parses, then acknowledges what it parsed.
//!
//! The window counts output (0x02) bytes alone (objects' design §15, 2.3): no other message moves it, so later
//! object frames, with credit of their own, never stall the text, nor the text them.
//!
//! Input has a credit of its own (0.23.2, review B1): the client keeps at most [`INPUT_WINDOW`] of input (0x82) the
//! host has not yet handed to the pty, and the host says what it handed (`input taken`, 0x10). A paste that does not
//! fit waits in the window's own queue, where rule 3 shows it and rule 5's Ctrl+C drops its rest; the stream carries
//! little input, so a close or an ack behind it is heard at once, and the host's memory is bounded. A client past
//! its credit is refused.

/// The most output the host keeps unacknowledged.
pub const WINDOW: u64 = 2 * 1024 * 1024;
/// The client acknowledges at least this often while output keeps coming.
pub const ACK_EVERY: u64 = 64 * 1024;

/// The host's side: output sent and not yet acknowledged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    unacked: u64,
    /// Acknowledgements past what was sent, clamped (a client's error, counted).
    pub over_acked: u64,
}

impl Window {
    pub fn new() -> Self {
        Self::default()
    }

    /// An output frame of `n` bytes was sent. Only output is counted: the caller calls this for 0x02 alone.
    pub fn sent_output(&mut self, n: usize) {
        self.unacked += n as u64;
    }

    /// The client parsed `n` more bytes: clamped to what was sent.
    pub fn ack(&mut self, n: u32) {
        let n = u64::from(n);
        if n > self.unacked {
            self.over_acked += n - self.unacked;
        }
        self.unacked = self.unacked.saturating_sub(n);
    }

    /// Whether the host may read the pty again.
    pub fn open(&self) -> bool {
        self.unacked < WINDOW
    }

    /// How much the host may read and send before the window is full: a read takes at most this, so no more than
    /// [`WINDOW`] is ever unacknowledged (review m11).
    pub fn room(&self) -> u64 {
        WINDOW.saturating_sub(self.unacked)
    }

    /// Output sent and not yet acknowledged.
    pub fn unacked(&self) -> u64 {
        self.unacked
    }
}

/// The client's side: output received, parsed, and the acknowledgements to send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Acker {
    received: u64,
    parsed: u64,
    acked: u64,
}

impl Acker {
    pub fn new() -> Self {
        Self::default()
    }

    /// An output frame of `n` bytes arrived.
    pub fn received(&mut self, n: usize) {
        self.received += n as u64;
    }

    /// `n` bytes of it were parsed: the ack to send now, if any. One goes out every [`ACK_EVERY`] bytes, and
    /// whenever everything received has been parsed (so a quiet host is never left waiting on the window).
    pub fn parsed(&mut self, n: usize) -> Option<u32> {
        self.parsed = (self.parsed + n as u64).min(self.received);
        let pending = self.parsed - self.acked;
        if pending > 0 && (pending >= ACK_EVERY || self.parsed == self.received) {
            let n = pending.min(u64::from(u32::MAX));
            self.acked += n;
            Some(n as u32)
        } else {
            None
        }
    }
}

/// The most input (0x82 bytes) the client keeps unconfirmed: what the host holds for the pty at most.
pub const INPUT_WINDOW: u64 = 256 * 1024;

/// The client's side of the input credit: input sent and not yet taken by the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputWindow {
    unconfirmed: u64,
}

impl InputWindow {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many bytes of input may go now; the rest waits in the window's queue.
    pub fn room(&self) -> u64 {
        INPUT_WINDOW.saturating_sub(self.unconfirmed)
    }

    /// `n` bytes of input were sent.
    pub fn sent(&mut self, n: usize) {
        self.unconfirmed += n as u64;
    }

    /// The host took `n` more bytes (clamped to what was sent).
    pub fn taken(&mut self, n: u32) {
        self.unconfirmed = self.unconfirmed.saturating_sub(u64::from(n));
    }

    pub fn unconfirmed(&self) -> u64 {
        self.unconfirmed
    }
}

/// The host's side of the input credit: input received, what it has taken (handed to the pty, or dropped by a
/// close), and what it has told the client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputCredit {
    received: u64,
    taken: u64,
    told: u64,
}

impl InputCredit {
    pub fn new() -> Self {
        Self::default()
    }

    /// `n` bytes of input arrived: false when the client went past its credit (the stream is then refused).
    pub fn received(&mut self, n: usize) -> bool {
        self.received += n as u64;
        self.received - self.taken.min(self.received) <= INPUT_WINDOW
    }

    /// The host has taken `total` bytes so far (never more than it received).
    pub fn taken_total(&mut self, total: u64) {
        self.taken = self.taken.max(total.min(self.received));
    }

    /// What to tell the client now, if anything: the bytes taken since the last time.
    pub fn tell(&mut self) -> Option<u32> {
        let n = (self.taken - self.told).min(u64::from(u32::MAX));
        if n == 0 {
            return None;
        }
        self.told += n;
        Some(n as u32)
    }

    /// Input received and not yet taken.
    pub fn held(&self) -> u64 {
        self.received - self.taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_closes_at_two_mib_unacknowledged_and_opens_on_an_ack() {
        let mut w = Window::new();
        assert!(w.open());
        for _ in 0..32 {
            w.sent_output(64 * 1024);
        }
        assert!(!w.open(), "2 MiB unacknowledged");
        w.ack(1);
        assert!(w.open());
        assert_eq!(w.unacked(), WINDOW - 1);
    }

    #[test]
    fn an_ack_is_clamped_to_what_was_sent() {
        let mut w = Window::new();
        w.sent_output(10);
        w.ack(u32::MAX);
        assert_eq!(w.unacked(), 0);
        assert_eq!(w.over_acked, u64::from(u32::MAX) - 10);
        // the next output is counted from nothing, not from a credit
        w.sent_output(WINDOW as usize);
        assert!(!w.open());
    }

    #[test]
    fn the_client_acks_every_64_kib_and_when_it_has_parsed_everything() {
        let mut a = Acker::new();
        a.received(200 * 1024);
        assert_eq!(a.parsed(1000), None);
        assert_eq!(a.parsed(64 * 1024 - 1000), Some(64 * 1024));
        assert_eq!(a.parsed(100), None);
        assert_eq!(a.parsed(200 * 1024 - 64 * 1024 - 100), Some(136 * 1024));
        // a short output, parsed whole: acknowledged at once
        a.received(5);
        assert_eq!(a.parsed(5), Some(5));
        // never more than received
        assert_eq!(a.parsed(99), None);
    }

    /// A client that parses everything it gets keeps a host reading forever; one that never acks stops it.
    #[test]
    fn a_host_and_a_client_in_step_never_close_the_window() {
        let (mut w, mut a) = (Window::new(), Acker::new());
        for _ in 0..1000 {
            assert!(w.open());
            w.sent_output(64 * 1024);
            a.received(64 * 1024);
            if let Some(n) = a.parsed(64 * 1024) {
                w.ack(n);
            }
        }
        assert_eq!(w.unacked(), 0);
        let mut w = Window::new();
        let mut reads = 0;
        while w.open() {
            w.sent_output(64 * 1024);
            reads += 1;
        }
        assert_eq!(reads, 32);
    }

    /// Review m11: a host that reads at most the window's room never has more than 2 MiB unacknowledged.
    #[test]
    fn a_read_takes_at_most_the_windows_room() {
        let mut w = Window::new();
        w.sent_output((WINDOW - 100) as usize);
        assert_eq!(w.room(), 100);
        let read = 64 * 1024u64;
        w.sent_output(read.min(w.room()) as usize);
        assert_eq!(w.unacked(), WINDOW);
        assert!(!w.open());
        assert_eq!(w.room(), 0);
    }

    /// Review B1: the client keeps at most 256 KiB of input unconfirmed; the host refuses one that goes past it, and
    /// tells what it took once.
    #[test]
    fn input_waits_for_its_credit_and_a_client_past_it_is_refused() {
        let mut c = InputWindow::new();
        let mut h = InputCredit::new();
        let paste = 1024 * 1024u64;
        let mut sent = 0;
        // the client sends what its credit allows; the host takes it, the client hears so, and sends more
        while sent < paste {
            let n = c.room().min(paste - sent).min(64 * 1024) as usize;
            assert!(n > 0);
            c.sent(n);
            sent += n as u64;
            assert!(h.received(n), "a client within its credit is refused");
            assert!(h.held() <= INPUT_WINDOW);
            if c.room() == 0 {
                h.taken_total(sent);
                let told = h.tell().unwrap();
                assert_eq!(h.tell(), None, "told twice");
                c.taken(told);
            }
        }
        assert_eq!(sent, paste);
        // a client that ignores its credit
        let mut h = InputCredit::new();
        assert!(h.received(INPUT_WINDOW as usize));
        assert!(!h.received(1));
        // what was taken is clamped to what came
        let mut h = InputCredit::new();
        h.received(10);
        h.taken_total(99);
        assert_eq!(h.tell(), Some(10));
    }
}
