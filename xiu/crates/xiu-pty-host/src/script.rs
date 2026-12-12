//! C1's scripts (design §16.2): what `--record` starts, types, resizes and closes, one command a line. A script
//! names a profile, never a program: the host resolves it to its full path itself (§4.4).
//!
//! ```text
//! # a comment
//! profile powershell        cmd | powershell | pwsh | wsl | ssh
//! arg -NoLogo               one argument, the rest of the line as it is
//! cwd probes                the start folder (relative to the script's folder)
//! size 120 30               the console's size
//! flags 0x1                 CreatePseudoConsole's flags (never 4 or 8)
//! cursor 12 1               the row and column the recorder answers a cursor request with
//! reply on                  the recorder answers DA1, DA2, DSR, CPR and the OSC colour queries as Xiu would
//! quiet-errors              children inherit SEM_FAILCRITICALERRORS (no error dialog)
//! start                     a session with the settings so far
//! send dir\r                bytes typed: \r \n \t \e \0 \\ \xNN \u{HEX}
//! quiet 400 8000            wait until 400 ms pass without output (at most 8000 ms)
//! expect 10000 K:ready       wait until the output holds this text (at most 10000 ms)
//! sleep 100
//! resize 80 30
//! mark resized narrower     a note in the recording
//! close                     the graceful close (rule 6's gate), then the child's end and the output's
//! close-at-once             C1 question 8: the close without the gate, as soon as the child is started
//! close-at-first-output 10000   the C1 addendum (review M6): the graceful close as soon as the reader's first
//!                           chunk is in (at most 10000 ms waited, the default)
//! end                       the session's end: closed, the child ended, every thread joined
//! ```

/// One command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Profile(String),
    Arg(String),
    Cwd(String),
    Size(u16, u16),
    Flags(u32),
    Cursor(u16, u16),
    Reply(bool),
    QuietErrors,
    Start,
    Send(Vec<u8>),
    Quiet { ms: u64, max_ms: u64 },
    Expect { max_ms: u64, text: String },
    Sleep(u64),
    Resize(u16, u16),
    Mark(String),
    Close,
    CloseAtOnce,
    CloseAtFirstOutput { max_ms: u64 },
    End,
}

/// The script's steps, or the first line that cannot be read.
pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (word, rest) = match trimmed.split_once(' ') {
            Some((w, r)) => (w, r),
            None => (trimmed, ""),
        };
        // The recorder logs this diagnostic. The source line can include simulated keystrokes.
        let fail = |why: &str| format!("line {}: {why}", i + 1);
        let nums = |n: usize| -> Result<Vec<u64>, String> {
            let v: Vec<u64> = rest
                .split_whitespace()
                .map(|s| s.parse::<u64>().map_err(|_| fail("a number is expected")))
                .collect::<Result<_, _>>()?;
            if v.len() != n {
                return Err(fail(&format!("{n} numbers are expected")));
            }
            Ok(v)
        };
        let cells = |v: Vec<u64>, what: &str| -> Result<(u16, u16), String> {
            match (u16::try_from(v[0]), u16::try_from(v[1])) {
                (Ok(a), Ok(b)) if a > 0 && b > 0 => Ok((a, b)),
                _ => Err(fail(&format!("{what} 1 to 65535"))),
            }
        };
        let step = match word {
            "profile" => Step::Profile(rest.trim().to_string()),
            "arg" => Step::Arg(rest.to_string()),
            "cwd" => Step::Cwd(rest.trim().to_string()),
            "size" => {
                let (c, r) = cells(nums(2)?, "a size is")?;
                Step::Size(c, r)
            }
            "resize" => {
                let (c, r) = cells(nums(2)?, "a size is")?;
                Step::Resize(c, r)
            }
            "cursor" => {
                let (r, c) = cells(nums(2)?, "a row and a column are")?;
                Step::Cursor(r, c)
            }
            "flags" => {
                let t = rest.trim();
                let v = match t.strip_prefix("0x") {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => t.parse::<u32>(),
                }
                .map_err(|_| fail("flags are a number"))?;
                Step::Flags(v)
            }
            "reply" => match rest.trim() {
                "on" => Step::Reply(true),
                "off" => Step::Reply(false),
                _ => return Err(fail("reply on or off")),
            },
            "quiet-errors" => Step::QuietErrors,
            "start" => Step::Start,
            "send" => Step::Send(unescape(rest).map_err(|e| fail(&e))?),
            "quiet" => {
                let v: Vec<u64> = rest
                    .split_whitespace()
                    .map(|s| s.parse::<u64>().map_err(|_| fail("a number is expected")))
                    .collect::<Result<_, _>>()?;
                match v.as_slice() {
                    [ms] => Step::Quiet {
                        ms: *ms,
                        max_ms: 10_000,
                    },
                    [ms, max] => Step::Quiet {
                        ms: *ms,
                        max_ms: *max,
                    },
                    _ => return Err(fail("quiet MS [MAX_MS]")),
                }
            }
            "sleep" => Step::Sleep(nums(1)?[0]),
            "expect" => {
                let (ms, text) = rest.split_once(' ').ok_or_else(|| fail("expect MS TEXT"))?;
                let max_ms = ms.parse::<u64>().map_err(|_| fail("expect MS TEXT"))?;
                Step::Expect {
                    max_ms,
                    text: text.to_string(),
                }
            }
            "mark" => Step::Mark(rest.to_string()),
            "close" => Step::Close,
            "close-at-once" => Step::CloseAtOnce,
            "close-at-first-output" => Step::CloseAtFirstOutput {
                max_ms: match rest.trim() {
                    "" => 10_000,
                    _ => nums(1)?[0],
                },
            },
            "end" => Step::End,
            _ => return Err(fail("unknown command")),
        };
        steps.push(step);
    }
    Ok(steps)
}

/// Bytes from a line's escapes: `\r \n \t \e \0 \\ \xNN \u{HEX}`; everything else as its UTF-8.
pub fn unescape(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('t') => out.push(b'\t'),
            Some('e') => out.push(0x1b),
            Some('0') => out.push(0),
            Some('\\') => out.push(b'\\'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                // exactly two hex digits: `\x7` at a line's end is a mistake, not 0x07
                let b = (hex.len() == 2 && hex.chars().all(|c| c.is_ascii_hexdigit()))
                    .then(|| u8::from_str_radix(&hex, 16).ok())
                    .flatten()
                    .ok_or("a hex escape needs two hex digits")?;
                out.push(b);
            }
            Some('u') => {
                if chars.next() != Some('{') {
                    return Err("\\u needs {HEX}".into());
                }
                let hex: String = chars.by_ref().take_while(|&c| c != '}').collect();
                let c = u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or("a Unicode escape needs a scalar value")?;
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Some(_) => return Err("unknown escape".into()),
            None => return Err("a line ends in \\".into()),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_reads_into_its_steps() {
        let text = "# c1\nprofile cmd\r\narg /d\narg /k prompt $G$S\nsize 120 30\nflags 0x3\n\
                    reply on\nstart\nsend dir\\r\nquiet 300\nquiet 300 2000\nexpect 500 > x\n\
                    resize 60 30\nclose\nend\n";
        assert_eq!(
            parse(text).unwrap(),
            [
                Step::Profile("cmd".into()),
                Step::Arg("/d".into()),
                Step::Arg("/k prompt $G$S".into()),
                Step::Size(120, 30),
                Step::Flags(3),
                Step::Reply(true),
                Step::Start,
                Step::Send(b"dir\r".to_vec()),
                Step::Quiet {
                    ms: 300,
                    max_ms: 10_000
                },
                Step::Quiet {
                    ms: 300,
                    max_ms: 2000
                },
                Step::Expect {
                    max_ms: 500,
                    text: "> x".into()
                },
                Step::Resize(60, 30),
                Step::Close,
                Step::End,
            ]
        );
    }

    #[test]
    fn bad_lines_are_named() {
        for bad in [
            "size 0 30",
            "size 80",
            "reply maybe",
            "launch x",
            "send \\q",
            "flags zz",
            "quiet",
            "expect x y",
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with("line 1:"), "{bad}: {e}");
        }
    }

    #[test]
    fn escapes_give_their_bytes() {
        assert_eq!(unescape(r"\e[c\r\n\t\0\\").unwrap(), b"\x1b[c\r\n\t\0\\");
        assert_eq!(unescape(r"\x7f\x08").unwrap(), [0x7f, 0x08]);
        assert_eq!(unescape(r"\u{6F22}é").unwrap(), "漢é".as_bytes());
        let no_braces = ["\\", "u", "6F22"].concat();
        assert!(
            unescape(r"\xZZ").is_err() && unescape("\\").is_err() && unescape(&no_braces).is_err()
        );
    }

    /// The C1 addendum (review M6): the close at the reader's first chunk, with its wait's bound or the default.
    #[test]
    fn close_at_first_output_reads_with_its_bound() {
        let steps =
            parse("close-at-first-output\nclose-at-first-output 2500\nclose-at-once\n").unwrap();
        assert_eq!(
            steps,
            [
                Step::CloseAtFirstOutput { max_ms: 10_000 },
                Step::CloseAtFirstOutput { max_ms: 2500 },
                Step::CloseAtOnce,
            ]
        );
        assert!(parse("close-at-first-output soon").is_err());
        assert!(parse("close-at-first-output 1 2").is_err());
    }

    /// n11: one hex digit at a line's end is refused, not read as a byte; a cursor's error names a row and column.
    #[test]
    fn a_short_hex_escape_is_refused_and_a_cursors_error_says_what_it_is() {
        assert!(unescape(r"ab\x7").is_err());
        assert!(unescape(r"\x+1").is_err());
        let e = parse("cursor 0 1").unwrap_err();
        assert!(e.contains("a row and a column are 1 to 65535"), "{e}");
        let e = parse("size 0 1").unwrap_err();
        assert!(e.contains("a size is 1 to 65535"), "{e}");
    }
}
