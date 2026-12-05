//! "What still runs in this tab" (design §4.1, step 8, and §14), decided from a process list without I/O: the
//! job's processes on Windows. Names only, never arguments (§4.2, §15).

/// A process of a tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    /// Its executable's file name (`vim.exe`), or empty when it could not be read.
    pub name: String,
}

/// What runs besides the shell: every process of the tab but the shell itself, by name (`?` when unreadable), in
/// the list's order. An idle shell's tab gives none, and closes at once (§14). When the tab's processes cannot be
/// told (`None`: no job, or it could not be read), neither can this: such a tab is asked about, like an opaque one.
pub fn besides_shell(procs: Option<&[Proc]>, shell_pid: u32) -> Option<Vec<String>> {
    Some(
        procs?
            .iter()
            .filter(|p| p.pid != shell_pid)
            .map(|p| {
                if p.name.is_empty() {
                    "?".to_string()
                } else {
                    p.name.clone()
                }
            })
            .collect(),
    )
}

/// The programs that carry a session somewhere else, so Xiu cannot see what runs there (§14: an opaque tab always
/// asks before it closes).
pub const OPAQUE: &[&str] = &[
    "ssh",
    "wsl",
    "docker",
    "kubectl",
    "mosh",
    "mosh-client",
    "podman",
    "lxc",
];

/// Whether a process named `name` (with or without `.exe`, in any case) is one of [`OPAQUE`].
pub fn is_opaque(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    OPAQUE.contains(&stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, name: &str) -> Proc {
        Proc {
            pid,
            name: name.into(),
        }
    }

    #[test]
    fn an_idle_shell_leaves_nothing_besides_it() {
        assert_eq!(
            besides_shell(Some(&[p(10, "powershell.exe")]), 10),
            Some(vec![])
        );
        assert_eq!(besides_shell(Some(&[]), 10), Some(vec![]));
    }

    /// m2: unknown is never idle, so a busy tab whose job could not be read is never closed without a question.
    #[test]
    fn a_tab_whose_processes_cannot_be_told_is_unknown_not_idle() {
        assert_eq!(besides_shell(None, 10), None);
    }

    #[test]
    fn other_programs_are_named_and_an_unreadable_one_is_a_question_mark() {
        let list = [p(10, "cmd.exe"), p(11, "vim.exe"), p(12, "")];
        assert_eq!(
            besides_shell(Some(&list), 10),
            Some(vec!["vim.exe".to_string(), "?".to_string()])
        );
    }

    #[test]
    fn remote_and_container_programs_are_opaque() {
        for name in ["ssh.exe", "SSH", "wsl.exe", "docker", "kubectl.exe", "mosh"] {
            assert!(is_opaque(name), "{name}");
        }
        for name in ["vim.exe", "sshd-helper", "cmd.exe", ""] {
            assert!(!is_opaque(name), "{name}");
        }
    }
}
