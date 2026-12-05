//! How a child's end is said (design §4.6): exit codes on both systems, signals by name on Linux (0.23.2), and
//! NTSTATUS values by name on Windows ("0xC000013A: ended by Ctrl+C or the console's close").

/// How a child ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It exited with this code.
    Exit(i32),
    /// Windows ended it with this NTSTATUS (a code with its top bit set: an error or a warning).
    Status(u32),
    /// Its end could not be read.
    Unknown,
}

impl Ended {
    /// A Windows exit code as Windows means it: the error and warning NTSTATUS values (top bit set) apart from the
    /// codes a program exits with.
    pub fn from_windows(code: u32) -> Ended {
        if code & 0x8000_0000 != 0 {
            Ended::Status(code)
        } else {
            Ended::Exit(code as i32)
        }
    }

    /// The words for the tab's line: "exit 0", "0xC000013A: ended by Ctrl+C or the console's close".
    pub fn words(self) -> String {
        match self {
            Ended::Exit(code) => format!("exit {code}"),
            Ended::Status(code) => match status_name(code) {
                Some(name) => format!("0x{code:08X}: {name}"),
                None => format!("0x{code:08X}"),
            },
            Ended::Unknown => "its end could not be read".into(),
        }
    }

    /// The kind, for `term.exit`'s record: `exit` or `ntstatus`.
    pub fn kind(self) -> &'static str {
        match self {
            Ended::Exit(_) => "exit",
            Ended::Status(_) => "ntstatus",
            Ended::Unknown => "unknown",
        }
    }
}

/// The NTSTATUS values a tab meets, in words.
pub fn status_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0xC000_013A => "ended by Ctrl+C or the console's close",
        0xC000_0142 => {
            "it could not start: the console closed while it was starting (STATUS_DLL_INIT_FAILED)"
        }
        0xC000_0005 => "an access violation",
        0xC000_00FD => "a stack overflow",
        0xC000_0409 => "it ended itself at once (a fail-fast or a stack buffer overrun)",
        0xC000_001D => "an illegal instruction",
        0xC000_0135 => "a DLL it needs was not found",
        0xC000_0374 => "a heap corruption",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_and_ntstatus_values_are_told_apart_and_named() {
        assert_eq!(Ended::from_windows(0).words(), "exit 0");
        assert_eq!(Ended::from_windows(1).words(), "exit 1");
        assert_eq!(
            Ended::from_windows(0xC000_013A).words(),
            "0xC000013A: ended by Ctrl+C or the console's close"
        );
        assert!(
            Ended::from_windows(0xC000_0142)
                .words()
                .contains("closed while it was starting")
        );
        assert_eq!(Ended::from_windows(0xC0DE_0001).words(), "0xC0DE0001");
        assert_eq!(Ended::from_windows(0xC000_013A).kind(), "ntstatus");
        assert_eq!(Ended::from_windows(259).kind(), "exit");
    }
}
