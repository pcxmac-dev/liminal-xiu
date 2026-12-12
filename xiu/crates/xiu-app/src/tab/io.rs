//! UI-side admission and deadlines for one native tab. Times are milliseconds on the window's clock.

use xiu_core::grid::{CellSize, Margins};
use xiu_pty::Size;
use xiu_pty::close::{Runs, question};
use xiu_pty::lifecycle::{Kind, Phase};
use xiu_pty::rules::Admit;
use xiu_pty::running::{besides_shell, is_opaque};
use xiu_term::input::{PASTE_MAX, clean_paste, encode_focus, encode_paste, paste_asks};
use xiu_term::key_event::RawKey;
use xiu_term::keyboard::Activity;

use super::Tab;
use crate::os::{ForegroundProbe, SystemForeground};

pub(crate) fn grid_size(surface: (u32, u32), cell: CellSize, margins: Margins) -> Size {
    let (cols, rows) = xiu_core::grid::grid_size(surface, cell, margins);
    let pixels = |full: u32, a: u32, b: u32| {
        full.saturating_sub(a.saturating_add(b))
            .min(u16::MAX.into()) as u16
    };
    Size {
        cols: cols.clamp(xiu_term::MIN_COLS, xiu_term::MAX_COLS) as u16,
        rows: rows.clamp(xiu_term::MIN_ROWS, xiu_term::MAX_ROWS) as u16,
        px_width: pixels(surface.0, margins.left, margins.right),
        px_height: pixels(surface.1, margins.top, margins.bottom),
    }
}

struct Debounce {
    size: Size,
    due: Option<u64>,
}

enum SizeChange {
    Cells,
    Pixels,
}

impl Debounce {
    fn change(&mut self, now: u64, size: Size, kind: Kind) -> Option<SizeChange> {
        if self.size == size {
            return None;
        }
        let cells = (self.size.cols, self.size.rows) != (size.cols, size.rows);
        if cells || kind != Kind::Conpty {
            self.due = Some(now.saturating_add(50));
        }
        self.size = size;
        Some(if cells {
            SizeChange::Cells
        } else {
            SizeChange::Pixels
        })
    }
}

/// Remember a completed hold until the program resets the mode.
#[derive(Default)]
pub(super) struct SyncHold {
    set: bool,
    due: Option<u64>,
}

impl SyncHold {
    pub(super) fn observe(&mut self, set: bool, now: u64) -> bool {
        if set && !self.set {
            self.due = Some(now.saturating_add(150));
        } else if !set || self.due.is_some_and(|due| now >= due) {
            self.due = None;
        }
        self.set = set;
        self.due.is_some()
    }

    fn resized(&mut self, sync: bool) {
        self.set = sync;
        self.due = None;
    }
}

#[derive(Default)]
struct Bell {
    next: u64,
}

impl Bell {
    fn attention(&mut self, now: u64, focused: bool) -> bool {
        if focused || now < self.next {
            return false;
        }
        self.next = now.saturating_add(200);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseTarget {
    Window,
    Tab,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CloseAction {
    Wait,
    Notice(String),
    Finish(CloseTarget),
}

// A multiline paste is admitted only in bracketed mode, where its bytes retain
// their line breaks. For single-line text the two encodings have identical bodies.
struct WaitingPaste {
    bytes: Vec<u8>,
    needs_brackets: bool,
    retry_at: u64,
}

const ASK_PASTE: &str = "Paste held because it contains line breaks and the program has not requested bracketed paste. R5 will ask before pasting.";

pub(crate) struct TabIo {
    resize: Debounce,
    hold: SyncHold,
    bell: Bell,
    pending_paste: Option<WaitingPaste>,
    refused_pastes: u64,
    dropped_paste_bytes: u64,
    dropped_keys: u64,
    foreground: Option<Option<Vec<u32>>>,
    generation: u64,
    sample_after: u64,
    closing_key: Option<String>,
    confirm_until: Option<u64>,
    closing: Option<(CloseTarget, u64)>,
}

impl TabIo {
    pub(crate) fn held(&mut self, now: u64, sync: bool) -> bool {
        self.hold.observe(sync, now)
    }

    pub(super) fn new(size: Size) -> Self {
        Self {
            resize: Debounce { size, due: None },
            hold: SyncHold::default(),
            bell: Bell::default(),
            pending_paste: None,
            refused_pastes: 0,
            dropped_paste_bytes: 0,
            dropped_keys: 0,
            foreground: None,
            generation: 1,
            sample_after: 0,
            closing_key: None,
            confirm_until: None,
            closing: None,
        }
    }
}

impl Tab {
    pub(crate) fn resize(&mut self, now: u64, size: Size) {
        if let Some(change) = self.io.resize.change(now, size, self.kind) {
            let sync = self.state.with(|s| {
                if matches!(change, SizeChange::Cells) {
                    s.term.resize(size.cols.into(), size.rows.into());
                }
                s.term.modes().sync
            });
            self.io.hold.resized(sync);
        }
    }

    fn flush_resize(&mut self) {
        if self.io.resize.due.take().is_some() {
            self.session.resize(self.io.resize.size);
        }
    }

    pub(crate) fn held(&mut self, now: u64) -> bool {
        self.io.held(now, self.state.with(|s| s.term.modes().sync))
    }

    pub(crate) fn ring_bell(&mut self, now: u64, focused: bool) -> bool {
        self.io.bell.attention(now, focused)
    }

    pub(crate) fn observe_foreground(&mut self, now: u64, before_key: bool) {
        self.probe_foreground(now, before_key, &SystemForeground);
    }

    fn probe_foreground(&mut self, now: u64, before_key: bool, probe: &impl ForegroundProbe) {
        let conpty = self.kind == Kind::Conpty;
        if conpty && now < self.io.sample_after {
            return;
        }
        if (conpty || before_key)
            && self.state.with(|s| s.term.keyboard_activity(now)) == Activity::Idle
        {
            return;
        }
        if conpty {
            self.io.sample_after = now.saturating_add(500);
        }
        let ids = probe.sample(&self.session);
        if self
            .io
            .foreground
            .as_ref()
            .is_some_and(|previous| *previous != ids)
        {
            self.io.generation += 1;
            self.state.with(|s| {
                s.term.keyboard_foreground(self.io.generation);
                s.term.keyboard_release();
            });
        }
        self.io.foreground = Some(ids);
    }

    /// A key record during a keyboard scan is a reply, even when the key has no program bytes.
    pub(crate) fn program_key(&mut self, now: u64, key: &RawKey<'_>) {
        if !self.accepts_input()
            || crate::keyboard::consume_closing_edge(
                &mut self.io.closing_key,
                key.code,
                key.pressed,
                key.repeat,
            )
        {
            return;
        }
        let (bytes, reply, closed_capture) = self.state.with(|s| {
            let captured = s.term.keyboard_activity(now) != Activity::Idle;
            let bytes = s.term.pty_key(now, key);
            let closed_capture = captured && s.term.keyboard_activity(now) == Activity::Idle;
            (bytes, s.term.take_replies(), closed_capture)
        });
        if closed_capture {
            self.io.closing_key = Some(key.code.to_owned());
        }
        self.flush_resize();
        if bytes == [3] {
            self.discard_waiting();
            self.io.dropped_paste_bytes += self.session.interrupt() as u64;
        } else {
            self.write_key(&bytes);
        }
        if !reply.is_empty() {
            self.session.reply(reply);
        }
    }

    fn write_key(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() && self.session.key(bytes) == Admit::Dropped {
            self.io.dropped_keys += 1;
        }
    }

    pub(crate) fn ime_commit(&mut self, text: &str) {
        if self.accepts_input() {
            self.flush_resize();
            self.write_key(text.as_bytes());
        }
    }

    pub(crate) fn focus(&mut self, focused: bool) {
        if !focused {
            self.io.closing_key = None;
        }
        if self.accepts_input() {
            self.flush_resize();
            let modes = self.state.with(|s| s.term.input_modes());
            if let Some(bytes) = encode_focus(focused, &modes) {
                self.session.reply(bytes.to_vec());
            }
        }
    }

    fn discard_waiting(&mut self) {
        if let Some(waiting) = self.io.pending_paste.take() {
            self.io.dropped_paste_bytes += waiting.bytes.len() as u64;
        }
    }

    pub(crate) fn paste(&mut self, now: u64, text: &str) -> Option<String> {
        self.discard_waiting();
        if !self.accepts_input() {
            return None;
        }
        let modes = self.state.with(|s| s.term.input_modes());
        if text.len() > PASTE_MAX {
            return self.refuse_paste("Paste refused: the text exceeds 1 MiB.");
        }
        if paste_asks(text, &modes, false) {
            return self.refuse_paste(ASK_PASTE);
        }
        let bytes = if modes.bracketed_paste {
            clean_paste(text).into_bytes()
        } else {
            encode_paste(text, &modes).expect("paste size checked above")
        };
        let waiting = WaitingPaste {
            bytes,
            needs_brackets: text.contains(['\r', '\n']),
            retry_at: now,
        };
        self.admit_paste(now, waiting, modes.bracketed_paste, false)
    }

    fn refuse_paste(&mut self, notice: &str) -> Option<String> {
        self.io.refused_pastes += 1;
        Some(notice.into())
    }

    fn admit_paste(
        &mut self,
        now: u64,
        mut waiting: WaitingPaste,
        bracketed: bool,
        retry: bool,
    ) -> Option<String> {
        if waiting.needs_brackets && !bracketed {
            return self.refuse_paste(ASK_PASTE);
        }
        self.flush_resize();
        match self.session.paste(&waiting.bytes, bracketed) {
            Admit::Queued => None,
            Admit::Wait => {
                waiting.retry_at = now.saturating_add(50);
                self.io.pending_paste = Some(waiting);
                (!retry).then(|| "Paste waiting for room.".into())
            }
            Admit::Dropped | Admit::Refused => {
                self.refuse_paste("Paste refused: the tab cannot take input.")
            }
        }
    }

    /// Try again on output, or at the deadline if the program drains its input
    /// silently. Unrelated window events do not resubmit up to a MiB to the outbox.
    pub(crate) fn poll_io(&mut self, now: u64, output_wake: bool) -> (bool, Option<String>) {
        if self.io.resize.due.is_some_and(|due| now >= due) {
            self.flush_resize();
        }
        let was_held = self.io.hold.due.is_some();
        let held = self.held(now);
        let notice = if !self.accepts_input() {
            self.discard_waiting();
            None
        } else if let Some(waiting) = self
            .io
            .pending_paste
            .take_if(|p| output_wake || now >= p.retry_at)
        {
            let bracketed = self.state.with(|s| s.term.input_modes().bracketed_paste);
            self.admit_paste(now, waiting, bracketed, true)
        } else {
            None
        };
        (was_held && !held, notice)
    }

    pub(crate) fn io_deadline(&self) -> Option<u64> {
        [
            self.io.resize.due,
            self.io.hold.due,
            self.io.pending_paste.as_ref().map(|p| p.retry_at),
            self.io.closing.map(|c| c.1),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn arm_close(&mut self, now: u64) {
        self.io.confirm_until = Some(now.saturating_add(10_000));
    }

    pub(crate) fn awaiting_close(&self, now: u64) -> bool {
        self.io.confirm_until.is_some_and(|due| now <= due)
    }

    pub(crate) fn request_close(&mut self, now: u64, target: CloseTarget) -> CloseAction {
        if self.life.phase() == Phase::Ended {
            return CloseAction::Finish(target);
        }
        if let Some((waiting_for, _)) = &mut self.io.closing {
            if target == CloseTarget::Window {
                *waiting_for = target;
            }
            return CloseAction::Wait;
        }
        let confirmed = self.io.confirm_until.take().is_some_and(|due| now <= due);
        if !confirmed {
            let names = besides_shell(self.session.running().as_deref(), self.session.pid());
            let opaque = is_opaque(&self.profile).then_some(self.profile.as_str());
            if let Some(q) = question(&Runs::from(names, opaque), false) {
                self.arm_close(now);
                return CloseAction::Notice(format!(
                    "{}. Close again within 10 s to close now (the hang-up, or the console's close event, after which Windows gives programs about 5 s).",
                    q.words
                ));
            }
        }
        if self.session.close().is_err() {
            return CloseAction::Notice(
                "The tab could not begin its close. Close again to retry.".into(),
            );
        }
        self.life.close_asked();
        self.discard_waiting();
        self.io.closing = Some((target, now.saturating_add(5_000)));
        CloseAction::Wait
    }

    pub(crate) fn finish_close(&mut self, now: u64, acknowledged: bool) -> Option<CloseTarget> {
        let (target, due) = self.io.closing?;
        if acknowledged || self.session.is_closed() || now >= due {
            self.io.closing = None;
            Some(target)
        } else {
            None
        }
    }
}

#[cfg(test)]
#[path = "io_tests.rs"]
mod tests;
