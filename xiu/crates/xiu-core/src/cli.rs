//! The executable's command line: with no argument it opens the window; `--version` and
//! `--help` print and end; `--snapshot` draws the shell off-screen into a PNG, for checks on a
//! computer whose screen cannot be looked at (locked, or none).

use std::path::PathBuf;

/// The snapshot's size when `--size` is not given.
pub const SNAPSHOT_SIZE: (u32, u32) = (960, 540);
/// The largest side a snapshot may have.
pub const SNAPSHOT_MAX_SIDE: u32 = 8192;

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Open the window (no argument).
    Window,
    Version,
    Help,
    Snapshot(Snapshot),
}

/// A snapshot: the shell drawn off-screen, each line of `typed` typed and Enter pressed after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub size: (u32, u32),
    pub scale: f64,
    pub typed: Vec<String>,
}

/// The line `--version` prints.
pub fn version_line(version: &str) -> String {
    format!("liminal-xiu {version}")
}

/// What `--help` prints.
pub fn help_text(version: &str) -> String {
    format!(
        "liminal-xiu {version}: Liminal 修, a text shell in a window of its own

Usage:
  liminal-xiu                open the window
  liminal-xiu --version      print the version and end
  liminal-xiu --help         print this and end
  liminal-xiu --snapshot FILE.png [--size WxH] [--scale S] [--type TEXT]...
                             draw the shell off-screen, without a window, with the same renderer,
                             and write it to FILE.png ({w}x{h} at scale 1 unless said); each --type
                             is typed at the prompt and Enter pressed after it

The shell's commands: help, clear, echo, backend, version, whoami, exit.

Environment:
  LIMINAL_XIU_BACKEND=vulkan|gl   try that renderer only (Vulkan first, then OpenGL, unless said)
  LIMINAL_XIU_STATE=<folder>      keep the window's place in <folder>/window.toml
  RUST_LOG=debug                  log every input event to standard error
",
        w = SNAPSHOT_SIZE.0,
        h = SNAPSHOT_SIZE.1
    )
}

/// Reads the arguments (without the program's name).
pub fn parse<I, S>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args: Vec<String> = args.into_iter().map(Into::into).collect();
    let Some(first) = args.first() else {
        return Ok(Command::Window);
    };
    match first.as_str() {
        "--version" | "-V" if args.len() == 1 => Ok(Command::Version),
        "--help" | "-h" if args.len() == 1 => Ok(Command::Help),
        "--version" | "-V" | "--help" | "-h" => Err(format!("{first} takes no other argument")),
        _ => parse_snapshot(&args).map(Command::Snapshot),
    }
}

fn parse_snapshot(args: &[String]) -> Result<Snapshot, String> {
    let mut path = None;
    let mut size = SNAPSHOT_SIZE;
    let mut scale = 1.0;
    let mut typed = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let value = || {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--snapshot" => path = Some(PathBuf::from(value()?)),
            "--size" => size = parse_size(&value()?)?,
            "--scale" => scale = parse_scale(&value()?)?,
            "--type" => typed.push(value()?),
            other => return Err(format!("unknown argument {other:?} (--help lists them)")),
        }
        i += 2;
    }
    let path = path.ok_or("--size, --scale and --type go with --snapshot FILE.png")?;
    if path.as_os_str().is_empty() {
        return Err("--snapshot needs a file name".into());
    }
    Ok(Snapshot {
        path,
        size,
        scale,
        typed,
    })
}

/// "WxH", each side 1 to [`SNAPSHOT_MAX_SIDE`].
pub fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let bad =
        || format!("--size {text:?} is not WxH (two whole numbers, 1 to {SNAPSHOT_MAX_SIDE})");
    let (w, h) = text.trim().split_once(['x', 'X']).ok_or_else(bad)?;
    let side = |s: &str| {
        s.trim()
            .parse::<u32>()
            .ok()
            .filter(|v| (1..=SNAPSHOT_MAX_SIDE).contains(v))
    };
    match (side(w), side(h)) {
        (Some(w), Some(h)) => Ok((w, h)),
        _ => Err(bad()),
    }
}

fn parse_scale(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && (0.5..=4.0).contains(s))
        .ok_or_else(|| format!("--scale {text:?} is not a number from 0.5 to 4"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_argument_opens_the_window() {
        assert_eq!(parse(Vec::<String>::new()), Ok(Command::Window));
    }

    #[test]
    fn version_and_help_stand_alone() {
        assert_eq!(parse(["--version"]), Ok(Command::Version));
        assert_eq!(parse(["-V"]), Ok(Command::Version));
        assert_eq!(parse(["--help"]), Ok(Command::Help));
        assert_eq!(parse(["-h"]), Ok(Command::Help));
        assert!(parse(["--version", "x"]).is_err());
        assert_eq!(version_line("0.22.0"), "liminal-xiu 0.22.0");
        let help = help_text("0.22.0");
        assert!(help.starts_with("liminal-xiu 0.22.0"));
        assert!(help.contains("--snapshot FILE.png [--size WxH]"));
    }

    #[test]
    fn a_snapshot_takes_its_file_size_scale_and_typed_lines() {
        let c = parse([
            "--snapshot",
            "out.png",
            "--size",
            "1280x720",
            "--type",
            "echo 修 mixed",
            "--scale",
            "1.5",
            "--type",
            "whoami",
        ]);
        assert_eq!(
            c,
            Ok(Command::Snapshot(Snapshot {
                path: "out.png".into(),
                size: (1280, 720),
                scale: 1.5,
                typed: vec!["echo 修 mixed".into(), "whoami".into()],
            }))
        );
        let c = parse(["--snapshot", "a b.png"]);
        assert_eq!(
            c,
            Ok(Command::Snapshot(Snapshot {
                path: "a b.png".into(),
                size: SNAPSHOT_SIZE,
                scale: 1.0,
                typed: vec![],
            }))
        );
    }

    #[test]
    fn wrong_arguments_are_refused_in_words() {
        assert!(parse(["--snapshot"]).unwrap_err().contains("needs a value"));
        assert!(
            parse(["--size", "10x10"])
                .unwrap_err()
                .contains("go with --snapshot")
        );
        assert!(
            parse(["--snapshot", "a.png", "--bogus", "1"])
                .unwrap_err()
                .contains("--bogus")
        );
        assert!(parse(["--snapshot", ""]).is_err());
        assert!(parse(["--snapshot", "a.png", "--scale", "9"]).is_err());
        assert!(parse(["--snapshot", "a.png", "--scale", "NaN"]).is_err());
    }

    #[test]
    fn a_size_is_two_whole_numbers_within_the_limit() {
        assert_eq!(parse_size("640x480"), Ok((640, 480)));
        assert_eq!(parse_size(" 640 X 480 "), Ok((640, 480)));
        for bad in ["640", "0x10", "10x0", "x", "-1x5", "8193x10", "1.5x2", ""] {
            assert!(parse_size(bad).is_err(), "{bad}");
        }
    }
}
