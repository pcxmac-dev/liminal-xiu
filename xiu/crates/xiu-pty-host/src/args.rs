//! `liminal-xiu-pty`'s command line. Its own mode takes no argument: the profile arrives in the client's hello,
//! never on the command line (design §4.4). Two hidden modes serve C1 (§16.2) and are not in `--help`.

use std::path::PathBuf;

/// What to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The stream over standard input and output (0.23.2).
    Stream,
    Version,
    Help,
    /// C1: run a script's sessions in ConPTY and record them.
    Record {
        script: PathBuf,
        out: PathBuf,
        /// `None`: Windows' own ConPTY; else Microsoft's `conpty.dll` by its full path.
        conpty: Option<PathBuf>,
    },
    /// C1: `wsl.exe -d DISTRO --exec /bin/cat` over pipes, every byte value sent and compared.
    PipeCheck {
        distro: String,
        out: Option<PathBuf>,
    },
}

/// Reads the arguments after the program's name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Mode, String> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(Mode::Stream);
    };
    let rest: Vec<String> = args.collect();
    match first.as_str() {
        "--version" | "-V" if rest.is_empty() => Ok(Mode::Version),
        "--help" | "-h" if rest.is_empty() => Ok(Mode::Help),
        "--record" => {
            let script = rest.first().ok_or("--record needs a script")?;
            let sub = parse_options(&rest[1..], &["--out", "--conpty"])?;
            let out = sub.get("--out").ok_or("--record needs --out FILE")?;
            let conpty = match sub.get("--conpty").map(String::as_str) {
                None | Some("inbox") => None,
                Some(path) => Some(PathBuf::from(path)),
            };
            Ok(Mode::Record {
                script: PathBuf::from(script),
                out: PathBuf::from(out),
                conpty,
            })
        }
        "--pipe-check" => {
            let sub = parse_options(&rest, &["--distro", "--out"])?;
            Ok(Mode::PipeCheck {
                distro: sub
                    .get("--distro")
                    .cloned()
                    .unwrap_or_else(|| "Ubuntu".into()),
                out: sub.get("--out").map(PathBuf::from),
            })
        }
        other => Err(format!("unknown argument: {other}")),
    }
}

fn parse_options(
    rest: &[String],
    names: &[&str],
) -> Result<std::collections::HashMap<String, String>, String> {
    let mut map = std::collections::HashMap::new();
    let mut i = 0;
    while i < rest.len() {
        let name = rest[i].as_str();
        if !names.contains(&name) {
            return Err(format!("unknown argument: {name}"));
        }
        let v = rest.get(i + 1).ok_or(format!("{name} needs a value"))?;
        map.insert(name.to_string(), v.clone());
        i += 2;
    }
    Ok(map)
}

/// `--help`'s text: the public mode only.
pub fn help(version: &str) -> String {
    format!(
        "liminal-xiu-pty {version}: Liminal Xiu's pty host.\n\
         It holds a tab's pseudo-terminal where the window cannot open one itself, and speaks Xiu's stream on its\n\
         standard input and output, which must be pipes; it takes no argument (the profile arrives in the client's\n\
         signed hello). Xiu supplies a separate private read pipe in the standard error slot.\n\
         \n  --version  its version\n  --help     this text\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Mode, String> {
        parse(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn no_argument_is_the_stream_and_the_profile_never_comes_on_the_command_line() {
        assert_eq!(p(&[]), Ok(Mode::Stream));
        assert!(p(&["powershell"]).is_err());
        assert!(p(&["--profile", "cmd"]).is_err());
    }

    #[test]
    fn the_hidden_modes_take_their_values() {
        assert_eq!(
            p(&["--record", "s.txt", "--out", "r.jsonl"]),
            Ok(Mode::Record {
                script: "s.txt".into(),
                out: "r.jsonl".into(),
                conpty: None
            })
        );
        assert_eq!(
            p(&[
                "--record",
                "s.txt",
                "--conpty",
                r"C:\x\conpty.dll",
                "--out",
                "r"
            ]),
            Ok(Mode::Record {
                script: "s.txt".into(),
                out: "r".into(),
                conpty: Some(r"C:\x\conpty.dll".into())
            })
        );
        assert!(p(&["--record", "s.txt"]).is_err());
        assert!(p(&["--record"]).is_err());
        assert_eq!(
            p(&["--pipe-check"]),
            Ok(Mode::PipeCheck {
                distro: "Ubuntu".into(),
                out: None
            })
        );
        assert!(p(&["--pipe-check", "--exec", "/bin/sh"]).is_err());
    }

    #[test]
    fn help_names_only_the_public_mode() {
        let h = help("0.23.0");
        assert!(h.contains("--version") && !h.contains("--record") && !h.contains("--pipe-check"));
    }
}
