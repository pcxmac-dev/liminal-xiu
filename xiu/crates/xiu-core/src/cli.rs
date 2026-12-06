//! The executable's command line: with no argument it opens the window; `--version` and
//! `--help` print and end; `--snapshot` draws the shell off-screen into a PNG, for checks on a
//! computer whose screen cannot be looked at (locked, or none).

use std::path::PathBuf;

use crate::controls::Button;

/// The snapshot's size when `--size` is not given.
pub const SNAPSHOT_SIZE: (u32, u32) = (960, 540);
/// The largest side a snapshot may have.
pub const SNAPSHOT_MAX_SIDE: u32 = 8192;
/// The animation's time a snapshot draws when `--time` is not given, in seconds.
pub const SNAPSHOT_TIME: f64 = 2.0;
/// The latest `--time` taken, in seconds (a day).
pub const SNAPSHOT_MAX_TIME: f64 = 86_400.0;

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Open the window (no argument, or `--no-animation`).
    Window {
        animation: bool,
    },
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
    /// Whether the animation is drawn behind the text (`--no-animation`: not).
    pub animation: bool,
    /// Whether the shell's text is shown (`--overlay`: as after a click on the circle) before
    /// anything is typed; else it is hidden, as Xiu starts, and nothing typed reaches the shell.
    pub overlay: bool,
    /// The animation's time drawn, in seconds (`--time`): the same picture each time.
    pub time: f64,
    /// `--bench SECONDS`: after the picture, frames drawn for this long at 60 a second, and
    /// what they cost printed.
    pub bench: Option<f64>,
    /// The green triangle and the window's controls (0.22.7): hidden, as Xiu starts, unless
    /// `--controls` shows them; the square and the X grey unless `--square` or `--cross` lights
    /// them (2026-12-06).
    pub controls: SnapshotControls,
}

/// The controls in a snapshot (0.22.7): shown (`--controls`, as after a click on the green
/// triangle), the pointer over one (`--hover NAME`) or pressed on one (`--press NAME`), the window
/// maximised (`--maximised`: the restore glyph), and drawn as in a browser (`--as-browser`:
/// minimise and close disabled); and the square and the X lit (`--square`, `--cross`, as after a
/// click on each: they have no job yet, 2026-12-06).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotControls {
    pub shown: bool,
    pub hover: Option<Button>,
    pub pressed: Option<Button>,
    pub maximised: bool,
    pub browser: bool,
    /// The square drawn lit (blue).
    pub square: bool,
    /// The X drawn lit (yellow).
    pub cross: bool,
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
  liminal-xiu --no-animation open it without the scheme moving behind the text
  liminal-xiu --version      print the version and end
  liminal-xiu --help         print this and end
  liminal-xiu --snapshot FILE.png [--size WxH] [--scale S] [--time T] [--no-animation]
                            [--overlay] [--type TEXT]...
                            [--controls [--hover B] [--press B] [--maximised] [--as-browser]]
                            [--square] [--cross]
                             draw the shell off-screen, without a window, with the same renderer,
                             and write it to FILE.png ({w}x{h} at scale 1 unless said): as Xiu
                             starts, its text hidden (the grey circle), unless --overlay shows it
                             (the red circle); each --type is then typed at the prompt and Enter
                             pressed after it (nothing reaches a hidden shell); the animation
                             behind the text as it is T seconds in ({t} unless said);
                             --controls shows the window's controls (the green triangle), --hover
                             or --press B (minimise, maximise or close) draws one under the pointer
                             or pressed, --maximised the restore glyph, --as-browser minimise and
                             close disabled as in a browser; --square and --cross draw the blue
                             square and the yellow X lit
  ... --bench SECONDS        then draw frames off-screen for SECONDS at 60 a second, as the window
                             does while the animation runs (the shell's view asked each frame, a
                             character typed six times a second: drawn with --overlay), and print
                             what they cost

The shell's commands: help, clear, echo, backend, version, whoami, scheme, mystify, overlay, exit.
Four symbols sit in the upper-left corner, left to right: a circle, a triangle, a square and an X.
The red circle hides the shell's text and the grey one shows it (click or tap it, or press
Ctrl+Shift+`). Xiu starts with it hidden; while it is hidden, nothing typed reaches the shell. The
triangle shows the window's controls (minimise, maximise, close) in the top-right corner when green
and hides them when grey; Xiu starts with them hidden. The square (blue) and the X (yellow) have no
job yet: a click or a tap lights them or greys them, nothing else. The window is moved by its top
strip and resized from its edges.

Environment:
  LIMINAL_XIU_BACKEND=vulkan|gl   try that renderer only (Vulkan first, then OpenGL, unless said)
  LIMINAL_XIU_STATE=<folder>      keep the window's place in <folder>/window.toml
  RUST_LOG=debug                  log every input event to standard error
",
        w = SNAPSHOT_SIZE.0,
        h = SNAPSHOT_SIZE.1,
        t = SNAPSHOT_TIME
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
        return Ok(Command::Window { animation: true });
    };
    match first.as_str() {
        "--no-animation" if args.len() == 1 => Ok(Command::Window { animation: false }),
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
    let mut animation = true;
    let mut overlay = false;
    let mut time = SNAPSHOT_TIME;
    let mut bench = None;
    let mut controls = SnapshotControls::default();
    let mut needs_controls = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        // the flags that take no value
        let mut alone = true;
        match flag {
            "--no-animation" => animation = false,
            "--overlay" => overlay = true,
            "--controls" => controls.shown = true,
            "--maximised" | "--maximized" => controls.maximised = true,
            "--as-browser" => controls.browser = true,
            "--square" => controls.square = true,
            "--cross" => controls.cross = true,
            _ => alone = false,
        }
        if alone {
            if matches!(flag, "--maximised" | "--maximized" | "--as-browser") {
                needs_controls.get_or_insert(flag);
            }
            i += 1;
            continue;
        }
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
            "--time" => time = parse_time(&value()?)?,
            "--bench" => bench = Some(parse_bench(&value()?)?),
            "--hover" | "--press" => {
                let text = value()?;
                let b = Button::parse(&text)
                    .ok_or_else(|| format!("{flag} {text:?} is not minimise, maximise or close"))?;
                if flag == "--hover" {
                    controls.hover = Some(b);
                } else {
                    controls.pressed = Some(b);
                }
                needs_controls.get_or_insert(flag);
            }
            other => return Err(format!("unknown argument {other:?} (--help lists them)")),
        }
        i += 2;
    }
    let path = path.ok_or(
        "--size, --scale, --time, --bench, --overlay, --type, --controls, --square and --cross go \
         with --snapshot FILE.png",
    )?;
    if let Some(flag) = needs_controls
        && !controls.shown
    {
        return Err(format!("{flag} goes with --controls"));
    }
    if path.as_os_str().is_empty() {
        return Err("--snapshot needs a file name".into());
    }
    Ok(Snapshot {
        path,
        size,
        scale,
        typed,
        animation,
        overlay,
        time,
        bench,
        controls,
    })
}

fn parse_bench(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && (0.1..=600.0).contains(s))
        .ok_or_else(|| format!("--bench {text:?} is not a number of seconds from 0.1 to 600"))
}

fn parse_time(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|t| t.is_finite() && (0.0..=SNAPSHOT_MAX_TIME).contains(t))
        .ok_or_else(|| {
            format!("--time {text:?} is not a number of seconds from 0 to {SNAPSHOT_MAX_TIME}")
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
        assert_eq!(
            parse(Vec::<String>::new()),
            Ok(Command::Window { animation: true })
        );
        assert_eq!(
            parse(["--no-animation"]),
            Ok(Command::Window { animation: false })
        );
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
        assert!(help.contains("--no-animation") && help.contains("--time T"));
        assert!(help.contains("mystify") && help.contains("scheme"));
        assert!(help.contains("[--overlay]") && help.contains("Xiu starts with it hidden"));
        assert!(help.contains("[--controls [--hover B]") && help.contains("green"));
        // the four symbols, left to right (2026-12-06), and no dot left
        assert!(help.contains("a circle, a triangle, a square and an X"));
        assert!(help.contains("[--square] [--cross]") && help.contains("no\njob yet"));
        assert!(!help.contains(" dot"), "the dots are symbols now");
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
                animation: true,
                overlay: false,
                time: SNAPSHOT_TIME,
                bench: None,
                controls: SnapshotControls::default(),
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
                animation: true,
                overlay: false,
                time: SNAPSHOT_TIME,
                bench: None,
                controls: SnapshotControls::default(),
            }))
        );
        let c = parse(["--no-animation", "--snapshot", "b.png", "--time", "7.25"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert_eq!((s.animation, s.time), (false, 7.25));
        let Ok(Command::Snapshot(s)) = parse(["--snapshot", "c.png", "--time", "0"]) else {
            panic!()
        };
        assert_eq!((s.animation, s.time), (true, 0.0));
        let Ok(Command::Snapshot(s)) = parse(["--snapshot", "d.png", "--bench", "10"]) else {
            panic!()
        };
        assert_eq!(s.bench, Some(10.0));
        // hidden as Xiu starts, unless --overlay shows the text
        let Ok(Command::Snapshot(s)) = parse(["--snapshot", "e.png", "--overlay", "--type", "ls"])
        else {
            panic!()
        };
        assert!(s.overlay && s.animation);
        assert_eq!(s.typed, ["ls"]);
        assert!(
            parse(["--overlay"]).is_err(),
            "--overlay goes with --snapshot"
        );
        for bad in ["0", "-1", "601", "x", "NaN"] {
            assert!(
                parse(["--snapshot", "a.png", "--bench", bad]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_snapshot_draws_the_controls_shown_hovered_pressed_maximised_or_as_in_a_browser() {
        let Ok(Command::Snapshot(s)) = parse(["--snapshot", "a.png"]) else {
            panic!()
        };
        assert_eq!(s.controls, SnapshotControls::default());
        assert!(!s.controls.shown, "hidden, as Xiu starts");
        let c = parse([
            "--snapshot",
            "a.png",
            "--controls",
            "--hover",
            "close",
            "--maximised",
        ]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert_eq!(
            s.controls,
            SnapshotControls {
                shown: true,
                hover: Some(Button::Close),
                pressed: None,
                maximised: true,
                browser: false,
                square: false,
                cross: false,
            }
        );
        let c = parse([
            "--controls",
            "--press",
            "Maximize",
            "--as-browser",
            "--snapshot",
            "b.png",
        ]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert_eq!(s.controls.pressed, Some(Button::Maximise));
        assert!(s.controls.browser && s.controls.shown && !s.controls.maximised);
        // each of the four needs the controls shown
        for flag in [
            &["--hover", "minimise"][..],
            &["--press", "close"],
            &["--maximised"],
            &["--as-browser"],
        ] {
            let mut args = vec!["--snapshot", "a.png"];
            args.extend_from_slice(flag);
            assert!(
                parse(args).unwrap_err().contains("goes with --controls"),
                "{flag:?}"
            );
        }
        assert!(
            parse(["--snapshot", "a.png", "--controls", "--hover", "restore"])
                .unwrap_err()
                .contains("not minimise, maximise or close")
        );
        assert!(parse(["--snapshot", "a.png", "--controls", "--hover"]).is_err());
        assert!(parse(["--controls"]).unwrap_err().contains("--snapshot"));
    }

    #[test]
    fn a_snapshot_draws_the_square_and_the_x_lit_without_the_controls() {
        let Ok(Command::Snapshot(s)) = parse(["--snapshot", "a.png"]) else {
            panic!()
        };
        assert!(
            !s.controls.square && !s.controls.cross,
            "grey, as Xiu starts"
        );
        let c = parse(["--snapshot", "a.png", "--square"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert!(s.controls.square && !s.controls.cross && !s.controls.shown);
        let c = parse(["--cross", "--snapshot", "a.png", "--square", "--controls"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert!(s.controls.square && s.controls.cross && s.controls.shown);
        assert!(
            parse(["--square"])
                .unwrap_err()
                .contains("--square and --cross go")
        );
        assert!(parse(["--snapshot", "a.png", "--square", "x"]).is_err());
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
        for bad in ["-1", "NaN", "inf", "x", "86401"] {
            assert!(
                parse(["--snapshot", "a.png", "--time", bad]).is_err(),
                "{bad}"
            );
        }
        assert!(parse(["--snapshot", "a.png", "--time"]).is_err());
        assert!(parse(["--no-animation", "--version"]).is_err());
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
