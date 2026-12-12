//! The executable's command line: with no argument it opens the window; `--version` and
//! `--help` print and end; `--snapshot` draws the shell off-screen into a PNG, for checks on a
//! computer whose screen cannot be looked at (locked, or none).

use std::path::PathBuf;

use crate::controls::Symbol;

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
    /// Open the window, optionally showing a local page.
    Window {
        animation: bool,
        page: Option<PathBuf>,
    },
    Version,
    Help,
    Snapshot(Snapshot),
}

/// A snapshot: the shell drawn off-screen, each line of `typed` typed and Enter pressed after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub page: Option<PathBuf>,
    /// The requested page scroll in CSS pixels. The renderer clamps it after layout.
    pub scroll: f32,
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
    /// The window's controls, the triangle, the square and the X (2026-12-07): coloured, as
    /// natively, unless `--as-browser` draws them as in a browser.
    pub controls: SnapshotControls,
}

/// The controls in a snapshot (2026-12-07: the triangle, the square and the X): drawn as natively
/// (all three coloured), or as in a browser (`--as-browser`: the triangle and the X hollow), where
/// the page may not go full screen too (`--no-full-screen`, with `--as-browser`: the square hollow
/// as well). 0.23.3: `--maximised` draws the window maximised (in a browser: full screen), the
/// square as its restore mark, and `--hover SYMBOL` the mouse over a symbol (brighter where a
/// press there would act). Until 2026-12-07 these were Windows 11's caption buttons
/// (`--controls`, `--hover BUTTON`, `--press`, `--maximised`) and the square and the X lit by a
/// click (`--square`, `--cross`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotControls {
    /// Drawn as in a browser.
    pub browser: bool,
    /// The page may not go full screen (in a browser only): the square hollow.
    pub no_full_screen: bool,
    /// The window maximised (in a browser: full screen): the square's restore mark.
    pub maximised: bool,
    /// The mouse over this symbol's centre.
    pub hover: Option<Symbol>,
}

/// The symbol `--hover` names: circle, triangle, square or x (or cross, the X's own name).
fn parse_symbol(text: &str) -> Result<Symbol, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "circle" => Ok(Symbol::Circle),
        "triangle" => Ok(Symbol::Triangle),
        "square" => Ok(Symbol::Square),
        "x" | "cross" => Ok(Symbol::Cross),
        _ => Err(format!(
            "--hover {text:?} is not a symbol (circle, triangle, square or x)"
        )),
    }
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
  liminal-xiu [--no-animation] --page FILE.html
                             open a local HTML page below the four symbols. Showing the shell's
                             text hides the page. Hide the text again to return to the page.
  liminal-xiu --version      print the version and end
  liminal-xiu --help         print this and end
  liminal-xiu --snapshot FILE.png [--size WxH] [--scale S] [--time T] [--no-animation]
                            [--overlay] [--type TEXT]... [--as-browser [--no-full-screen]]
                            [--maximised] [--hover circle|triangle|square|x]
                            [--page FILE.html [--scroll Y]]
                             draw the shell off-screen, without a window, with the same renderer,
                             and write it to FILE.png ({w}x{h} at scale 1 unless said): as Xiu
                             starts, its text hidden (the grey circle), unless --overlay shows it
                             (the red circle); each --type is then typed at the prompt and Enter
                             pressed after it (nothing reaches a hidden shell); the animation
                             behind the text as it is T seconds in ({t} unless said);
                             --as-browser draws the triangle and the X hollow, as in a browser,
                             and --no-full-screen the square too, as where a page may not go full
                             screen; --maximised draws the window maximised (in a browser full
                             screen), the square as its restore mark; --hover the mouse over a
                             symbol. With --page, Y scrolls down in CSS pixels (default 0).
                             Pages use local files from the page's folder and run no scripts.
  ... --bench SECONDS        then draw frames off-screen for SECONDS at 60 a second, as the window
                             does while the animation runs (the shell's view asked each frame, a
                             character typed six times a second: drawn with --overlay), and print
                             what they cost

The shell's commands: help, clear, echo, backend, version, whoami, scheme, mystify, overlay, exit.
Four symbols sit in the upper-left corner, left to right: a circle, a triangle, a square and an X.
The red circle hides the shell's text and the grey one shows it (click or tap it, or press
Ctrl+Shift+`). Xiu starts with it hidden; while it is hidden, nothing typed reaches the shell. The
other three are the window's controls: the green triangle minimises the window, the blue square
maximises it or restores it (two offset squares while maximised), and the yellow X closes it; the
one under the mouse brightens. In a browser the square switches full screen on and off (hollow,
doing nothing, where the page may not go full screen), and the triangle and the X are hollow and do
nothing. A finger held on the triangle, the square or the X for half a second or longer is a long
press and does nothing. The window is moved by its top strip (a double click there maximises or
restores it) and resized from its edges.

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
    match args.first().map(String::as_str).unwrap_or("") {
        "--version" | "-V" if args.len() == 1 => Ok(Command::Version),
        "--help" | "-h" if args.len() == 1 => Ok(Command::Help),
        first @ ("--version" | "-V" | "--help" | "-h") => {
            Err(format!("{first} takes no other argument"))
        }
        _ => parse_display(&args),
    }
}

fn parse_display(args: &[String]) -> Result<Command, String> {
    let mut path = None;
    let mut page = None;
    let mut scroll = None;
    let mut snapshot_only = false;
    let mut size = SNAPSHOT_SIZE;
    let mut scale = 1.0;
    let mut typed = Vec::new();
    let mut animation = true;
    let mut overlay = false;
    let mut time = SNAPSHOT_TIME;
    let mut bench = None;
    let mut controls = SnapshotControls::default();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        snapshot_only |= !matches!(flag, "--page" | "--no-animation");
        // the flags that take no value
        let mut alone = true;
        match flag {
            "--no-animation" => animation = false,
            "--overlay" => overlay = true,
            "--as-browser" => controls.browser = true,
            "--no-full-screen" => controls.no_full_screen = true,
            "--maximised" => controls.maximised = true,
            _ => alone = false,
        }
        if alone {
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
            "--page" => {
                let file = value()?;
                if file.is_empty() || file.starts_with("--") {
                    return Err("--page needs a file name".into());
                }
                if page.replace(PathBuf::from(file)).is_some() {
                    return Err("--page may be given only once".into());
                }
            }
            "--scroll" => {
                let y = value()?;
                scroll = Some(
                    y.parse::<f32>()
                        .ok()
                        .filter(|y| y.is_finite() && *y >= 0.0)
                        .ok_or_else(|| {
                            format!(
                                "--scroll {y:?} needs a finite, nonnegative distance in CSS pixels"
                            )
                        })?,
                );
            }
            "--size" => size = parse_size(&value()?)?,
            "--scale" => scale = parse_scale(&value()?)?,
            "--type" => typed.push(value()?),
            "--time" => time = parse_time(&value()?)?,
            "--bench" => bench = Some(parse_bench(&value()?)?),
            "--hover" => controls.hover = Some(parse_symbol(&value()?)?),
            other => return Err(format!("unknown argument {other:?} (--help lists them)")),
        }
        i += 2;
    }
    if !snapshot_only {
        return Ok(Command::Window { animation, page });
    }
    if scroll.is_some() && page.is_none() {
        return Err("--scroll requires --page FILE.html and --snapshot FILE.png".into());
    }
    let path = path.ok_or(
        "--size, --scale, --time, --bench, --overlay, --type, --scroll, --as-browser, --no-full-screen, \
         --maximised and --hover go with --snapshot FILE.png",
    )?;
    if controls.no_full_screen && !controls.browser {
        return Err(
            "--no-full-screen goes with --as-browser (natively the square always acts)".into(),
        );
    }
    if controls.no_full_screen && controls.maximised {
        return Err(
            "--maximised does not go with --no-full-screen (that page has no full screen)".into(),
        );
    }
    if path.as_os_str().is_empty() {
        return Err("--snapshot needs a file name".into());
    }
    Ok(Command::Snapshot(Snapshot {
        path,
        page,
        scroll: scroll.unwrap_or(0.0),
        size,
        scale,
        typed,
        animation,
        overlay,
        time,
        bench,
        controls,
    }))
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
            Ok(Command::Window {
                animation: true,
                page: None
            })
        );
        assert_eq!(
            parse(["--no-animation"]),
            Ok(Command::Window {
                animation: false,
                page: None
            })
        );
    }

    #[test]
    fn window_and_snapshot_can_open_a_page() {
        for (flags, animation) in [
            (&["--page", "a b.html"][..], true),
            (&["--no-animation", "--page", "a b.html"], false),
            (&["--page", "a b.html", "--no-animation"], false),
        ] {
            assert_eq!(
                parse(flags.iter().copied()),
                Ok(Command::Window {
                    animation,
                    page: Some("a b.html".into()),
                })
            );
        }
        let Ok(Command::Snapshot(s)) = parse([
            "--scroll",
            "12.5",
            "--snapshot",
            "out.png",
            "--page",
            "a.html",
        ]) else {
            panic!("expected a page snapshot")
        };
        assert_eq!((s.page, s.scroll), (Some("a.html".into()), 12.5));
    }

    #[test]
    fn page_flags_reject_missing_duplicate_or_invalid_values() {
        for flags in [
            &["--page"][..],
            &["--page", ""],
            &["--page", "--no-animation"],
            &["--page", "a", "--page", "b"],
            &["--snapshot", "s", "--page", "a", "--page", "b"],
            &["--snapshot", "s", "--scroll", "0"],
            &["--scroll", "0", "--page", "a"],
            &["--snapshot", "s", "--page", "a", "--scroll", "-1"],
            &["--snapshot", "s", "--page", "a", "--scroll", "NaN"],
        ] {
            assert!(parse(flags.iter().copied()).is_err(), "{flags:?}");
        }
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
        // the four symbols, left to right (2026-12-06), and no dot left
        assert!(help.contains("a circle, a triangle, a square and an X"));
        assert!(!help.contains(" dot"), "the dots are symbols now");
        // the last three are the window's controls (2026-12-07), and no caption button is left
        assert!(help.contains("[--as-browser [--no-full-screen]]"));
        assert!(help.contains("[--maximised] [--hover circle|triangle|square|x]"));
        let flat = help.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains(
            "the green triangle minimises the window, the blue square maximises it or restores \
             it (two offset squares while maximised), and the yellow X closes it"
        ));
        assert!(flat.contains("the triangle and the X are hollow and do nothing"));
        // 0.23.3, picks 2 to 4: hollow where they cannot act, the restore mark, the hover
        assert!(flat.contains("the one under the mouse brightens."));
        assert!(!flat.contains(" grey and do nothing"));
        // the square grey where a page may not go full screen, and a long press (the review's m5
        // and M1, 2026-12-07)
        assert!(flat.contains("(hollow, doing nothing, where the page may not go full screen)"));
        assert!(flat.contains(
            "A finger held on the triangle, the square or the X for half a second or longer is a \
             long press and does nothing."
        ));
        for gone in ["--controls", "--press", "--square", "--cross"] {
            assert!(!help.contains(gone), "{gone}");
        }
        assert!(!flat.contains("no job yet") && !flat.contains("top-right"));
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
                page: None,
                scroll: 0.0,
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
                page: None,
                scroll: 0.0,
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
    fn a_snapshot_draws_the_controls_as_natively_or_as_in_a_browser() {
        let Ok(Command::Snapshot(s)) = parse(["--snapshot", "a.png"]) else {
            panic!()
        };
        assert_eq!(s.controls, SnapshotControls::default());
        assert!(
            !s.controls.browser && !s.controls.no_full_screen,
            "as natively"
        );
        let c = parse(["--as-browser", "--snapshot", "b.png"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert_eq!(
            s.controls,
            SnapshotControls {
                browser: true,
                ..SnapshotControls::default()
            }
        );
        let c = parse(["--snapshot", "c.png", "--no-full-screen", "--as-browser"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert!(s.controls.browser && s.controls.no_full_screen);
        // natively the square always acts
        assert!(
            parse(["--snapshot", "a.png", "--no-full-screen"])
                .unwrap_err()
                .contains("goes with --as-browser")
        );
        assert!(parse(["--as-browser"]).unwrap_err().contains("--snapshot"));
        assert!(parse(["--snapshot", "a.png", "--as-browser", "x"]).is_err());
    }

    #[test]
    fn the_caption_buttons_and_lit_symbols_flags_are_gone() {
        // the caption buttons went on 2026-12-07, and the square and the X are lit by what they
        // can do, not by a click
        for gone in [
            &["--controls"][..],
            &["--maximized"],
            &["--square"],
            &["--cross"],
            &["--press", "maximise"],
        ] {
            let mut args = vec!["--snapshot", "a.png"];
            args.extend_from_slice(gone);
            let err = parse(args).unwrap_err();
            assert!(err.contains("unknown argument"), "{gone:?}: {err}");
        }
        // --hover names a symbol now, not a caption button
        let err = parse(["--snapshot", "a.png", "--hover", "close"]).unwrap_err();
        assert!(err.contains("is not a symbol"), "{err}");
    }

    /// 0.23.3 (the user's picks 3 and 4): a snapshot draws the window maximised (in a browser:
    /// full screen) and the mouse over a symbol.
    #[test]
    fn a_snapshot_draws_the_window_maximised_and_the_mouse_over_a_symbol() {
        let c = parse(["--snapshot", "a.png", "--maximised", "--hover", "X"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert_eq!(
            s.controls,
            SnapshotControls {
                maximised: true,
                hover: Some(Symbol::Cross),
                ..SnapshotControls::default()
            }
        );
        for (name, sym) in [
            ("circle", Symbol::Circle),
            ("triangle", Symbol::Triangle),
            ("square", Symbol::Square),
            ("x", Symbol::Cross),
            ("cross", Symbol::Cross),
        ] {
            let c = parse(["--as-browser", "--hover", name, "--snapshot", "b.png"]);
            let Ok(Command::Snapshot(s)) = c else {
                panic!("{c:?}")
            };
            assert_eq!(s.controls.hover, Some(sym), "{name}");
            assert!(s.controls.browser && !s.controls.maximised);
        }
        let c = parse(["--as-browser", "--maximised", "--snapshot", "c.png"]);
        let Ok(Command::Snapshot(s)) = c else {
            panic!("{c:?}")
        };
        assert!(s.controls.browser && s.controls.maximised, "full screen");
        // a page that may not go full screen is never full screen
        let err = parse([
            "--snapshot",
            "d.png",
            "--as-browser",
            "--no-full-screen",
            "--maximised",
        ])
        .unwrap_err();
        assert!(
            err.contains("--maximised does not go with --no-full-screen"),
            "{err}"
        );
        assert!(
            parse(["--snapshot", "e.png", "--hover"])
                .unwrap_err()
                .contains("needs a value")
        );
        assert!(parse(["--maximised"]).unwrap_err().contains("--snapshot"));
        assert!(parse(["--hover", "x"]).unwrap_err().contains("--snapshot"));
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
