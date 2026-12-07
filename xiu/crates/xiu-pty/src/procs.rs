//! "What still runs" in a Linux tab (design §4.2, step 6): the processes of the shell's session, read from
//! `/proc/*/stat` (background jobs), and the pty's foreground process group (`tcgetpgrp`, a foreground job when it
//! is not the shell's). Names (`comm`) only, never arguments (§15). Reading `/proc` starts nothing.
//!
//! The parsing is pure, so it is tested with stand-in `stat` lines.

use crate::Proc;

/// What a `/proc/<pid>/stat` line says that a tab needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub pid: u32,
    /// `comm`: the executable's name, at most 15 bytes, as the kernel keeps it.
    pub comm: String,
    pub ppid: u32,
    pub pgrp: i32,
    pub session: i32,
    /// The terminal's foreground process group, as this process sees it.
    pub tpgid: i32,
}

/// Reads one `stat` line. `comm` sits in parentheses and may itself hold spaces and parentheses, so the fields after
/// it are read from the last `)`.
pub fn parse_stat(line: &str) -> Option<Stat> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close < open {
        return None;
    }
    let pid = line[..open].trim().parse().ok()?;
    let comm = line[open + 1..close].to_string();
    let mut rest = line[close + 1..].split_whitespace();
    let _state = rest.next()?;
    let ppid = rest.next()?.parse().ok()?;
    let pgrp = rest.next()?.parse().ok()?;
    let session = rest.next()?.parse().ok()?;
    let _tty = rest.next()?;
    let tpgid = rest.next()?.parse().ok()?;
    Some(Stat {
        pid,
        comm,
        ppid,
        pgrp,
        session,
        tpgid,
    })
}

/// The processes of the session `sid` (the shell's pid, since it called `setsid`), the shell first, then by pid.
pub fn session_procs(stats: &[Stat], sid: u32) -> Vec<Proc> {
    let mut out: Vec<&Stat> = stats.iter().filter(|s| s.session == sid as i32).collect();
    out.sort_by_key(|s| (s.pid != sid, s.pid));
    out.into_iter()
        .map(|s| Proc {
            pid: s.pid,
            name: s.comm.clone(),
        })
        .collect()
}

/// Whether a foreground job runs: the pty's foreground group is not the shell's.
pub fn foreground_job(tcpgrp: Option<i32>, shell_pid: u32) -> bool {
    tcpgrp.is_some_and(|g| g > 0 && g != shell_pid as i32)
}

/// The processes of the session `sid`, read from `/proc`; `None` when `/proc` cannot be read (unknown is never
/// idle: the tab is then asked about before it closes).
#[cfg(target_os = "linux")]
pub fn read_session(sid: u32) -> Option<Vec<Proc>> {
    let mut stats = Vec::new();
    for entry in std::fs::read_dir("/proc").ok()? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        // a process that ended since the listing is simply gone
        if let Ok(line) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            && let Some(s) = parse_stat(&line)
        {
            stats.push(s);
        }
    }
    if stats.is_empty() {
        return None;
    }
    Some(session_procs(&stats, sid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_line_is_read_from_its_last_parenthesis() {
        let s = parse_stat("4242 (bash) S 4200 4242 4242 34816 4300 4194304 0 0").unwrap();
        assert_eq!(
            s,
            Stat {
                pid: 4242,
                comm: "bash".into(),
                ppid: 4200,
                pgrp: 4242,
                session: 4242,
                tpgid: 4300,
            }
        );
        // a name with spaces and parentheses of its own
        let s = parse_stat("7 (my (odd) prog) R 1 7 7 0 -1 0").unwrap();
        assert_eq!((s.comm.as_str(), s.tpgid), ("my (odd) prog", -1));
        assert_eq!(parse_stat("garbage"), None);
        assert_eq!(parse_stat("1 (x) S"), None);
        assert_eq!(parse_stat("x (y) S 1 2 3 4 5"), None);
    }

    fn st(pid: u32, comm: &str, pgrp: i32, session: i32) -> Stat {
        Stat {
            pid,
            comm: comm.into(),
            ppid: 1,
            pgrp,
            session,
            tpgid: -1,
        }
    }

    #[test]
    fn the_sessions_processes_are_the_shell_and_its_jobs_by_name() {
        let stats = [
            st(30, "sleep", 30, 10),
            st(10, "bash", 10, 10),
            st(20, "vim", 20, 10),
            st(99, "other", 99, 99),
        ];
        let procs = session_procs(&stats, 10);
        let names: Vec<&str> = procs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["bash", "vim", "sleep"]);
        // what runs besides the idle shell, as the Windows half says it
        assert_eq!(
            crate::running::besides_shell(Some(&procs), 10),
            Some(vec!["vim".to_string(), "sleep".to_string()])
        );
        assert_eq!(
            crate::running::besides_shell(Some(&session_procs(&stats[1..2], 10)), 10),
            Some(vec![])
        );
    }

    #[test]
    fn a_foreground_job_is_a_group_other_than_the_shells() {
        assert!(!foreground_job(Some(10), 10));
        assert!(foreground_job(Some(20), 10));
        assert!(!foreground_job(None, 10));
        assert!(!foreground_job(Some(-1), 10));
    }
}
