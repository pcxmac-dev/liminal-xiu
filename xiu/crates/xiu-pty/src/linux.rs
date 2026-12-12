//! The Unix pty on Linux, WSL Ubuntu included (design §4.2), on rustix 1.1 and libc:
//!
//! 1. `posix_openpt(O_RDWR | O_NOCTTY | O_CLOEXEC)`, `grantpt`, `unlockpt`, `ptsname`; the follower opened `O_RDWR |
//!    O_NOCTTY | O_CLOEXEC`;
//! 2. its termios with `IUTF8` on, so the line discipline erases whole UTF-8 characters; the start size by
//!    `TIOCSWINSZ`, pixels included, clamped as on Windows;
//! 3. `std::process::Command`: the shell's path, its argv\[0] (§10.1), the follower as its standard handles, the
//!    environment (§4.3), the start folder, and [`crate::preexec`]'s plan between fork and exec;
//! 4. Xiu's copy of the follower is closed once the child runs, so EIO on the leader (Linux's hang-up) means every
//!    holder is gone;
//! 5. a resize is `TIOCSWINSZ` on the leader (the kernel sends SIGWINCH to the foreground group);
//! 6. what still runs: the session's processes from `/proc` ([`crate::procs`]).
//!
//! **Rule 1** (§3.2): the reader waits in `poll` on the leader and on a wake descriptor (an `eventfd`); closing the
//! tab signals the wake, and the reader closes the leader itself and returns. The writer waits the same way when the
//! pty's buffer is full, so a close never hangs behind a program that stops reading. No thread closes a descriptor
//! another may be reading: each holds its own (the reader the leader, the writer and the pty a duplicate each), and
//! the shell gets its hang-up once all three are closed.

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use parking_lot::Mutex;
use rustix::event::{EventfdFlags, PollFd, PollFlags, eventfd, poll};
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;
use rustix::pty::OpenptFlags;
use rustix::termios::{InputModes, OptionalActions, Winsize};

use crate::env::Bytes;
use crate::{Ended, Proc, Pty, Size, Spawned, preexec};

/// What to start in a new pty.
#[derive(Clone, Debug)]
pub struct Start {
    /// The program's absolute path (resolved, §10.1).
    pub program: String,
    /// Its argv\[0] (`-bash` for a login shell).
    pub arg0: String,
    pub args: Vec<String>,
    /// The start folder.
    pub cwd: Option<PathBuf>,
    /// The whole environment ([`crate::env::unix_vars`]).
    pub env: Vec<(Bytes, Bytes)>,
    pub size: Size,
}

fn winsize(size: Size) -> Winsize {
    let s = size.clamped();
    Winsize {
        ws_row: s.rows,
        ws_col: s.cols,
        ws_xpixel: s.px_width,
        ws_ypixel: s.px_height,
    }
}

/// A new pty pair: the leader, and the follower with `IUTF8` on and the start size set.
pub fn open(size: Size) -> io::Result<(OwnedFd, OwnedFd)> {
    let leader =
        rustix::pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
    rustix::pty::grantpt(&leader)?;
    rustix::pty::unlockpt(&leader)?;
    let name = rustix::pty::ptsname(&leader, Vec::new())?;
    let follower = rustix::fs::open(
        name.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let mut t = rustix::termios::tcgetattr(&follower)?;
    t.input_modes |= InputModes::IUTF8;
    rustix::termios::tcsetattr(&follower, OptionalActions::Now, &t)?;
    rustix::termios::tcsetwinsize(&leader, winsize(size))?;
    Ok((leader, follower))
}

/// Whether the follower's termios has `IUTF8` on (C2 checks it in a real pty).
pub fn has_iutf8(fd: impl AsFd) -> io::Result<bool> {
    Ok(rustix::termios::tcgetattr(fd)?
        .input_modes
        .contains(InputModes::IUTF8))
}

/// Starts `start` in a new pty. A missing or non-executable program is an error whose words say "not found"
/// ([`preexec::start_failed_words`]); no child then runs.
pub fn spawn(start: &Start) -> io::Result<Spawned> {
    xiu_core::Deployment::current().require_desktop()?;
    let (leader, follower) = open(start.size)?;
    // SAFETY: sysconf reads a limit.
    let fd_limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) } as i64;
    let steps = preexec::plan(fd_limit);
    let mut cmd = Command::new(&start.program);
    cmd.arg0(&start.arg0)
        .args(&start.args)
        .env_clear()
        .envs(
            start
                .env
                .iter()
                .map(|(k, v)| (OsStr::from_bytes(k), OsStr::from_bytes(v))),
        )
        .stdin(Stdio::from(follower.try_clone()?))
        .stdout(Stdio::from(follower.try_clone()?))
        .stderr(Stdio::from(follower.try_clone()?));
    if let Some(cwd) = &start.cwd {
        cmd.current_dir(cwd);
    }
    // SAFETY: the plan runs only async-signal-safe calls and allocates nothing (its steps were built above).
    unsafe {
        cmd.pre_exec(move || {
            preexec::run(&steps, &mut preexec::Libc).map_err(io::Error::from_raw_os_error)
        });
    }
    let child = cmd.spawn().map_err(|e| {
        io::Error::new(
            e.kind(),
            preexec::start_failed_words(e.kind(), &start.program),
        )
    })?;
    // step 4: the follower's copies go (the Command's own with it), so EIO on the leader means every holder is gone
    drop(cmd);
    drop(follower);
    let pid = child.id();
    // the waiter reaps it with waitpid; the Child only told its id
    drop(child);
    let flags = rustix::fs::fcntl_getfl(&leader)?;
    rustix::fs::fcntl_setfl(&leader, flags | OFlags::NONBLOCK)?;
    let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
    let writer = LeaderWriter {
        fd: leader.try_clone()?,
        wake: wake.clone(),
    };
    let own = leader.try_clone()?;
    let reader = LeaderReader {
        fd: Some(leader),
        wake: wake.clone(),
    };
    Ok(Spawned {
        reader: Box::new(reader),
        writer: Box::new(writer),
        pty: Arc::new(UnixPty {
            pid,
            leader: Mutex::new(Some(own)),
            wake,
            reaped: Mutex::new(false),
        }),
    })
}

/// Waits until `fd` is ready for `events`, or the wake is signalled (then `false`).
fn wait_ready(fd: &OwnedFd, events: PollFlags, wake: &OwnedFd) -> io::Result<bool> {
    loop {
        let mut fds = [PollFd::new(fd, events), PollFd::new(wake, PollFlags::IN)];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
        if !fds[1].revents().is_empty() {
            return Ok(false);
        }
        if !fds[0].revents().is_empty() {
            return Ok(true);
        }
    }
}

/// The reader's end: the leader itself, closed by the reader when the wake comes or the pty hangs up.
struct LeaderReader {
    fd: Option<OwnedFd>,
    wake: Arc<OwnedFd>,
}

impl Read for LeaderReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let Some(fd) = &self.fd else { return Ok(0) };
            if !wait_ready(fd, PollFlags::IN, &self.wake)? {
                self.fd = None; // the close: the reader closes the leader itself (rule 1)
                return Ok(0);
            }
            match rustix::io::read(fd, &mut *buf) {
                Ok(0) => {
                    self.fd = None;
                    return Ok(0);
                }
                Ok(n) => return Ok(n),
                Err(Errno::AGAIN) | Err(Errno::INTR) => continue,
                // Linux's hang-up: every holder of the follower is gone
                Err(Errno::IO) => {
                    self.fd = None;
                    return Ok(0);
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// The writer's end: a duplicate of the leader; a full buffer waits in `poll` beside the wake.
struct LeaderWriter {
    fd: OwnedFd,
    wake: Arc<OwnedFd>,
}

impl Write for LeaderWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            match rustix::io::write(&self.fd, buf) {
                Ok(n) => return Ok(n),
                Err(Errno::INTR) => continue,
                Err(Errno::AGAIN) => {
                    if !wait_ready(&self.fd, PollFlags::OUT, &self.wake)? {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "the tab is closing",
                        ));
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A child in a Unix pty.
pub struct UnixPty {
    pid: u32,
    /// The pty's own duplicate of the leader, for sizes and the foreground group; let go at the close.
    leader: Mutex<Option<OwnedFd>>,
    wake: Arc<OwnedFd>,
    /// The child was reaped: its pid may be another process's now, so nothing is sent to it any more.
    reaped: Mutex<bool>,
}

impl UnixPty {
    /// The pty's foreground process group (`tcgetpgrp`), while the tab is open.
    pub fn foreground(&self) -> Option<i32> {
        let leader = self.leader.lock();
        let fd = leader.as_ref()?;
        rustix::termios::tcgetpgrp(fd)
            .ok()
            .map(|p| p.as_raw_nonzero().get())
    }
}

impl Pty for UnixPty {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn resize(&self, size: Size) -> io::Result<()> {
        let leader = self.leader.lock();
        match leader.as_ref() {
            Some(fd) => Ok(rustix::termios::tcsetwinsize(fd, winsize(size))?),
            None => Ok(()), // closed: nothing to size
        }
    }

    fn wait(&self) -> Ended {
        let pid = self.pid as libc::pid_t;
        // first wait without reaping, so the pid stays the child's while `end_forcibly` may still use it
        loop {
            // SAFETY: `info` is written by the call.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let r = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOWAIT,
                )
            };
            if r == 0 {
                break;
            }
            if io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                return Ended::Unknown;
            }
        }
        let mut reaped = self.reaped.lock();
        let mut status = 0;
        // SAFETY: the child has ended (waitid said so): this reaps it at once.
        let r = unsafe { libc::waitpid(pid, &mut status, 0) };
        *reaped = true;
        if r == pid {
            Ended::from_wait_status(status)
        } else {
            Ended::Unknown
        }
    }

    fn close(&self) {
        // the pty's own duplicate goes, then the wake: the reader closes the leader, the writer stops
        drop(self.leader.lock().take());
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
    }

    fn close_gated(&self) -> bool {
        false // a Unix pty has no console host to meet while it starts (rule 6's gate is ConPTY's)
    }

    fn running(&self) -> Option<Vec<Proc>> {
        // the session's processes, and a foreground job they do not show (design §4.2, item 6)
        crate::procs::with_foreground(
            crate::procs::read_session(self.pid),
            self.foreground(),
            self.pid,
        )
    }

    fn end_forcibly(&self) -> io::Result<()> {
        let reaped = self.reaped.lock();
        if *reaped {
            return Ok(()); // the shell is gone; its pid is no longer its own
        }
        let procs = crate::procs::read_session(self.pid).unwrap_or_default();
        for p in procs {
            if let Some(pid) = rustix::process::Pid::from_raw(p.pid as i32) {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
        }
        drop(reaped);
        Ok(())
    }
}

impl Drop for UnixPty {
    fn drop(&mut self) {
        // a pty dropped open still lets its readers go
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
    }
}

/// These open real pty pairs and wake descriptors in this process; none starts a process (C2 does, asked).
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn pair() -> (OwnedFd, OwnedFd, Arc<OwnedFd>) {
        let (leader, follower) = open(Size {
            cols: 120,
            rows: 30,
            px_width: 960,
            px_height: 600,
        })
        .unwrap();
        let flags = rustix::fs::fcntl_getfl(&leader).unwrap();
        rustix::fs::fcntl_setfl(&leader, flags | OFlags::NONBLOCK).unwrap();
        let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).unwrap());
        (leader, follower, wake)
    }

    fn signal(wake: &OwnedFd) {
        rustix::io::write(wake, &1u64.to_ne_bytes()).unwrap();
    }

    #[test]
    fn a_new_pty_has_iutf8_and_its_size_with_pixels_clamped() {
        let (leader, follower, _) = pair();
        assert!(has_iutf8(&follower).unwrap());
        let ws = rustix::termios::tcgetwinsize(&follower).unwrap();
        assert_eq!(
            (ws.ws_col, ws.ws_row, ws.ws_xpixel, ws.ws_ypixel),
            (120, 30, 960, 600)
        );
        let (_big_leader, big) = open(Size::cells(5000, 9000)).unwrap();
        let ws = rustix::termios::tcgetwinsize(&big).unwrap();
        assert_eq!((ws.ws_col, ws.ws_row), (1000, 500));
        drop(leader);
    }

    /// Rule 1: a reader blocked in its poll returns once the wake is signalled, and it is the reader that closes
    /// the leader (the order "wake, then close by the reader"): the follower then sees the hang-up.
    #[test]
    fn a_blocked_read_ends_on_the_wake_and_the_reader_closes_the_leader() {
        let (leader, follower, wake) = pair();
        let mut reader = LeaderReader {
            fd: Some(leader),
            wake: wake.clone(),
        };
        let (tx, rx) = mpsc::channel();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            let n = reader.read(&mut buf).unwrap();
            tx.send(("returned", n, reader.fd.is_none())).unwrap();
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "the read did not block"
        );
        signal(&wake);
        let (what, n, closed) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((what, n, closed), ("returned", 0, true));
        t.join().unwrap();
        // the leader is gone: the follower reads its end (0) or EIO, never blocks
        let flags = rustix::fs::fcntl_getfl(&follower).unwrap();
        rustix::fs::fcntl_setfl(&follower, flags | OFlags::NONBLOCK).unwrap();
        let mut buf = [0u8; 8];
        match rustix::io::read(&follower, &mut buf) {
            Ok(0) | Err(Errno::IO) => {}
            other => panic!("the follower did not see the hang-up: {other:?}"),
        }
    }

    /// EIO on the leader is Linux's hang-up: what the follower wrote is read first, then the end.
    #[test]
    fn the_output_is_read_to_its_end_then_the_hang_up_ends_the_reader() {
        let (leader, follower, wake) = pair();
        rustix::io::write(&follower, b"bye").unwrap();
        drop(follower);
        let mut reader = LeaderReader {
            fd: Some(leader),
            wake,
        };
        let mut got = Vec::new();
        let mut buf = [0u8; 64];
        loop {
            let n = reader.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        // the line discipline turns \n into \r\n only for newlines; "bye" comes as it went
        assert_eq!(got, b"bye");
        assert!(reader.fd.is_none());
    }

    /// A writer blocked on a full pty (a program that stops reading) is released by the wake: the close never hangs
    /// behind it.
    #[test]
    fn a_writer_blocked_on_a_full_pty_is_released_by_the_wake() {
        let (leader, follower, wake) = pair();
        let mut writer = LeaderWriter {
            fd: leader.try_clone().unwrap(),
            wake: wake.clone(),
        };
        // raw, so the line discipline keeps what it is sent rather than dropping a full line's excess; then fill the
        // pty's input until it would block, and again after the kernel has moved its buffers on
        let mut t = rustix::termios::tcgetattr(&follower).unwrap();
        t.make_raw();
        rustix::termios::tcsetattr(&follower, OptionalActions::Now, &t).unwrap();
        let chunk = [b'x'; 4096];
        let mut filled = 0;
        for _ in 0..5 {
            loop {
                match rustix::io::write(&leader, &chunk) {
                    Ok(n) => filled += n,
                    Err(Errno::AGAIN) => break,
                    Err(e) => panic!("{e}"),
                }
                assert!(filled < 64 << 20, "the pty never filled");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let (tx, rx) = mpsc::channel();
        let t = std::thread::spawn(move || {
            tx.send(writer.write(&chunk).map_err(|e| e.kind())).unwrap();
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "the write did not block"
        );
        signal(&wake);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            Err(io::ErrorKind::BrokenPipe)
        );
        t.join().unwrap();
        drop(follower);
    }

    /// The pty's close lets its own descriptor go and wakes its readers; a resize after it does nothing.
    #[test]
    fn the_ptys_close_lets_its_descriptor_go_and_wakes_and_a_later_resize_does_nothing() {
        let (leader, _follower, wake) = pair();
        let pty = UnixPty {
            pid: u32::MAX, // no process: nothing here waits or signals
            leader: Mutex::new(Some(leader.try_clone().unwrap())),
            wake: wake.clone(),
            reaped: Mutex::new(true),
        };
        pty.resize(Size::cells(90, 20)).unwrap();
        let ws = rustix::termios::tcgetwinsize(&leader).unwrap();
        assert_eq!((ws.ws_col, ws.ws_row), (90, 20));
        assert!(!pty.close_gated());
        pty.close();
        assert!(pty.leader.lock().is_none());
        let mut fds = [PollFd::new(&*wake, PollFlags::IN)];
        let ready = poll(&mut fds, Some(&rustix::event::Timespec::default())).unwrap();
        assert_eq!(ready, 1, "the wake is signalled");
        pty.resize(Size::cells(10, 10)).unwrap();
        // a reaped child is never signalled
        pty.end_forcibly().unwrap();
    }
}
