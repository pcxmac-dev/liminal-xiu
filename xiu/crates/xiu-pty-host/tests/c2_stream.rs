//! C2 (design §16.2): the Unix pty and the pty host, for real. **It starts processes** (`liminal-xiu-pty` and the
//! account's login shell in a pty), so it is a check that is asked each time, never a test that runs by itself: it is
//! ignored, and even with `--ignored` it refuses to run unless `XIU_C2=asked` is set. It runs in WSL Ubuntu, in a
//! `~/liminal/try` clone only (never the clones the apps run from); the plan, the commands and what passes are in the
//! planning logs (`2026-12-07/T10-0.23.2/c2-plan.md`).
//!
//! Each case drives the host over its pipes as a window would: hellos, input, sizes, acks, the closes and the end of
//! its input. After each, the case checks that the host has exited and that no process of the shell's session is
//! left (`/proc`), and says what it found on standard output for the log.
#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use xiu_stream::{Agreed, Cells, Client, CloseMode, EndKind, Host, PROTOCOL, Reader};

struct HostRun {
    child: Child,
    stdin: Option<ChildStdin>,
    frames: Receiver<Host>,
    output: Vec<u8>,
    log: Vec<String>,
}

fn asked() {
    assert_eq!(
        std::env::var("XIU_C2").as_deref(),
        Ok("asked"),
        "C2 starts processes: it runs only when asked (XIU_C2=asked), in a ~/liminal/try clone"
    );
}

fn start(profile: &str, size: Cells) -> HostRun {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    xiu_core::Deployment::current()
        .require_desktop()
        .expect("C2 is desktop-only");
    let vars = xiu_pty::env::unix_source()
        .into_iter()
        .map(|(key, value)| (OsString::from_vec(key), OsString::from_vec(value)));
    // One fresh signing key for this desktop helper only. The third inherited
    // pipe is private to the parent, independent of the framed stream.
    let mut key = [0; 32];
    std::fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut key)
        .unwrap();
    let grant = xiu_stream::spawn::Grant::new(key, "").unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_liminal-xiu-pty"))
        .env_clear()
        .envs(vars)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(reader)
        .spawn()
        .expect("liminal-xiu-pty did not start");
    writer.write_all(&grant.parent_bytes()).unwrap();
    drop(writer);
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = Reader::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match out.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            reader.push(&buf[..n]);
            while let Ok(Some((ty, p))) = reader.next_frame() {
                let m = Host::decode(ty, &p, &Agreed::none()).expect("a frame the client refuses");
                if tx.send(m).is_err() {
                    return;
                }
            }
        }
    });
    let mut run = HostRun {
        stdin: child.stdin.take(),
        child,
        frames: rx,
        output: Vec::new(),
        log: Vec::new(),
    };
    let hello = run.next(Duration::from_secs(5)).expect("no hello");
    assert!(
        matches!(
            hello,
            Host::Hello {
                protocol: PROTOCOL,
                ..
            }
        ),
        "{hello:?}"
    );
    run.send(
        &grant
            .hello("c2".into(), size, profile.into(), None, vec![])
            .unwrap(),
    );
    run
}

impl HostRun {
    fn send(&mut self, m: &Client) {
        if let Some(stdin) = &mut self.stdin {
            let _ = stdin.write_all(&m.encode());
        }
    }

    /// The next message that is not output or a log record (those are kept), within `wait`.
    fn next(&mut self, wait: Duration) -> Option<Host> {
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(left).ok()? {
                Host::Output(b) => {
                    self.send(&Client::Ack(b.len() as u32));
                    self.output.extend(b);
                }
                Host::Log { message, .. } => self.log.push(message),
                // the input credit (review B1): this client's input is small
                Host::InputTaken(_) => {}
                m => return Some(m),
            }
        }
    }

    /// Output until `needle` appears, within `wait`.
    fn output_until(&mut self, needle: &str, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if String::from_utf8_lossy(&self.output).contains(needle) {
                return true;
            }
            if let Ok(m) = self.frames.recv_timeout(Duration::from_millis(50)) {
                match m {
                    Host::Output(b) => {
                        self.send(&Client::Ack(b.len() as u32));
                        self.output.extend(b);
                    }
                    Host::Log { message, .. } => self.log.push(message),
                    Host::InputTaken(_) => {}
                    other => panic!("{other:?} while waiting for {needle:?}"),
                }
            }
        }
        String::from_utf8_lossy(&self.output).contains(needle)
    }

    fn input(&mut self, text: &str) {
        self.send(&Client::Input(text.as_bytes().to_vec()));
    }

    /// The host's exit within `wait`; its status.
    fn exited(&mut self, wait: Duration) -> Option<std::process::ExitStatus> {
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if let Ok(Some(s)) = self.child.try_wait() {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

/// The processes of a session still alive, from `/proc` (names).
fn session_left(sid: i32) -> Vec<String> {
    let mut left = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let name = e.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            && let Some(close) = stat.rfind(')')
        {
            let f: Vec<&str> = stat[close + 1..].split_whitespace().collect();
            if f.get(3).and_then(|s| s.parse::<i32>().ok()) == Some(sid) {
                left.push(stat[stat.find('(').unwrap() + 1..close].to_string());
            }
        }
    }
    left
}

fn shell_pid(run: &HostRun) -> i32 {
    // term.open's record names the pid
    run.log
        .iter()
        .find_map(|l| {
            let at = l.find("pid ")?;
            l[at + 4..].split(',').next()?.trim().parse().ok()
        })
        .expect("no term.open record with the shell's pid")
}

const CELLS: Cells = Cells {
    cols: 100,
    rows: 30,
    px_width: 800,
    px_height: 600,
};

#[test]
#[ignore = "C2: starts liminal-xiu-pty and a real shell; asked (design §16.2)"]
fn c2_size_iutf8_output_and_exit() {
    asked();
    let mut r = start("login", CELLS);
    assert_eq!(
        r.next(Duration::from_secs(10)),
        Some(Host::Started {
            cols: 100,
            rows: 30,
            name: "login shell".into()
        })
    );
    r.input("stty size; stty -a | tr ' ' '\\n' | grep -x iutf8; printf 'xiu-%s\\n' ok; exit 0\n");
    assert!(
        r.output_until("xiu-ok", Duration::from_secs(10)),
        "no xiu-ok"
    );
    let text = String::from_utf8_lossy(&r.output).to_string();
    assert!(text.contains("30 100"), "stty size: {text:?}");
    assert!(
        text.lines().any(|l| l.trim() == "iutf8"),
        "IUTF8 is not set"
    );
    let pid = shell_pid(&r);
    match r.next(Duration::from_secs(10)) {
        Some(Host::Ended {
            status: 0,
            kind: EndKind::Exit,
            ..
        }) => {}
        other => panic!("{other:?}"),
    }
    assert!(
        r.exited(Duration::from_secs(5))
            .is_some_and(|s| s.success())
    );
    assert!(
        session_left(pid).is_empty(),
        "left: {:?}",
        session_left(pid)
    );
    println!("C2 size/IUTF8/exit: ok; records: {:?}", r.log);
}

#[test]
#[ignore = "C2: starts liminal-xiu-pty and a real shell; asked (design §16.2)"]
fn c2_a_resize_reaches_the_shell_as_sigwinch() {
    asked();
    let mut r = start("login", CELLS);
    r.next(Duration::from_secs(10));
    r.input("trap 'echo WINCH-$(stty size)' WINCH; echo ready; sleep 5 & wait; echo done\n");
    assert!(r.output_until("ready", Duration::from_secs(10)));
    r.send(&Client::Resize(Cells {
        cols: 90,
        rows: 20,
        px_width: 720,
        px_height: 400,
    }));
    assert!(
        r.output_until("WINCH-20 90", Duration::from_secs(10)),
        "no SIGWINCH"
    );
    r.input("exit 0\n");
    r.next(Duration::from_secs(10));
    assert!(r.exited(Duration::from_secs(5)).is_some());
}

#[test]
#[ignore = "C2: starts liminal-xiu-pty and a real shell; asked (design §16.2)"]
fn c2_the_end_of_input_hangs_up_the_shell_and_the_host_exits() {
    asked();
    let mut r = start("login", CELLS);
    r.next(Duration::from_secs(10));
    r.input("echo ready\n");
    assert!(r.output_until("ready", Duration::from_secs(10)));
    let pid = shell_pid(&r);
    drop(r.stdin.take()); // whoever started the host is gone
    let ended = r.next(Duration::from_secs(10));
    assert!(matches!(ended, Some(Host::Ended { .. })), "{ended:?}");
    assert!(
        r.exited(Duration::from_secs(10)).is_some(),
        "the host is still running"
    );
    assert!(
        session_left(pid).is_empty(),
        "left: {:?}",
        session_left(pid)
    );
    println!("C2 end of input: {ended:?}; records: {:?}", r.log);
}

#[test]
#[ignore = "C2: starts liminal-xiu-pty and a real shell; asked (design §16.2)"]
fn c2_interrupt_then_close_and_close_now() {
    asked();
    let mut r = start("login", CELLS);
    r.next(Duration::from_secs(10));
    r.input("sleep 100\n");
    std::thread::sleep(Duration::from_millis(500));
    r.send(&Client::BusyQuery);
    // a login shell's profile may start more than the job (review m16): the job is among them
    let busy = r.next(Duration::from_secs(5));
    assert!(
        matches!(&busy, Some(Host::Busy(b)) if b.iter().any(|n| n == "sleep")),
        "{busy:?}"
    );
    let pid = shell_pid(&r);
    let asked = Instant::now();
    r.send(&Client::Close(CloseMode::InterruptThenClose));
    // Ctrl+C ended the job (review M1: never behind queued input, never lost), so the hang-up followed at once: an
    // unasked busy at 10 s would say the job outlived it (review M2)
    let ended = r.next(Duration::from_secs(15));
    assert!(matches!(ended, Some(Host::Ended { .. })), "{ended:?}");
    assert!(
        asked.elapsed() < Duration::from_secs(9),
        "the close took {:?}: Ctrl+C did not end the job",
        asked.elapsed()
    );
    assert!(r.exited(Duration::from_secs(10)).is_some());
    assert!(session_left(pid).is_empty());
    println!("C2 interrupt-then-close: {ended:?}; records: {:?}", r.log);
    let mut r = start("login", CELLS);
    r.next(Duration::from_secs(10));
    let pid = shell_pid(&r);
    r.send(&Client::Close(CloseMode::Now));
    let ended = r.next(Duration::from_secs(10));
    assert!(matches!(ended, Some(Host::Ended { .. })), "{ended:?}");
    assert!(r.exited(Duration::from_secs(10)).is_some());
    assert!(session_left(pid).is_empty());
    println!("C2 closes: ok; last end {ended:?}");
}

#[test]
#[ignore = "C2: starts liminal-xiu-pty and a real shell; asked (design §16.2)"]
fn c2_flow_control_stops_at_two_mib_unacknowledged() {
    asked();
    let mut r = start("login", CELLS);
    r.next(Duration::from_secs(10));
    r.input("head -c 8000000 /dev/zero | tr '\\0' x; echo; echo flowed\n");
    // read without acknowledging: the host must stop near 2 MiB
    let mut got = 0usize;
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        if let Ok(Host::Output(b)) = r.frames.recv_timeout(Duration::from_millis(50)) {
            got += b.len();
            r.output.extend(b);
        }
    }
    assert!(
        ((2 << 20) - (64 << 10)..=(2 << 20) + (64 << 10)).contains(&got),
        "{got} bytes without an ack"
    );
    r.send(&Client::Ack(got as u32));
    assert!(r.output_until("flowed", Duration::from_secs(30)));
    r.input("exit 0\n");
    r.next(Duration::from_secs(10));
    assert!(r.exited(Duration::from_secs(5)).is_some());
    println!("C2 flow control: {got} bytes before the first ack");
}

#[test]
#[ignore = "C2: starts liminal-xiu-pty; asked (design §16.2)"]
fn c2_an_unknown_profile_starts_nothing() {
    asked();
    let mut r = start("/bin/sh", CELLS);
    match r.next(Duration::from_secs(5)) {
        Some(Host::Ended {
            kind: EndKind::NotStarted,
            ..
        }) => {}
        other => panic!("{other:?}"),
    }
    assert!(r.exited(Duration::from_secs(5)).is_some());
}
