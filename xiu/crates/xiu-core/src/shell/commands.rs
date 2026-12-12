//! The line editor extends the window's registry with its own actions. In
//! particular, remote callers cannot clear this editor or make it exit.

use std::sync::LazyLock;

use super::{Effect, LineKind, Platform, Shell};
use xiu_command::{
    Command, Context, Help, LocalRegistry, Output, OutputClosed, Rating, format_help,
};

const KEYBOARD: [Help; 2] = [
    Help {
        name: &["keymap"],
        help: "shows, selects or tests a keyboard layout",
        usage: "keymap [list|set NAME|test NAME]",
        rating: Rating::Act,
    },
    Help {
        name: &["keyscan"],
        help: "shows how Xiu reads each key",
        usage: "keyscan",
        rating: Rating::Act,
    },
];

/// Keyboard state belongs to the app, which handles these before editor dispatch.
pub fn register_keyboard<L: Clone>(registry: &mut LocalRegistry<L>, handler: L) {
    for entry in KEYBOARD {
        registry
            .register_handler(entry, handler.clone())
            .expect("unique keyboard command");
    }
}

enum Handler {
    Window(Box<dyn Command>),
    Editor(fn(&mut Shell, &str) -> Effect),
}

struct Commands {
    registry: LocalRegistry<Handler>,
    // Keep the display paths joined for the menu's borrowed names.
    names: Vec<(String, &'static str)>,
}

impl Commands {
    fn new(platform: Platform) -> Self {
        use Rating::{Act, Query};
        let mut shared = xiu_command::builtins();
        shared.register(xiu_command::current_scheme()).unwrap();
        let mut registry = shared.into_local(Handler::Window);
        let mut add = |name: &'static [&'static str], help, usage, rating, run| {
            registry
                .register_handler(
                    Help {
                        name,
                        help,
                        usage,
                        rating,
                    },
                    Handler::Editor(run),
                )
                .expect("unique editor command");
        };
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
        add(
            &["clear"],
            "clears the screen and the scrollback",
            "clear",
            Act,
            Shell::clear,
        );
        add(
            &["echo"],
            "prints what follows it",
            "echo [TEXT]",
            Query,
            Shell::echo,
        );
        add(&["exit"], exit, "exit", Act, Shell::exit);
        add(&["whoami"], whoami, "whoami", Query, Shell::whoami);
        let names = registry
            .help()
            .map(|e| (e.name.join(" "), e.help))
            .collect();
        Self { registry, names }
    }
}

fn editor(platform: Platform) -> &'static Commands {
    static NATIVE: LazyLock<Commands> = LazyLock::new(|| Commands::new(Platform::Native));
    static BROWSER: LazyLock<Commands> = LazyLock::new(|| Commands::new(Platform::Browser));
    match platform {
        Platform::Native => &NATIVE,
        Platform::Browser => &BROWSER,
    }
}

/// The registry in menu order, before the app's two keyboard actions.
pub fn commands(platform: Platform) -> Vec<(&'static str, &'static str)> {
    editor(platform)
        .names
        .iter()
        .map(|(name, what)| (name.as_str(), *what))
        .collect()
}

fn entries(platform: Platform) -> impl Iterator<Item = Help> {
    editor(platform).registry.help().chain(KEYBOARD)
}

/// The complete list in exactly the same order and format as typed help.
pub fn help_lines(platform: Platform) -> Vec<String> {
    entries(platform).map(|entry| format_help(&entry)).collect()
}

impl Shell {
    /// Consume a title request once, including when the command came over the wire.
    pub fn take_title(&mut self) -> Option<String> {
        self.requested_title.take()
    }

    /// Transfer the fresh scene to the owning window exactly once.
    pub fn take_scene_reset(&mut self) -> Option<crate::scene::Scene> {
        self.requested_scene.take()
    }

    pub(super) fn run(&mut self, line: &str) -> Effect {
        self.dispatch(&editor(self.info.platform).registry, line)
    }

    fn dispatch(&mut self, registry: &LocalRegistry<Handler>, line: &str) -> Effect {
        let words: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
        let Some(first) = words.first() else {
            return Effect::Redraw;
        };
        match registry.lookup_handler(&words) {
            Some((Handler::Window(command), args)) => {
                let mut out = Lines::default();
                command.run(self, args, &mut out);
                for (kind, bytes) in out.0 {
                    for text in String::from_utf8_lossy(&bytes).lines() {
                        self.push(text.to_owned(), kind);
                    }
                }
                Effect::Redraw
            }
            Some((Handler::Editor(run), _)) => {
                // The editor's echo preserves extra spaces beyond the first separator.
                let tail = &line.trim_start()[first.len()..];
                run(self, tail.strip_prefix(char::is_whitespace).unwrap_or(tail))
            }
            None => {
                self.push(
                    format!("{first}: unknown command (help lists the commands)"),
                    LineKind::Error,
                );
                Effect::Redraw
            }
        }
    }

    fn clear(&mut self, _: &str) -> Effect {
        self.scrollback_changes += 1;
        self.scrollback_clears += 1;
        self.scrollback_pushed = 0;
        self.view_generation += 1;
        self.lines.clear();
        self.scroll = 0;
        Effect::Redraw
    }

    fn echo(&mut self, tail: &str) -> Effect {
        self.push(tail.trim_end().to_owned(), LineKind::Output);
        Effect::Redraw
    }

    fn whoami(&mut self, _: &str) -> Effect {
        self.push(self.info.account.clone(), LineKind::Output);
        Effect::Redraw
    }

    fn exit(&mut self, _: &str) -> Effect {
        match self.info.platform {
            Platform::Native => Effect::Exit,
            Platform::Browser => {
                self.input_changes += 1;
                self.closed = true;
                self.push(
                    "The session is closed. Reload the page to start a new one.".into(),
                    LineKind::Output,
                );
                Effect::Redraw
            }
        }
    }
}

// Preserve channel order and join consecutive chunks before decoding UTF-8.
#[derive(Default)]
struct Lines(Vec<(LineKind, Vec<u8>)>);

impl Lines {
    fn append(&mut self, kind: LineKind, bytes: &[u8]) {
        if let Some((last, buf)) = self.0.last_mut()
            && *last == kind
        {
            buf.extend_from_slice(bytes);
        } else {
            self.0.push((kind, bytes.to_vec()));
        }
    }
}

impl Output for Lines {
    fn stdout(&mut self, bytes: &[u8]) -> Result<(), OutputClosed> {
        self.append(LineKind::Output, bytes);
        Ok(())
    }
    fn stderr(&mut self, bytes: &[u8]) -> Result<(), OutputClosed> {
        self.append(LineKind::Error, bytes);
        Ok(())
    }
}

impl Context for Shell {
    fn command_help(&self) -> Vec<Help> {
        entries(self.info.platform).collect()
    }
    fn version(&self) -> &str {
        &self.info.version
    }
    fn backend_text(&self) -> String {
        let adapter = self.info.adapter.trim();
        if adapter.is_empty() {
            self.info.renderer.clone()
        } else {
            format!("{} · {adapter}", self.info.renderer)
        }
    }
    fn schemes(&self) -> &[(String, String)] {
        &self.schemes
    }
    fn active_scheme(&self) -> Option<&str> {
        self.scheme()
    }
    fn set_scheme(&mut self, name: &str) -> bool {
        let Some((found, _)) = self
            .schemes
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        self.scheme = Some(found.clone());
        true
    }
    fn mystify(&self) -> bool {
        self.animation()
    }
    fn set_mystify(&mut self, on: bool) {
        self.set_animation(on);
    }
    fn overlay(&self) -> bool {
        self.overlay()
    }
    fn set_overlay(&mut self, shown: bool) {
        self.set_overlay(shown);
    }
    fn set_title(&mut self, title: &str) {
        self.requested_title = Some(title.to_owned());
    }
    fn reset_scene(&mut self, args: &[String]) -> Result<(), &'static str> {
        self.requested_scene = Some(crate::scene::command(args)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Key, ShellInfo};
    use super::*;
    use xiu_command::{
        Rating::{Act, Query},
        Status, Where,
    };

    fn shell(platform: Platform) -> Shell {
        let mut shell = Shell::new(ShellInfo {
            version: "1".into(),
            renderer: "test".into(),
            adapter: String::new(),
            account: "test".into(),
            platform,
        });
        shell.set_overlay(true);
        shell
    }

    fn enter(shell: &mut Shell, text: &str) {
        shell.key(Key::Text(text.into()));
        shell.key(Key::Enter);
    }

    #[test]
    fn registry_is_the_only_dispatch_and_pins_every_path() {
        let window = xiu_command::builtins();
        for platform in [Platform::Native, Platform::Browser] {
            let registry = &editor(platform).registry;
            let paths: Vec<_> = registry
                .help()
                .map(|h| (h.name.join(" "), h.rating))
                .collect();
            assert_eq!(
                paths,
                [
                    ("backend".into(), Query),
                    ("clear".into(), Act),
                    ("echo".into(), Query),
                    ("exit".into(), Act),
                    ("help".into(), Query),
                    ("mystify".into(), Act),
                    ("overlay".into(), Act),
                    ("scene".into(), Act),
                    ("scheme".into(), Query),
                    ("scheme list".into(), Query),
                    ("scheme set".into(), Act),
                    ("title".into(), Act),
                    ("version".into(), Query),
                    ("whoami".into(), Query),
                ]
            );
            for path in window.help() {
                assert!(registry.help().any(|entry| entry == path));
                let args = path.name.iter().map(|s| s.to_string()).collect::<Vec<_>>();
                let Some((Handler::Window(command), [])) = registry.lookup_handler(&args) else {
                    panic!("window command shadowed: {path:?}");
                };
                assert_eq!(command.runs_on(), Where::UiThread);
            }

            // Even an old built-in must go unknown when its registration is absent.
            let mut shell = shell(platform);
            for (name, _) in paths {
                let before = shell.lines().count();
                assert_eq!(
                    shell.dispatch(&LocalRegistry::default(), &name),
                    Effect::Redraw
                );
                assert_eq!(shell.lines().count(), before + 1);
                assert_eq!(shell.lines().last().unwrap().kind, LineKind::Error);
            }
        }
    }

    #[test]
    fn help_matches_the_menu_then_keyboard_and_explains_each_path() {
        for platform in [Platform::Native, Platform::Browser] {
            let mut shell = shell(platform);
            enter(&mut shell, "help");
            let listed = shell
                .lines()
                .filter(|l| l.kind == LineKind::Output)
                .map(|l| l.text.clone())
                .collect::<Vec<_>>();
            let mut keyboard = LocalRegistry::default();
            register_keyboard(&mut keyboard, ());
            assert_eq!(
                keyboard
                    .help()
                    .map(|e| (e.name[0], e.rating))
                    .collect::<Vec<_>>(),
                [("keymap", Act), ("keyscan", Act)]
            );
            let expected = commands(platform)
                .into_iter()
                .map(|(name, help)| format!("{name:<11} {help}"))
                .chain(keyboard.help().map(|h| format_help(&h)))
                .collect::<Vec<_>>();
            assert_eq!(listed, expected);
            assert_eq!(listed, help_lines(platform));
            for item in entries(platform) {
                enter(&mut shell, &format!("help {}", item.name.join(" ")));
                assert_eq!(
                    shell.lines().last().unwrap().text,
                    format!("{}  {}", item.usage, item.help)
                );
            }
            enter(&mut shell, "help scheme nonexistent");
            let last = shell.lines().last().unwrap();
            assert_eq!(last.kind, LineKind::Error);
            assert_eq!(last.text, "help: no such command: scheme nonexistent");
        }
    }

    #[test]
    fn scene_rejects_extra_words_without_resetting_or_echoing_them() {
        let mut shell = shell(Platform::Native);
        enter(&mut shell, "help scene");
        assert_eq!(
            shell.lines().last().unwrap().text,
            "scene reset  Return the console to its flat position."
        );
        for line in ["scene", "scene turn", "scene reset extra"] {
            enter(&mut shell, line);
            let last = shell.lines().last().unwrap();
            assert_eq!(last.kind, LineKind::Error);
            assert_eq!(last.text, "usage: scene reset");
            assert_eq!(shell.take_scene_reset(), None);
        }
        enter(&mut shell, "scene reset");
        assert_eq!(
            shell.take_scene_reset(),
            Some(crate::scene::Scene::default())
        );
        assert_eq!(shell.take_scene_reset(), None);
    }

    #[test]
    fn title_requests_are_consumed_once_and_unsafe_titles_are_refused() {
        let mut shell = shell(Platform::Native);
        enter(&mut shell, "title a 修 workspace");
        assert_eq!(shell.take_title().as_deref(), Some("a 修 workspace"));
        assert_eq!(shell.take_title(), None);
        let registry = xiu_command::builtins();
        let (cmd, _) = registry.lookup(&["title".into()]).unwrap();
        for text in [
            "",
            " ",
            "a\0b",
            "a\nb",
            "a\rb",
            "a\u{202e}b",
            &"修".repeat(342),
        ] {
            assert_eq!(
                cmd.run(&mut shell, &[text.into()], &mut Lines::default()),
                Status::Usage
            );
            assert_eq!(shell.take_title(), None);
        }
        let text = "x".repeat(1024);
        assert_eq!(
            cmd.run(
                &mut shell,
                std::slice::from_ref(&text),
                &mut Lines::default()
            ),
            Status::Done
        );
        assert_eq!(shell.take_title(), Some(text));
    }
}
