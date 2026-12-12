//! The system can end the process when its budget expires. Never join a worker.
use std::sync::{Arc, Mutex};
use std::time::Duration;
use xiu_pty::close::{Act, Closer, INTERRUPT_WAIT, Runs};
use xiu_pty::running::besides_shell;
use xiu_pty::session::Session;

type Registered = (u64, Arc<Session>);

#[derive(Default, Clone)]
pub(crate) struct Sessions(Arc<Mutex<Vec<Registered>>>);

impl Sessions {
    pub(crate) fn register(&self, id: u64, session: &Arc<Session>) {
        let mut sessions = self.0.lock().unwrap();
        sessions.retain(|(existing, _)| *existing != id);
        sessions.push((id, session.clone()));
    }

    pub(crate) fn remove(&self, id: u64) {
        self.0
            .lock()
            .unwrap()
            .retain(|(existing, _)| *existing != id);
    }
}

/// Clock decisions for one tab. The caller does the I/O and brings back the
/// next sample. In particular, an expired budget never depends on Closer::done.
struct Plan {
    closer: Closer,
    exit_until: Option<Duration>,
    retry: Option<Duration>,
}

impl Plan {
    fn hang_up(&mut self, now: Duration, runs: &Runs, budget: Budget, hangup_at: Duration) -> bool {
        let hangup = self.closer.tick(now, runs) == Some(Act::Hangup);
        // Only Windows has a smaller budget than Closer allows for Ctrl+C.
        let windows_deadline = budget.interrupt() < INTERRUPT_WAIT && now >= hangup_at;
        if hangup || windows_deadline {
            self.exit_until = Some(now.min(hangup_at).saturating_add(Duration::from_secs(1)));
            return true;
        }
        false
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Budget {
    #[cfg(any(windows, test))]
    Windows,
    #[cfg(any(unix, test))]
    Sigterm,
}

impl Budget {
    fn interrupt(self) -> Duration {
        match self {
            #[cfg(any(windows, test))]
            Self::Windows => Duration::from_secs(3),
            #[cfg(any(unix, test))]
            Self::Sigterm => INTERRUPT_WAIT,
        }
    }
}

pub(crate) struct Shutdown {
    tabs: Vec<(Arc<Session>, Plan)>,
    budget: Budget,
    hangup_at: Duration,
    next: Duration,
}

impl Shutdown {
    pub(crate) fn start(
        sessions: &Sessions,
        budget: Budget,
        now: Duration,
        save: impl FnOnce(),
    ) -> Self {
        save();
        let sessions = sessions.0.lock().unwrap().clone();
        let tabs = sessions
            .into_iter()
            .map(|(id, session)| {
                let (closer, first) = Closer::shutdown(now);
                if first == Act::Interrupt {
                    session.interrupt();
                }
                log::info!("term.close: tab={id} question=none answer=none how=end-session");
                (
                    session,
                    Plan {
                        closer,
                        exit_until: None,
                        retry: None,
                    },
                )
            })
            .collect();
        Self {
            tabs,
            budget,
            hangup_at: now.saturating_add(budget.interrupt()),
            next: now,
        }
    }

    /// Returns the next wake on the caller's monotonic clock. None means exit.
    pub(crate) fn tick(&mut self, now: Duration) -> Option<Duration> {
        self.tick_with(now, Session::close)
    }

    fn tick_with(
        &mut self,
        now: Duration,
        mut close: impl FnMut(&Session) -> std::io::Result<()>,
    ) -> Option<Duration> {
        if now < self.next {
            return Some(self.next);
        }
        let hard_end = self.hangup_at.saturating_add(Duration::from_secs(1));
        self.tabs.retain_mut(|(session, plan)| {
            let hangup = if let Some(until) = plan.exit_until {
                if now >= until {
                    return false;
                }
                plan.retry.take_if(|due| now >= *due).is_some()
            } else {
                let processes = session.running();
                let runs = Runs::from(besides_shell(processes.as_deref(), session.pid()), None);
                plan.hang_up(now, &runs, self.budget, self.hangup_at)
            };
            if hangup && close(session).is_err() {
                // Failure to schedule the closer is retryable. Keep the original
                // deadline, including if every attempt during the grace fails.
                let until = plan.exit_until.unwrap();
                plan.retry = Some(now.saturating_add(Duration::from_millis(100)).min(until));
                log::warn!("term.close: end-session graceful close could not start");
            }
            now < hard_end
        });
        if self.tabs.is_empty() {
            return None;
        }
        self.next = self
            .tabs
            .iter()
            .map(|(_, plan)| {
                plan.retry.or(plan.exit_until).unwrap_or_else(|| {
                    now.saturating_add(Duration::from_millis(500))
                        .min(self.hangup_at)
                })
            })
            .min()
            .unwrap();
        Some(self.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::tests::Harness;
    use std::sync::atomic::Ordering;
    use xiu_pty::Proc;
    use xiu_pty::lifecycle::Kind;

    #[test]
    fn a_failed_close_retries_without_extending_the_exit_grace() {
        let h = Harness::new(Kind::Linux);
        let registry = Sessions::default();
        registry.register(h.tab.id, &h.tab.session);
        let mut run = Shutdown::start(&registry, Budget::Windows, Duration::ZERO, || {});
        assert_eq!(
            run.tick_with(Duration::ZERO, |_| Err(
                std::io::ErrorKind::WouldBlock.into()
            )),
            Some(Duration::from_millis(100))
        );
        assert!(h.closed.try_recv().is_err());
        assert_eq!(
            run.tick(Duration::from_millis(100)),
            Some(Duration::from_secs(1))
        );
        h.closed.recv_timeout(Duration::from_secs(4)).unwrap();
        assert_eq!(run.tick(Duration::from_secs(1)), None);
        assert_eq!(h.forced.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn every_shutdown_saves_first_interrupts_then_gracefully_closes_on_its_budget() {
        for budget in [Budget::Windows, Budget::Sigterm] {
            let h = Harness::new(Kind::Linux);
            h.running.lock().unwrap().as_mut().unwrap().push(Proc {
                pid: 72,
                name: "active".into(),
            });
            let sessions = Sessions::default();
            sessions.register(h.tab.id, &h.tab.session);
            let mut saved = false;
            let mut run = Shutdown::start(&sessions, budget, Duration::ZERO, || {
                // A worker acknowledgement makes this an order check even if
                // the caller and writer run at very different speeds.
                h.tab.session.key(b"save");
                assert_eq!(
                    h.writes.recv_timeout(Duration::from_secs(4)).unwrap(),
                    b"save"
                );
                assert!(h.closed.try_recv().is_err());
                saved = true;
            });
            assert!(saved);
            assert_eq!(h.writes.recv_timeout(Duration::from_secs(4)).unwrap(), [3]);
            let due = if budget == Budget::Windows { 3 } else { 10 };
            for half in 0..due * 2 {
                assert_eq!(
                    run.tick(Duration::from_millis(500 * half)),
                    Some(Duration::from_millis(500 * (half + 1)))
                );
                assert!(h.closed.try_recv().is_err());
            }
            assert_eq!(
                run.tick(Duration::from_secs(due)),
                Some(Duration::from_secs(due + 1))
            );
            h.closed.recv_timeout(Duration::from_secs(4)).unwrap();
            assert_eq!(run.tick(Duration::from_secs(due + 1)), None);
            assert_eq!(h.forced.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn an_idle_session_hangs_up_on_the_first_tick_even_with_time_left() {
        let h = Harness::new(Kind::Conpty);
        let registry = Sessions::default();
        registry.register(h.tab.id, &h.tab.session);
        let mut run = Shutdown::start(&registry, Budget::Windows, Duration::ZERO, || {});
        assert_eq!(run.tick(Duration::ZERO), Some(Duration::from_secs(1)));
        h.closed.recv_timeout(Duration::from_secs(4)).unwrap();
        assert_eq!(run.tick(Duration::from_secs(1)), None);
        assert_eq!(h.forced.load(Ordering::SeqCst), 0);
    }
}
