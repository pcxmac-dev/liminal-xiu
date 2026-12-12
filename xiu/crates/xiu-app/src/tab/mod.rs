//! The window owns the tab's lifecycle; its session workers only parse, queue, and wake.
mod closing;
pub(crate) mod io;
pub(crate) mod scroll;
pub(crate) mod shutdown;
mod start;
#[cfg(test)]
pub(super) mod tests;
mod viewer;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use xiu_core::menu::Menu;
use xiu_core::question;
use xiu_core::wake::{UserEvent, WakeSender};
use xiu_pty::lifecycle::{Do, Kind, Life, Phase, ended_hint, ended_line};
use xiu_pty::rules::FairLock;
use xiu_pty::session::{Event, Feed, Notify, Session};
use xiu_pty::{Ended, Size, running};
use xiu_term::{Config, TabKind, Term};

use start::Started;
pub(crate) use start::{StartError, Starter, SystemStarter};

pub(crate) struct TabState {
    pub term: Term,
    pub(crate) scroll: scroll::Scroll,
    pub(crate) history_epoch: u64,
    epoch: Instant,
}

impl Feed for TabState {
    fn feed(&mut self, chunk: &[u8], replies: &mut Vec<Vec<u8>>) {
        // advance_at calls advance with the window's clock, including for private OSC leases.
        self.term
            .advance_at(self.epoch.elapsed().as_millis() as u64, chunk);
        self.scroll.clamp(&self.term);
        if !chunk.is_empty() && !self.term.alt_screen() && self.scroll.anchor.is_some() {
            self.scroll.new_output = true;
        }
        let reply = self.term.take_replies();
        if !reply.is_empty() {
            replies.push(reply);
        }
    }
}

type Events = Arc<Mutex<VecDeque<Event>>>;

// Only once-per-worker events enter this queue. The unbounded stream of Output events uses
// Session's wake flag and never occupies a slot. Allocate before any worker can call notify.
const EVENT_CAP: usize = 64;

fn status_hint(kind: Kind, how: Ended) -> i32 {
    match (kind, how) {
        (Kind::Conpty, Ended::Exit(code)) => code,
        (Kind::Conpty, Ended::Status(status)) => status as i32,
        (_, Ended::Exit(code)) => code << 8,
        (_, Ended::Signal(signal)) => signal,
        _ => 0, // Unknown is carried intact in the queue.
    }
}

fn notify<P: Send + Sync + 'static>(
    tab: u64,
    kind: Kind,
    events: Events,
    wakes: WakeSender<P>,
) -> Notify {
    Arc::new(move |event| {
        if event != Event::Output {
            let mut queue = events.lock().unwrap();
            if queue.len() < EVENT_CAP {
                queue.push_back(event);
            }
        }
        wakes.send(match event {
            Event::Exited(how) => UserEvent::ChildExited {
                tab,
                status: status_hint(kind, how),
            },
            _ => UserEvent::PtyOutput { tab },
        });
    })
}

#[derive(Default)]
pub(crate) struct Update {
    /// Accepted viewer data. No host actions are performed by this window.
    pub viewer: Vec<xiu_term::ViewerAction>,
    pub notices: Vec<String>,
    pub bell: bool,
    pub close_ack: bool,
    pub failed: bool,
}

pub(crate) struct Tab {
    pub id: u64,
    pub profile: String,
    pub title: String,
    pub state: Arc<FairLock<TabState>>,
    pub session: Arc<Session>,
    pub widget: Option<Menu>,
    pub(crate) preedit: Option<(String, Option<(usize, usize)>)>,
    pub(crate) widget_generation: u64,
    close: Option<closing::Close>,
    chrome_dirty: bool,
    close_notice: bool,
    kind: Kind,
    life: Life,
    pub(crate) io: io::TabIo,
    events: Events,
    pub failed: bool,
    viewer: viewer::Sink,
    poll_left_at: Option<u64>,
}

impl Tab {
    pub(crate) fn start<P: Send + Sync + 'static>(
        id: u64,
        size: Size,
        starter: &dyn Starter,
        wakes: WakeSender<P>,
        epoch: Instant,
        keyboard: &mut crate::keyboard::Keyboard,
    ) -> Result<Self, StartError> {
        assert_ne!(id, 0, "the line shell owns id zero");
        let started = starter.start(size)?;
        let kind = started.kind;
        let mut term = Term::new(Config {
            cols: size.cols.into(),
            rows: size.rows.into(),
            kind: if kind == Kind::Conpty {
                TabKind::ConptyInbox
            } else {
                TabKind::Program
            },
            ..Default::default()
        });
        term.keyboard_foreground(1);
        keyboard.transfer_owner(&mut term, true);
        let state = Arc::new(FairLock::new(TabState {
            term,
            epoch,
            scroll: scroll::Scroll::default(),
            history_epoch: 0,
        }));
        let events = Arc::new(Mutex::new(VecDeque::with_capacity(EVENT_CAP)));
        let session = starter
            .connect(
                started.spawned,
                state.clone(),
                notify(id, kind, events.clone(), wakes),
            )
            .map_err(|e| {
                state.with(|s| keyboard.transfer_owner(&mut s.term, false));
                StartError::io(&started.profile, e)
            })?;
        let mut life = Life::new(kind);
        life.spawned();
        log::info!("term.open: tab {id} pid {}", session.pid());
        Ok(Self {
            id,
            profile: started.profile,
            title: String::new(),
            state,
            session: Arc::new(session),
            widget: None,
            preedit: None,
            widget_generation: 0,
            close: None,
            chrome_dirty: false,
            close_notice: false,
            kind,
            life,
            io: io::TabIo::new(size),
            events,
            failed: false,
            viewer: viewer::Sink::local(),
            poll_left_at: None,
        })
    }

    pub(crate) fn ended(&self) -> bool {
        self.life.phase() == Phase::Ended
    }

    pub(crate) fn accepts_input(&self) -> bool {
        !self.failed && matches!(self.life.phase(), Phase::Running | Phase::Draining)
    }

    pub(crate) fn take_wake(&mut self, now: u64) -> Update {
        let mut update = Update::default();
        let mut requests = Vec::new();
        let session_events = self.state.with(|s| {
            for event in s.term.take_events() {
                match event {
                    xiu_term::Event::Title(value) => self.title = value,
                    xiu_term::Event::Bell => update.bell = true,
                    xiu_term::Event::Viewer(action) => requests.push(action),
                }
            }
            // RIS can clear the title after the last OSC title event, even in the same read.
            if self.title != s.term.title() {
                s.term.title().clone_into(&mut self.title);
            }
            let queued: Vec<_> = self.events.lock().unwrap().drain(..).collect();
            // Lower the flag before releasing the Term: a subsequent read can't go unwoken.
            self.session.frame_taken();
            queued
        });
        // Never perform a filesystem check while holding the reader's lock.
        update.viewer = requests
            .into_iter()
            .filter_map(|a| self.viewer.route(a))
            .collect();
        for event in session_events {
            match event {
                Event::Exited(how) => {
                    self.preedit = None;
                    self.release_keyboard();
                    self.discard_paste();
                    let action = self.life.exited(
                        how,
                        running::besides_shell(
                            self.session.running().as_deref(),
                            self.session.pid(),
                        ),
                    );
                    update.close_ack = !matches!(action, Do::AskLeftBehind(_));
                    self.act(action, now);
                }
                Event::OutputEnded => {
                    self.release_keyboard();
                    let action = self.life.output_ended();
                    self.act(action, now);
                }
                Event::Closed => update.close_ack = true,
                Event::CloseIgnored => {} // Closer owns the second question and its deadline.
                Event::FeedFailed | Event::WriteFailed if !self.failed => {
                    self.preedit = None;
                    self.failed = true;
                    self.discard_paste();
                    self.release_keyboard();
                    update.failed = true;
                    let failure = if event == Event::FeedFailed {
                        "reader"
                    } else {
                        "writer"
                    };
                    log::warn!("term.end: tab {} {failure}", self.id);
                    update.notices.push(format!(
                        "The {} tab's {failure} failed. The line shell is available here.",
                        self.profile
                    ));
                }
                Event::Output | Event::FeedFailed | Event::WriteFailed => {}
            }
        }
        update
    }

    fn release_keyboard(&self) {
        self.state.with(|s| s.term.keyboard_release());
    }

    fn act(&mut self, action: Do, now: u64) {
        match action {
            Do::ClosePty => self.hangup_result(closing::Hangup::AfterExit, self.session.close()),
            Do::AskLeftBehind(names) => {
                self.poll_left_at = Some(now.saturating_add(500));
                if self.close.is_none() || self.window_question() {
                    self.set_tab_question(Some(question::left_behind(&names)));
                }
            }
            Do::Ended(how) => {
                self.discard_paste();
                self.clear_widget();
                let time = xiu_core::stamp::now();
                let at = time
                    .split_once('T')
                    .and_then(|(_, clock)| clock.split('.').next())
                    .unwrap_or("??:??:??");
                let line = ended_line(how, at);
                let hint = ended_hint(true);
                self.state.with(|s| {
                    // Leave an unfinished escape string and the alternate screen. Restore text
                    // attributes, margins and ordinary wrapping before writing Xiu's last line.
                    s.term
                        .advance(b"\x18\x1b\\\x1b[?1049l\x1b[!p\x1b[?2026l\r\n");
                    s.term
                        .advance(format!("\x1b[2;3m{line} · {hint}\x1b[0m").as_bytes());
                    s.term.keyboard_release();
                });
                self.poll_left_at = None;
                log::info!("term.end: tab {} {}", self.id, how.kind());
            }
            Do::Nothing | Do::StartAgain => {}
        }
    }

    pub(crate) fn left_behind_deadline(&self) -> Option<u64> {
        self.poll_left_at
    }

    pub(crate) fn poll_left_behind(&mut self, now: u64) -> bool {
        if !self.poll_left_at.is_some_and(|due| now >= due) {
            return false;
        }
        let left = running::besides_shell(self.session.running().as_deref(), self.session.pid());
        if left.is_some_and(|names| names.is_empty()) {
            self.poll_left_at = None;
            self.set_tab_question(None);
            self.act(Do::ClosePty, now);
            return true;
        }
        self.poll_left_at = Some(now.saturating_add(500));
        false
    }

    fn show_widget(&mut self, menu: Menu) {
        self.close_notice = false;
        self.widget_generation = self.widget_generation.wrapping_add(1);
        self.widget = Some(menu);
        self.chrome_dirty = true;
    }

    fn clear_widget(&mut self) {
        self.close_notice = false;
        if self.widget.take().is_some() {
            self.widget_generation = self.widget_generation.wrapping_add(1);
            self.chrome_dirty = true;
        }
    }

    pub(crate) fn take_chrome_dirty(&mut self) -> bool {
        std::mem::take(&mut self.chrome_dirty)
    }

    pub(crate) fn take_close_notice(&mut self) -> bool {
        std::mem::take(&mut self.close_notice)
    }

    pub(crate) fn restart<P: Send + Sync + 'static>(
        &mut self,
        size: Size,
        starter: &dyn Starter,
        wakes: WakeSender<P>,
    ) -> Result<(), StartError> {
        // Tentatively stage the next lifecycle. If the new shell cannot start the old tab is
        // still ended and root can explain the error.
        let mut life = self.life.clone();
        if life.enter() != Do::StartAgain {
            return Ok(());
        }
        let Started {
            spawned,
            kind,
            profile,
        } = starter.start(size)?;
        let events = Arc::new(Mutex::new(VecDeque::with_capacity(EVENT_CAP)));
        // Registration can fail after the new reader has already started. Give it separate
        // state so such a reader can never touch the ended screen. On success transfer the
        // old screen, archive it (ED 2), and home (RIS), before the reader's first chunk.
        let state = Arc::new(FairLock::new(TabState {
            term: Term::new(Config {
                cols: 2,
                rows: 1,
                ..Default::default()
            }),
            epoch: self.state.with(|s| s.epoch),
            scroll: scroll::Scroll::default(),
            history_epoch: 0,
        }));
        let session = state.with(|s| {
            let session = starter
                .connect(
                    spawned,
                    state.clone(),
                    notify(self.id, kind, events.clone(), wakes),
                )
                .map_err(|e| StartError::io(&profile, e))?;
            self.state.with(|old| std::mem::swap(s, old));
            s.scroll = scroll::Scroll::default();
            s.history_epoch = s.history_epoch.wrapping_add(1);
            s.term.advance(b"\x1b[2J\x1bc");
            s.term.keyboard_foreground(1);
            s.term.resize(size.cols.into(), size.rows.into());
            Ok(session)
        })?;
        self.state = state;
        self.session = Arc::new(session);
        self.preedit = None;
        self.widget = None;
        self.close_notice = false;
        self.close = None;
        self.poll_left_at = None;
        self.chrome_dirty = true;
        self.events = events;
        self.kind = kind;
        self.profile = profile;
        self.viewer = viewer::Sink::local();
        self.title.clear();
        self.io = io::TabIo::new(size);
        self.failed = false;
        life.spawned();
        self.life = life;
        log::info!("term.open: tab {} pid {}", self.id, self.session.pid());
        Ok(())
    }
}
