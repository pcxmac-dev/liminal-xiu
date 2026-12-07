//! Flow control (design §4.4): "the host keeps at most 2 MiB unacknowledged and stops reading the pty beyond that.
//! The pty's buffer then fills, and the program waits." The client parses, then acknowledges what it parsed.
//!
//! The window counts output (0x02) bytes alone (objects' design §15, 2.3): no other message moves it, so later
//! object frames, with credit of their own, never stall the text, nor the text them.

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
}
