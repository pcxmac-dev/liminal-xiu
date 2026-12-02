//! Xiu's text shell, without a window: the banner, the prompt and the line typed at it, the
//! lines shown before (the scrollback), the built-in commands, and what the grid shows of all of
//! it ([`Shell::view`]). The window (or the browser's canvas) hands it keys and draws its view;
//! everything here is plain Rust, the same natively and in a browser, and tested without either.

use std::collections::VecDeque;

use crate::line::{History, LineEditor};
use crate::text::wrap;
use crate::title::APP_TITLE;

/// What the prompt shows before the line typed: Liminal's sign.
pub const PROMPT: &str = "λ ";

/// The most lines the scrollback keeps; the oldest goes first.
pub const SCROLLBACK_LINES: usize = 5000;

/// Where the shell runs, for what `whoami` and `exit` do there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// Its own window on this computer: `exit` closes it.
    Native,
    /// A page in a browser: `exit` closes the session, and the page stays.
    Browser,
}

/// What the shell says about itself and where it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellInfo {
    /// Xiu's version ("0.22.0").
    pub version: String,
    /// The renderer drawing it ("Vulkan", "OpenGL", "WebGPU", "WebGL").
    pub renderer: String,
    /// The graphics adapter the renderer runs on, when it says.
    pub adapter: String,
    /// The OS account it runs as natively; "browser" in a browser.
    pub account: String,
    pub platform: Platform,
}

/// The kind of a line, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// The first line: "Liminal 修 <version> · <renderer>".
    Banner,
    /// A line as it was entered at the prompt.
    Input,
    /// What a command printed.
    Output,
    /// What went wrong (an unknown command).
    Error,
}

/// One line of the scrollback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub kind: LineKind,
}

/// A key the shell acts on (the window maps its keyboard to these).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// Text typed (one character, or what an input method committed).
    Text(String),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Enter,
    Up,
    Down,
    PageUp,
    PageDown,
}

/// What follows a key or a scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Nothing changed.
    None,
    /// What is shown changed: draw again.
    Redraw,
    /// `exit` was entered in the native window: close it.
    Exit,
}

/// One row of the grid as shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewRow {
    pub text: String,
    pub kind: LineKind,
}

/// Where the cursor is drawn: its row and column on the grid, and how many columns it covers (2
/// on a wide character).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    pub width: usize,
}

/// A stretch of a row that is underlined: the text an input method is composing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Underline {
    pub row: usize,
    pub col: usize,
    pub width: usize,
}

/// What the grid shows: its rows from the top (no more than the grid has, fewer when there is
/// less to show), the cursor when it is in sight, and the stretches underlined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub rows: Vec<ViewRow>,
    pub cursor: Option<Cursor>,
    pub underlines: Vec<Underline>,
}

/// The shell.
#[derive(Clone, Debug)]
pub struct Shell {
    info: ShellInfo,
    lines: VecDeque<Line>,
    editor: LineEditor,
    history: History,
    /// The text an input method is composing at the cursor, not yet typed.
    preedit: String,
    /// How many rows the view is scrolled back from the bottom.
    scroll: usize,
    /// The grid's size, in columns and rows.
    grid: (usize, usize),
    /// Whether the session is closed (`exit` in a browser): no prompt, nothing typed.
    closed: bool,
    /// Whether the moving lines behind the text are drawn (`mystify`; on unless turned off).
    animation: bool,
}

impl Shell {
    /// A shell showing its banner and a prompt.
    pub fn new(info: ShellInfo) -> Self {
        let mut shell = Shell {
            lines: VecDeque::new(),
            editor: LineEditor::new(),
            history: History::new(),
            preedit: String::new(),
            scroll: 0,
            grid: (80, 24),
            closed: false,
            animation: true,
            info,
        };
        shell.push(banner(&shell.info), LineKind::Banner);
        shell
    }

    pub fn info(&self) -> &ShellInfo {
        &self.info
    }

    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter()
    }

    /// The line at the prompt and its cursor's byte offset.
    pub fn input(&self) -> (&str, usize) {
        (self.editor.text(), self.editor.cursor())
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether the animation behind the text runs ([`crate::mystify`]).
    pub fn animation(&self) -> bool {
        self.animation
    }

    /// Turns the animation on or off (`--no-animation`, `?animation=off`, the `mystify` command).
    pub fn set_animation(&mut self, on: bool) {
        self.animation = on;
    }

    pub fn scrolled(&self) -> usize {
        self.scroll
    }

    /// Tells the shell the grid's size (at least one column and one row).
    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.grid = (cols.max(1), rows.max(1));
        self.scroll = self.scroll.min(self.max_scroll());
    }

    pub fn grid(&self) -> (usize, usize) {
        self.grid
    }

    /// Acts on a key.
    pub fn key(&mut self, key: Key) -> Effect {
        match key {
            Key::PageUp => return self.scroll_by(self.page() as isize),
            Key::PageDown => return self.scroll_by(-(self.page() as isize)),
            _ if self.closed => return Effect::None,
            _ => {}
        }
        let changed = match key {
            Key::Text(text) => {
                let before = self.editor.text().len();
                self.editor.insert(&text);
                self.editor.text().len() != before
            }
            Key::Backspace => self.editor.backspace(),
            Key::Delete => self.editor.delete(),
            Key::Left => self.editor.left(),
            Key::Right => self.editor.right(),
            Key::Home => self.editor.home(),
            Key::End => self.editor.end(),
            Key::Up => match self.history.up(self.editor.text()) {
                Some(line) => {
                    let line = line.to_string();
                    self.editor.set(&line);
                    true
                }
                None => false,
            },
            Key::Down => match self.history.down() {
                Some(line) => {
                    let line = line.to_string();
                    self.editor.set(&line);
                    true
                }
                None => false,
            },
            Key::Enter => {
                self.scroll = 0;
                return self.enter();
            }
            Key::PageUp | Key::PageDown => unreachable!("handled above"),
        };
        if changed {
            // typing brings the prompt back in sight
            self.scroll = 0;
            Effect::Redraw
        } else {
            Effect::None
        }
    }

    /// Types text that came all at once (a paste, a browser's insertText, an input method's
    /// commit): each complete line is typed and entered, as if Enter followed it, and the last
    /// line, not ended, is left typed at the prompt. Line ends are `\n`, `\r\n` or `\r`. An
    /// `exit` among the lines ends it there (the native window closes; the rest is not typed).
    pub fn paste(&mut self, text: &str) -> Effect {
        let mut effect = Effect::None;
        let mut lines = split_lines(text).peekable();
        while let Some(line) = lines.next() {
            let ended = lines.peek().is_some();
            let typed = self.key(Key::Text(line.to_string()));
            if typed != Effect::None {
                effect = Effect::Redraw;
            }
            if ended {
                match self.key(Key::Enter) {
                    Effect::Exit => return Effect::Exit,
                    Effect::Redraw => effect = Effect::Redraw,
                    Effect::None => {}
                }
            }
        }
        effect
    }

    /// Sets the text an input method is composing (empty: none), shown underlined at the cursor.
    pub fn set_preedit(&mut self, text: &str) -> Effect {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if self.closed || clean == self.preedit {
            return Effect::None;
        }
        self.preedit = clean;
        self.scroll = 0;
        Effect::Redraw
    }

    /// Scrolls the view back (positive) or forward (negative) by `rows`, within what there is.
    pub fn scroll_by(&mut self, rows: isize) -> Effect {
        let max = self.max_scroll();
        let to = if rows >= 0 {
            self.scroll.saturating_add(rows as usize).min(max)
        } else {
            self.scroll.saturating_sub(rows.unsigned_abs())
        };
        if to == self.scroll {
            return Effect::None;
        }
        self.scroll = to;
        Effect::Redraw
    }

    /// What PageUp and PageDown move by: the grid's rows less one, so a row stays in sight.
    fn page(&self) -> usize {
        self.grid.1.saturating_sub(1).max(1)
    }

    fn push(&mut self, text: String, kind: LineKind) {
        if self.lines.len() == SCROLLBACK_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(Line { text, kind });
    }

    /// Enters the line at the prompt: it is kept in the scrollback and the history, and run.
    fn enter(&mut self) -> Effect {
        // what an input method was composing is dropped, as a terminal does
        self.preedit.clear();
        let line = self.editor.take();
        self.push(format!("{PROMPT}{line}"), LineKind::Input);
        self.history.push(&line);
        self.run(&line)
    }

    fn run(&mut self, line: &str) -> Effect {
        let trimmed = line.trim_start();
        let (command, rest) = match trimmed.find(char::is_whitespace) {
            Some(i) => (&trimmed[..i], &trimmed[i..]),
            None => (trimmed, ""),
        };
        // `echo` prints what follows it as typed, the one space after the command word dropped
        let rest = rest
            .strip_prefix(|c: char| c.is_whitespace())
            .unwrap_or(rest);
        match command {
            "" => {}
            "help" => {
                for (name, what) in commands(self.info.platform) {
                    self.push(format!("{name:<9} {what}"), LineKind::Output);
                }
            }
            "clear" => {
                self.lines.clear();
                self.scroll = 0;
            }
            "echo" => self.push(rest.trim_end().to_string(), LineKind::Output),
            "backend" => {
                let text = if self.info.adapter.trim().is_empty() {
                    self.info.renderer.clone()
                } else {
                    format!("{} · {}", self.info.renderer, self.info.adapter.trim())
                };
                self.push(text, LineKind::Output);
            }
            "version" => self.push(
                format!("{APP_TITLE} {}", self.info.version),
                LineKind::Output,
            ),
            "whoami" => self.push(self.info.account.clone(), LineKind::Output),
            "mystify" => {
                let on = match rest.trim() {
                    "" => Some(!self.animation),
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => None,
                };
                match on {
                    Some(on) => {
                        self.animation = on;
                        let state = if on { "on" } else { "off" };
                        self.push(format!("mystify: {state}"), LineKind::Output);
                    }
                    None => self.push(
                        "mystify: say on, off, or nothing to switch it".into(),
                        LineKind::Error,
                    ),
                }
            }
            "exit" => match self.info.platform {
                Platform::Native => return Effect::Exit,
                Platform::Browser => {
                    self.closed = true;
                    self.push(
                        "The session is closed. Reload the page to start a new one.".into(),
                        LineKind::Output,
                    );
                }
            },
            other => self.push(
                format!("{other}: unknown command (help lists the commands)"),
                LineKind::Error,
            ),
        }
        Effect::Redraw
    }

    /// The prompt's line as shown: the prompt, the text before the cursor, what an input method
    /// is composing, the rest; with the byte ranges of the composed text and of the cursor.
    fn prompt_line(&self) -> (String, std::ops::Range<usize>, usize) {
        let (text, cursor) = (self.editor.text(), self.editor.cursor());
        let shown = format!(
            "{PROMPT}{}{}{}",
            &text[..cursor],
            self.preedit,
            &text[cursor..]
        );
        let preedit_start = PROMPT.len() + cursor;
        let preedit = preedit_start..preedit_start + self.preedit.len();
        (shown, preedit.clone(), preedit.end)
    }

    /// Every row there is to show, wrapped to the grid's width, with the cursor's and the
    /// underlines' places among them.
    fn all_rows(&self) -> (Vec<ViewRow>, Option<Cursor>, Vec<Underline>) {
        let cols = self.grid.0;
        let mut rows = Vec::new();
        for line in &self.lines {
            for text in wrap(&line.text, cols).rows {
                rows.push(ViewRow {
                    text,
                    kind: line.kind,
                });
            }
        }
        if self.closed {
            return (rows, None, Vec::new());
        }
        let (shown, preedit, cursor_at) = self.prompt_line();
        let wrapped = wrap(&shown, cols);
        let first = rows.len();
        let mut underlines = Vec::new();
        for p in &wrapped.placed {
            if p.start >= preedit.start && p.end <= preedit.end {
                underlines.push(Underline {
                    row: first + p.row,
                    col: p.col,
                    width: p.width,
                });
            }
        }
        // on the grapheme the cursor stands at; else (at the line's end, or where no grapheme
        // starts: a combining mark typed first joins the prompt's trailing space) where the
        // text before the cursor ends, which is where the next insert is drawn
        let cursor = match wrapped.placed.iter().find(|p| p.start == cursor_at) {
            Some(p) => Cursor {
                row: first + p.row,
                col: p.col,
                width: p.width,
            },
            None => {
                let (row, col) = wrap(&shown[..cursor_at], cols).end;
                Cursor {
                    row: first + row,
                    col,
                    width: 1,
                }
            }
        };
        let input_rows = wrapped.rows.len().max(wrapped.end.0 + 1);
        let mut texts = wrapped.rows.into_iter();
        for _ in 0..input_rows {
            rows.push(ViewRow {
                text: texts.next().unwrap_or_default(),
                kind: LineKind::Input,
            });
        }
        (rows, Some(cursor), underlines)
    }

    fn max_scroll(&self) -> usize {
        self.all_rows().0.len().saturating_sub(self.grid.1)
    }

    /// What the grid shows now: the last rows that fit, less what it is scrolled back by.
    pub fn view(&self) -> View {
        let (rows, cursor, underlines) = self.all_rows();
        let height = self.grid.1;
        let scroll = self.scroll.min(rows.len().saturating_sub(height));
        let end = rows.len() - scroll;
        let start = end.saturating_sub(height);
        let in_sight = |row: usize| (start..end).contains(&row).then(|| row - start);
        View {
            cursor: cursor.and_then(|c| in_sight(c.row).map(|row| Cursor { row, ..c })),
            underlines: underlines
                .into_iter()
                .filter_map(|u| in_sight(u.row).map(|row| Underline { row, ..u }))
                .collect(),
            rows: rows[start..end].to_vec(),
        }
    }
}

/// `text` cut at its line ends (`\r\n`, `\n` or `\r`): a text ending in one gives an empty
/// last line, so every line before it counts as ended.
pub fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        match text.find(['\r', '\n']) {
            Some(i) => {
                let skip = if text[i..].starts_with("\r\n") { 2 } else { 1 };
                rest = Some(&text[i + skip..]);
                Some(&text[..i])
            }
            None => {
                rest = None;
                Some(text)
            }
        }
    })
}

/// The first line: "Liminal 修 0.22.0 · Vulkan".
pub fn banner(info: &ShellInfo) -> String {
    format!("{APP_TITLE} {} · {}", info.version, info.renderer)
}

/// The built-in commands and what each does, as `help` lists them.
pub fn commands(platform: Platform) -> [(&'static str, &'static str); 8] {
    let (whoami, exit) = match platform {
        Platform::Native => (
            "the account Xiu runs as on this computer",
            "closes the window",
        ),
        Platform::Browser => (
            "\"browser\": a page has no account of this computer",
            "closes this session (the page stays)",
        ),
    };
    [
        ("help", "lists these commands"),
        ("clear", "clears the screen and the scrollback"),
        ("echo", "prints what follows it"),
        (
            "backend",
            "the renderer drawing this shell, and its adapter",
        ),
        ("version", "Xiu's version"),
        ("whoami", whoami),
        (
            "mystify",
            "the moving lines behind the text: on, off, or switched",
        ),
        ("exit", exit),
    ]
}

/// The OS account, from the environment as each OS sets it (Windows: USERNAME; elsewhere USER,
/// then LOGNAME); "unknown" when none is set. The native window asks the OS itself first.
pub fn account_from_env(get: impl Fn(&str) -> Option<String>) -> String {
    let names: &[&str] = if cfg!(windows) {
        &["USERNAME"]
    } else {
        &["USER", "LOGNAME"]
    };
    names
        .iter()
        .filter_map(|n| get(n))
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(platform: Platform) -> ShellInfo {
        ShellInfo {
            version: "0.22.0".into(),
            renderer: "Vulkan".into(),
            adapter: "NVIDIA GeForce RTX 5090".into(),
            account: "ciara".into(),
            platform,
        }
    }

    fn shell() -> Shell {
        let mut s = Shell::new(info(Platform::Native));
        s.resize(40, 10);
        s
    }

    fn type_line(s: &mut Shell, text: &str) -> Effect {
        s.key(Key::Text(text.into()));
        s.key(Key::Enter)
    }

    fn shown(s: &Shell) -> Vec<String> {
        s.view().rows.into_iter().map(|r| r.text).collect()
    }

    fn outputs(s: &Shell) -> Vec<String> {
        s.lines()
            .filter(|l| l.kind != LineKind::Input)
            .map(|l| l.text.clone())
            .collect()
    }

    #[test]
    fn the_first_line_is_the_banner_then_a_prompt() {
        let s = shell();
        let v = s.view();
        assert_eq!(v.rows[0].text, "Liminal 修 0.22.0 · Vulkan");
        assert_eq!(v.rows[0].kind, LineKind::Banner);
        assert_eq!(v.rows[1].text, PROMPT);
        assert_eq!(v.rows.len(), 2);
        assert_eq!(
            v.cursor,
            Some(Cursor {
                row: 1,
                col: 2,
                width: 1
            })
        );
    }

    #[test]
    fn the_banner_names_each_renderer() {
        for renderer in ["Vulkan", "OpenGL", "WebGPU", "WebGL"] {
            let mut i = info(Platform::Native);
            i.renderer = renderer.into();
            assert_eq!(banner(&i), format!("Liminal 修 0.22.0 · {renderer}"));
        }
    }

    #[test]
    fn typed_text_shows_at_the_prompt_with_the_cursor_after_it() {
        let mut s = shell();
        assert_eq!(s.key(Key::Text("echo 修".into())), Effect::Redraw);
        let v = s.view();
        assert_eq!(v.rows[1].text, "λ echo 修");
        // λ, space, "echo " (5) and 修 (2 columns): the cursor at column 9
        assert_eq!(
            v.cursor,
            Some(Cursor {
                row: 1,
                col: 9,
                width: 1
            })
        );
        // on 修 the cursor covers its two columns
        s.key(Key::Left);
        assert_eq!(
            s.view().cursor,
            Some(Cursor {
                row: 1,
                col: 7,
                width: 2
            })
        );
    }

    #[test]
    fn a_combining_mark_typed_first_keeps_the_cursor_where_the_next_insert_lands() {
        // the mark joins the prompt's trailing space ("λ" then " \u{301}" then "x"): no grapheme
        // of the shown line starts where the typed line starts
        let mut s = shell();
        s.key(Key::Text("\u{301}x".into()));
        s.key(Key::Home);
        assert_eq!(s.input(), ("\u{301}x", 0));
        let at_start = Some(Cursor {
            row: 1,
            col: 2,
            width: 1,
        });
        assert_eq!(s.view().cursor, at_start);
        // and a letter typed there is drawn at that cell
        s.key(Key::Text("a".into()));
        assert_eq!(s.view().rows[1].text, "λ a\u{301}x");
        let typed = wrap(&s.view().rows[1].text, 40);
        assert_eq!(
            (typed.placed[2].col, typed.placed[2].start),
            (2, PROMPT.len())
        );
    }

    #[test]
    fn a_paste_enters_each_complete_line_and_keeps_the_last_one_typed() {
        let mut s = shell();
        assert_eq!(s.paste("echo one\r\necho 修\nech"), Effect::Redraw);
        assert_eq!(outputs(&s)[1..], ["one", "修"]);
        assert_eq!(s.input(), ("ech", 3));
        // at the cursor, with what was typed before it
        s.key(Key::Home);
        s.paste("> ");
        assert_eq!(s.input().0, "> ech");
        // a paste ending in a line end leaves nothing typed
        let mut s = shell();
        s.paste("echo a\recho b\n");
        assert_eq!(outputs(&s)[1..], ["a", "b"]);
        assert_eq!(s.input(), ("", 0));
        // nothing, or control characters alone, change nothing
        assert_eq!(shell().paste(""), Effect::None);
        assert_eq!(shell().paste("\t"), Effect::None);
    }

    #[test]
    fn exit_in_a_paste_stops_it_natively() {
        let mut s = shell();
        assert_eq!(s.paste("echo first\nexit\necho never\n"), Effect::Exit);
        assert!(s.lines().all(|l| !l.text.contains("never")));
    }

    #[test]
    fn lines_are_cut_at_every_kind_of_line_end() {
        fn cut(t: &str) -> Vec<&str> {
            split_lines(t).collect()
        }
        assert_eq!(cut("a"), ["a"]);
        assert_eq!(cut(""), [""]);
        assert_eq!(cut("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(cut("a\n"), ["a", ""]);
        assert_eq!(cut("\n\n"), ["", "", ""]);
        assert_eq!(cut("a\r\n"), ["a", ""]);
    }

    #[test]
    fn mystify_is_on_unless_turned_off_and_switches_with_on_off_or_nothing() {
        let mut s = shell();
        assert!(s.animation());
        assert_eq!(type_line(&mut s, "mystify"), Effect::Redraw);
        assert!(!s.animation());
        type_line(&mut s, "mystify");
        assert!(s.animation());
        type_line(&mut s, "mystify off");
        assert!(!s.animation());
        type_line(&mut s, "mystify off");
        assert!(!s.animation());
        type_line(&mut s, "mystify on");
        assert!(s.animation());
        type_line(&mut s, "mystify sideways");
        assert!(s.animation());
        assert_eq!(
            outputs(&s)[1..],
            [
                "mystify: off",
                "mystify: on",
                "mystify: off",
                "mystify: off",
                "mystify: on",
                "mystify: say on, off, or nothing to switch it"
            ]
        );
        s.set_animation(false);
        assert!(!s.animation());
    }

    #[test]
    fn echo_prints_what_follows_it_cjk_and_mixed() {
        let mut s = shell();
        assert_eq!(
            type_line(&mut s, "echo 修 mixed Ascii と 한글"),
            Effect::Redraw
        );
        assert_eq!(outputs(&s)[1], "修 mixed Ascii と 한글");
        type_line(&mut s, "echo");
        assert_eq!(outputs(&s)[2], "");
        type_line(&mut s, "echo  two  spaces ");
        assert_eq!(outputs(&s)[3], " two  spaces");
        let input = s.lines().find(|l| l.kind == LineKind::Input).unwrap();
        assert_eq!(input.text, "λ echo 修 mixed Ascii と 한글");
    }

    #[test]
    fn version_backend_and_whoami_answer_from_the_info() {
        let mut s = shell();
        type_line(&mut s, "version");
        type_line(&mut s, "backend");
        type_line(&mut s, "whoami");
        assert_eq!(
            outputs(&s)[1..],
            [
                "Liminal 修 0.22.0",
                "Vulkan · NVIDIA GeForce RTX 5090",
                "ciara"
            ]
        );
        let mut web = Shell::new(ShellInfo {
            renderer: "WebGL".into(),
            adapter: String::new(),
            account: "browser".into(),
            ..info(Platform::Browser)
        });
        type_line(&mut web, "backend");
        type_line(&mut web, "whoami");
        assert_eq!(outputs(&web)[1..], ["WebGL", "browser"]);
    }

    #[test]
    fn help_lists_every_command() {
        let mut s = shell();
        type_line(&mut s, "help");
        let listed = outputs(&s);
        for name in [
            "help", "clear", "echo", "backend", "version", "whoami", "mystify", "exit",
        ] {
            assert!(
                listed.iter().any(|l| l.starts_with(name)),
                "{name}: {listed:?}"
            );
        }
    }

    #[test]
    fn an_unknown_command_gives_one_line() {
        let mut s = shell();
        type_line(&mut s, "frobnicate now");
        let errors: Vec<&Line> = s.lines().filter(|l| l.kind == LineKind::Error).collect();
        assert_eq!(errors.len(), 1);
        assert_eq!(
            errors[0].text,
            "frobnicate: unknown command (help lists the commands)"
        );
        // an empty line prints nothing and is no error
        type_line(&mut s, "   ");
        assert_eq!(s.lines().filter(|l| l.kind == LineKind::Error).count(), 1);
    }

    #[test]
    fn clear_empties_the_screen() {
        let mut s = shell();
        type_line(&mut s, "echo a");
        type_line(&mut s, "clear");
        assert_eq!(s.lines().count(), 0);
        assert_eq!(shown(&s), [PROMPT]);
    }

    #[test]
    fn exit_closes_the_native_window() {
        let mut s = shell();
        assert_eq!(type_line(&mut s, "exit"), Effect::Exit);
        assert!(!s.is_closed());
    }

    #[test]
    fn exit_in_a_browser_closes_the_session_and_the_page_stays() {
        let mut s = Shell::new(info(Platform::Browser));
        s.resize(80, 10);
        assert_eq!(type_line(&mut s, "  exit  "), Effect::Redraw);
        assert!(s.is_closed());
        let v = s.view();
        assert_eq!(v.cursor, None);
        assert!(
            v.rows
                .last()
                .unwrap()
                .text
                .starts_with("The session is closed")
        );
        // nothing is typed after it
        assert_eq!(s.key(Key::Text("x".into())), Effect::None);
        assert_eq!(s.key(Key::Enter), Effect::None);
        assert_eq!(s.set_preedit("修"), Effect::None);
    }

    #[test]
    fn up_and_down_bring_back_entered_lines() {
        let mut s = shell();
        type_line(&mut s, "echo one");
        type_line(&mut s, "echo 修");
        s.key(Key::Text("draft".into()));
        s.key(Key::Up);
        assert_eq!(s.input().0, "echo 修");
        s.key(Key::Up);
        assert_eq!(s.input().0, "echo one");
        assert_eq!(s.key(Key::Up), Effect::None);
        s.key(Key::Down);
        s.key(Key::Down);
        assert_eq!(s.input(), ("draft", 5));
    }

    #[test]
    fn a_long_line_wraps_and_the_cursor_follows_it() {
        let mut s = shell();
        s.resize(10, 10);
        // the banner wraps too: cleared, the prompt is the first row
        assert_eq!(shown(&s), ["Liminal 修", " 0.22.0 · ", "Vulkan", PROMPT]);
        type_line(&mut s, "clear");
        // "λ " + 8 characters fill the first row exactly: the cursor starts the next one
        s.key(Key::Text("abcdefgh".into()));
        let v = s.view();
        assert_eq!(v.rows[0].text, "λ abcdefgh");
        assert_eq!(v.rows[1].text, "");
        assert_eq!(
            v.cursor,
            Some(Cursor {
                row: 1,
                col: 0,
                width: 1
            })
        );
        // a wide character that does not fit at the end of a row moves to the next
        s.key(Key::Backspace);
        s.key(Key::Text("修".into()));
        let v = s.view();
        assert_eq!(v.rows[0].text, "λ abcdefg");
        assert_eq!(v.rows[1].text, "修");
        assert_eq!(
            v.cursor,
            Some(Cursor {
                row: 1,
                col: 2,
                width: 1
            })
        );
    }

    #[test]
    fn the_view_shows_the_last_rows_and_scrolls_back() {
        let mut s = shell();
        s.resize(40, 4);
        for i in 0..10 {
            type_line(&mut s, &format!("echo {i}"));
        }
        // the last four rows: "λ echo 9", "9", the prompt... and the row before them
        assert_eq!(shown(&s), ["8", "λ echo 9", "9", PROMPT]);
        assert_eq!(s.view().cursor.map(|c| c.row), Some(3));
        assert_eq!(s.scroll_by(2), Effect::Redraw);
        assert_eq!(shown(&s), ["7", "λ echo 8", "8", "λ echo 9"]);
        assert_eq!(s.view().cursor, None);
        // PageUp moves by the rows less one, PageDown back
        assert_eq!(s.key(Key::PageUp), Effect::Redraw);
        assert_eq!(s.scrolled(), 5);
        s.key(Key::PageDown);
        assert_eq!(s.scrolled(), 2);
        // never past the top or below the bottom
        s.scroll_by(1000);
        assert_eq!(shown(&s)[0], "Liminal 修 0.22.0 · Vulkan");
        assert_eq!(s.scroll_by(1), Effect::None);
        s.scroll_by(-1000);
        assert_eq!(s.scrolled(), 0);
        assert_eq!(s.scroll_by(-1), Effect::None);
        // typing brings the prompt back
        s.scroll_by(3);
        s.key(Key::Text("x".into()));
        assert_eq!(s.scrolled(), 0);
    }

    #[test]
    fn a_smaller_grid_keeps_the_scroll_within_what_there_is() {
        let mut s = shell();
        s.resize(40, 3);
        for i in 0..5 {
            type_line(&mut s, &format!("echo {i}"));
        }
        s.scroll_by(1000);
        let top = s.scrolled();
        s.resize(40, 30);
        assert_eq!(s.scrolled(), 0, "everything fits: nothing to scroll");
        assert!(top > 0);
    }

    #[test]
    fn the_scrollback_keeps_the_newest_lines() {
        let mut s = shell();
        for i in 0..SCROLLBACK_LINES {
            type_line(&mut s, &format!("echo {i}"));
        }
        assert_eq!(s.lines().count(), SCROLLBACK_LINES);
        assert_eq!(
            s.lines().last().unwrap().text,
            format!("{}", SCROLLBACK_LINES - 1)
        );
    }

    #[test]
    fn composed_text_shows_underlined_at_the_cursor_and_enter_drops_it() {
        let mut s = shell();
        s.key(Key::Text("ab".into()));
        s.key(Key::Left);
        assert_eq!(s.set_preedit("しゅう"), Effect::Redraw);
        let v = s.view();
        assert_eq!(v.rows[1].text, "λ aしゅうb");
        assert_eq!(
            v.underlines,
            [
                Underline {
                    row: 1,
                    col: 3,
                    width: 2
                },
                Underline {
                    row: 1,
                    col: 5,
                    width: 2
                },
                Underline {
                    row: 1,
                    col: 7,
                    width: 2
                },
            ]
        );
        assert_eq!(
            v.cursor,
            Some(Cursor {
                row: 1,
                col: 9,
                width: 1
            })
        );
        // committed, it is typed at the cursor and the composing ends
        s.set_preedit("");
        s.key(Key::Text("修".into()));
        assert_eq!(s.input().0, "a修b");
        assert!(s.view().underlines.is_empty());
        s.set_preedit("x");
        s.key(Key::Enter);
        assert!(s.view().underlines.is_empty());
        assert_eq!(
            s.lines().last().unwrap().text,
            "a修b: unknown command (help lists the commands)"
        );
    }

    #[test]
    fn the_account_comes_from_the_environment() {
        let name = if cfg!(windows) { "USERNAME" } else { "USER" };
        let get = |k: &str| (k == name).then(|| " ciara ".to_string());
        assert_eq!(account_from_env(get), "ciara");
        assert_eq!(account_from_env(|_| None), "unknown");
        assert_eq!(account_from_env(|_| Some("  ".into())), "unknown");
    }
}
