//! C1's check of WSL's pipes (design §4.4 and §16.2): `wsl.exe -d Ubuntu --exec /bin/cat` with pipes as its
//! standard input and output. Every byte value is sent and compared, the round trip is timed, and the end of the
//! input must come back as the end of the output. The check itself is [`check`], over any reader and writer, so it
//! is tested against an echo in this process; [`run_wsl`] starts `wsl.exe` only when C1 is run, with your yes.

use std::io::{Read, Write};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// What the check found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub sent: usize,
    pub received: usize,
    /// The first offset where what came back differs, if any.
    pub first_difference: Option<usize>,
    /// Each one-byte round trip, in milliseconds.
    pub round_trips_ms: Vec<f64>,
    /// Whether the end of the input came back as the end of the output, within 5 s.
    pub end_passed_on: bool,
    pub bulk_ms: f64,
}

impl Report {
    /// Byte-clean, prompt (the median round trip under 50 ms) and passing the end of input on.
    pub fn passes(&self) -> bool {
        self.sent == self.received
            && self.first_difference.is_none()
            && self.end_passed_on
            && self.median_ms().is_some_and(|m| m < 50.0)
    }

    pub fn median_ms(&self) -> Option<f64> {
        let mut v = self.round_trips_ms.clone();
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        Some(v[v.len() / 2])
    }

    /// The report as lines for the log.
    pub fn lines(&self) -> String {
        format!(
            "sent {} bytes, received {}, first difference {:?}, end of input passed on: {}, bulk {:.1} ms, \
             one-byte round trips: median {:.2} ms of {}; passes: {}",
            self.sent,
            self.received,
            self.first_difference,
            self.end_passed_on,
            self.bulk_ms,
            self.median_ms().unwrap_or(f64::NAN),
            self.round_trips_ms.len(),
            self.passes()
        )
    }
}

/// Every byte value, `rounds` times, each round in a different order (a fixed walk), so both every value and every
/// pair across a boundary are seen.
pub fn pattern(rounds: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 * rounds);
    for r in 0..rounds {
        let step = [1usize, 3, 5, 7, 11, 13, 17, 19][r % 8];
        out.extend((0..256).map(|i| ((i * step + r) % 256) as u8));
    }
    out
}

/// Runs the check over `writer` (the other side's input) and `reader` (its output). The writer is dropped at the
/// end, so its end of input is what must come back as the end of the output.
pub fn check<R, W>(reader: R, mut writer: W, rounds: usize, pings: usize) -> std::io::Result<Report>
where
    R: Read + Send + 'static,
    W: Write,
{
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let reader_thread = thread::spawn(move || {
        let mut reader = reader;
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut report = Report::default();
    let mut got: Vec<u8> = Vec::new();
    let take = |want: usize, got: &mut Vec<u8>, until: Instant| -> bool {
        while got.len() < want {
            match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(chunk) => got.extend(chunk),
                Err(_) => return false,
            }
        }
        true
    };
    // one-byte round trips first
    for i in 0..pings {
        let b = [b'a' + (i % 26) as u8];
        let t = Instant::now();
        writer.write_all(&b)?;
        writer.flush()?;
        let want = got.len() + 1;
        if !take(want, &mut got, Instant::now() + Duration::from_secs(5)) {
            break;
        }
        report
            .round_trips_ms
            .push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let pings_back = got.clone();
    got.clear();
    // then every byte value
    let data = pattern(rounds);
    let t = Instant::now();
    for part in data.chunks(4096) {
        writer.write_all(part)?;
    }
    writer.flush()?;
    take(
        data.len(),
        &mut got,
        Instant::now() + Duration::from_secs(20),
    );
    report.bulk_ms = t.elapsed().as_secs_f64() * 1000.0;
    report.sent = data.len() + pings_back.len();
    report.received = got.len() + pings_back.len();
    report.first_difference = data
        .iter()
        .zip(got.iter())
        .position(|(a, b)| a != b)
        .or((got.len() != data.len()).then_some(got.len().min(data.len())));
    // the end of input
    drop(writer);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(extra) => {
                report.received += extra.len();
                if report.first_difference.is_none() {
                    report.first_difference = Some(data.len());
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                report.end_passed_on = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
        }
    }
    if report.end_passed_on {
        let _ = reader_thread.join();
    }
    Ok(report)
}

/// Starts `wsl.exe -d DISTRO --exec /bin/cat` (by its full path, with no window: `CREATE_NO_WINDOW`) with pipes, runs
/// [`check`], and waits up to 10 s for it to end by itself. Only for C1, with your yes.
#[cfg(windows)]
pub fn run_wsl(distro: &str) -> std::io::Result<(Report, String)> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    use xiu_pty::resolve::{Profile, program};

    let wsl = program(Profile::Wsl, &xiu_pty::windows::SystemProbe)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::NotFound, e.to_string()))?;
    let mut child = Command::new(&wsl)
        .args(["-d", distro, "--exec", "/bin/cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let mut stderr = child.stderr.take().expect("piped");
    let drain = thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buf = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            if kept.len() < 4096 {
                kept.extend_from_slice(&buf[..n.min(4096 - kept.len())]);
            }
        }
        kept
    });
    let stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let report = check(stdout, stdin, 64, 20);
    let until = Instant::now() + Duration::from_secs(10);
    let mut how = String::new();
    loop {
        if let Some(status) = child.try_wait()? {
            how = format!("wsl.exe ended by itself: {status}");
            break;
        }
        if Instant::now() > until {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if how.is_empty() {
        // not a clean end: said, and only then forced
        child.kill()?;
        let status = child.wait()?;
        how = format!("wsl.exe did not end in 10 s after its input closed; FORCED: {status}");
    }
    let err = drain.join().unwrap_or_default();
    if !err.is_empty() {
        how.push_str(&format!("; its standard error said {} bytes", err.len()));
    }
    Ok((report?, how))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_holds_every_byte_value_each_round() {
        let p = pattern(3);
        assert_eq!(p.len(), 768);
        for round in p.chunks(256) {
            let mut seen = [false; 256];
            for &b in round {
                seen[b as usize] = true;
            }
            assert!(seen.iter().all(|&s| s));
        }
        assert_ne!(p[..256], p[256..512]);
    }

    /// An in-process `cat`: what goes in comes out, and its end too.
    fn echo() -> (
        std::io::PipeReader,
        std::io::PipeWriter,
        thread::JoinHandle<()>,
    ) {
        let (mut in_r, in_w) = std::io::pipe().unwrap();
        let (out_r, mut out_w) = std::io::pipe().unwrap();
        let t = thread::spawn(move || {
            let _ = std::io::copy(&mut in_r, &mut out_w);
        });
        (out_r, in_w, t)
    }

    #[test]
    fn a_clean_echo_passes() {
        let (r, w, t) = echo();
        let report = check(r, w, 16, 5).unwrap();
        assert_eq!(report.sent, 16 * 256 + 5);
        assert_eq!(report.received, report.sent);
        assert_eq!(report.first_difference, None);
        assert!(report.end_passed_on);
        assert!(report.passes(), "{}", report.lines());
        t.join().unwrap();
    }

    #[test]
    fn a_changed_byte_and_a_kept_end_are_found() {
        // a relay that turns CR into LF, as a text-mode pipe would, and never closes its output
        let (mut in_r, in_w) = std::io::pipe().unwrap();
        let (out_r, mut out_w) = std::io::pipe().unwrap();
        let (hold_tx, hold_rx) = mpsc::channel::<()>();
        let t = thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = in_r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let changed: Vec<u8> = buf[..n]
                    .iter()
                    .map(|&b| if b == b'\r' { b'\n' } else { b })
                    .collect();
                if out_w.write_all(&changed).is_err() {
                    break;
                }
            }
            let _ = hold_rx.recv(); // keeps its output open
        });
        let report = check(out_r, in_w, 2, 3).unwrap();
        let cr = pattern(2).iter().position(|&b| b == b'\r').unwrap();
        assert_eq!(report.first_difference, Some(cr));
        assert!(!report.end_passed_on);
        assert!(!report.passes());
        drop(hold_tx);
        t.join().unwrap();
    }
}
