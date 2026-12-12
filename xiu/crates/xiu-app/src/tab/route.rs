//! The native terminal's own keys (§6.1). The emulator resolves every program
//! edge; shortcut classification must never advance its key composer.

use crate::keyboard::Stroke;
use crate::tab::scroll::Motion;
use winit::keyboard::ModifiersState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Unix,
}

impl Platform {
    pub fn native() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

#[derive(Clone, Copy)]
pub struct KeyContext {
    pub platform: Platform,
    pub shown: bool,
    pub tab_exists: bool,
    pub tab_front: bool,
    pub page: bool,
    pub exclusive: bool,
    pub alternate: bool,
    pub confirm_close: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKey {
    Root,
    Page,
    Program,
    ResetScene,
    Toggle,
    Switch,
    Paste,
    Copy,
    Close,
    Widget,
    InterruptPaste,
    Scroll(Motion),
    Consumed,
}

enum Position {
    Letter(&'static str, &'static str),
    Logical(&'static str),
    Physical(&'static str),
}

impl Position {
    fn matches(&self, key: &Stroke) -> bool {
        match self {
            Self::Letter(letter, code) => super::shortcut_letter(
                (key.logical.chars().count() == 1).then_some(key.logical.as_str()),
                key.code == *code,
                letter,
            ),
            Self::Logical(logical) => key.logical == *logical,
            Self::Physical(code) => key.code == *code,
        }
    }
}

enum Scope {
    Always,
    OnWindows,
    SelectionOnWindows,
    PrimaryScreen,
}

use Position::{Letter, Logical, Physical};
use Scope::{Always, OnWindows, PrimaryScreen, SelectionOnWindows};
use TabKey::{Close, Consumed, Copy as CopySelection, Paste, Switch, Toggle};

const CTRL: ModifiersState = ModifiersState::CONTROL;
const SHIFT: ModifiersState = ModifiersState::SHIFT;
const BOTH: ModifiersState = CTRL.union(SHIFT);

// The last column records the run that supplies the action.
const OWN_KEYS: &[(ModifiersState, Position, TabKey, Scope, &str)] = &[
    (
        BOTH,
        Physical(xiu_core::overlay::SHORTCUT_CODE),
        Toggle,
        Always,
        "R4",
    ),
    (CTRL, Logical("Tab"), Switch, Always, "R4"),
    (BOTH, Logical("Tab"), Switch, Always, "R4"),
    (BOTH, Physical("Digit0"), TabKey::ResetScene, Always, "R9"),
    (BOTH, Letter("w", "KeyW"), Close, Always, "R4"),
    (BOTH, Letter("v", "KeyV"), Paste, Always, "R4"),
    (SHIFT, Logical("Insert"), Paste, Always, "R4"),
    (CTRL, Letter("v", "KeyV"), Paste, OnWindows, "R4"),
    (BOTH, Letter("c", "KeyC"), CopySelection, Always, "R10"),
    (CTRL, Logical("Insert"), CopySelection, Always, "R10"),
    (
        CTRL,
        Letter("c", "KeyC"),
        CopySelection,
        SelectionOnWindows,
        "R10",
    ),
    (
        SHIFT,
        Logical("PageUp"),
        TabKey::Scroll(Motion::PageUp),
        PrimaryScreen,
        "R5",
    ),
    (
        SHIFT,
        Logical("PageDown"),
        TabKey::Scroll(Motion::PageDown),
        PrimaryScreen,
        "R5",
    ),
    (
        BOTH,
        Logical("ArrowUp"),
        TabKey::Scroll(Motion::Lines(1)),
        PrimaryScreen,
        "R5",
    ),
    (
        BOTH,
        Logical("ArrowDown"),
        TabKey::Scroll(Motion::Lines(-1)),
        PrimaryScreen,
        "R5",
    ),
    (
        BOTH,
        Logical("Home"),
        TabKey::Scroll(Motion::Top),
        PrimaryScreen,
        "R5",
    ),
    (
        BOTH,
        Logical("End"),
        TabKey::Scroll(Motion::Bottom),
        PrimaryScreen,
        "R5",
    ),
    (BOTH, Letter("f", "KeyF"), Consumed, Always, "R11"),
    (BOTH, Letter("t", "KeyT"), Consumed, Always, "R12"),
    (CTRL, Logical("="), Consumed, Always, "R13"),
    (CTRL, Logical("-"), Consumed, Always, "R13"),
    (CTRL, Logical("0"), Consumed, Always, "R13"),
];

/// Only Windows Ctrl+C needs to query the live selection. Other shortcuts
/// need neither a terminal lock nor the contents of the selection.
pub fn route_tab_key(key: &Stroke, ctx: KeyContext, has_selection: impl Fn() -> bool) -> TabKey {
    if ctx.shown && ctx.page {
        return TabKey::Page;
    }
    if ctx.shown && ctx.tab_front && ctx.exclusive {
        return TabKey::Program;
    }
    let own = OWN_KEYS
        .iter()
        .find_map(|(mods, position, action, scope, _)| {
            if key.mods != *mods || key.logical == "Process" || !position.matches(key) {
                return None;
            }
            let matches = match scope {
                Always => true,
                OnWindows => ctx.platform == Platform::Windows,
                SelectionOnWindows => ctx.platform == Platform::Windows && has_selection(),
                PrimaryScreen => !ctx.alternate,
            };
            matches.then_some(*action)
        });
    let once = |action| {
        if key.pressed && !key.repeat {
            action
        } else {
            Consumed
        }
    };
    if own == Some(Toggle) && (!ctx.shown || ctx.tab_exists || !ctx.exclusive) {
        return once(Toggle);
    }
    if !ctx.shown {
        return Consumed;
    }
    if ctx.tab_exists && own == Some(Switch) {
        return once(Switch);
    }
    if ctx.confirm_close && !ctx.exclusive && own == Some(Close) {
        return once(Close);
    }
    if !ctx.exclusive && own == Some(TabKey::ResetScene) {
        return once(TabKey::ResetScene);
    }
    if !ctx.tab_front {
        return TabKey::Root;
    }
    own.map_or(TabKey::Program, once)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_term::{Config, Term};

    fn key(code: &str, logical: &str, mods: ModifiersState) -> Stroke {
        Stroke {
            code: code.into(),
            logical: logical.into(),
            text: (logical.chars().count() == 1).then(|| logical.into()),
            scan: None,
            pressed: true,
            repeat: false,
            mods,
            altgr: false,
            caps: false,
            numlock: None,
        }
    }

    fn tab(platform: Platform) -> KeyContext {
        KeyContext {
            platform,
            shown: true,
            tab_exists: true,
            tab_front: true,
            page: false,
            exclusive: false,
            alternate: false,
            confirm_close: false,
        }
    }

    #[test]
    fn scene_reset_cannot_repeat_or_steal_ctrl_zero_process_or_exclusive_keys() {
        let tab = tab(Platform::Windows);
        for ctx in [
            tab,
            KeyContext {
                tab_front: false,
                ..tab
            },
        ] {
            let route = |k: &Stroke, context| route_tab_key(k, context, || false);
            let mut reset = key("Digit0", ")", BOTH);
            let fallback = if ctx.tab_front {
                TabKey::Program
            } else {
                TabKey::Root
            };
            assert_eq!(route(&reset, ctx), TabKey::ResetScene);
            assert_eq!(
                route(
                    &reset,
                    KeyContext {
                        exclusive: true,
                        ..ctx
                    }
                ),
                fallback
            );
            assert_eq!(
                route(&reset, KeyContext { page: true, ..ctx }),
                TabKey::Page
            );
            assert_eq!(route(&key("Digit0", "Process", BOTH), ctx), fallback);
            assert_ne!(route(&key("Digit0", "0", CTRL), ctx), TabKey::ResetScene);
            reset.repeat = true;
            assert_eq!(route(&reset, ctx), Consumed);
            reset.repeat = false;
            reset.pressed = false;
            assert_eq!(route(&reset, ctx), Consumed);
        }
    }

    #[test]
    fn paste_copy_and_reserved_keys_follow_the_layout_and_platform() {
        for platform in [Platform::Unix, Platform::Windows] {
            let ctx = tab(platform);
            let route =
                |code, logical, mods| route_tab_key(&key(code, logical, mods), ctx, || false);
            for (code, logical, mods, action) in [
                ("KeyV", "V", BOTH, Paste),
                ("KeyV", "м", BOTH, Paste),
                ("Period", "v", BOTH, Paste),
                ("KeyV", "k", BOTH, TabKey::Program),
                ("Insert", "Insert", SHIFT, Paste),
                ("KeyC", "C", BOTH, CopySelection),
                ("Insert", "Insert", CTRL, CopySelection),
                ("KeyC", "c", CTRL, TabKey::Program),
                ("KeyW", "W", BOTH, Close),
                ("KeyT", "T", BOTH, Consumed),
                ("KeyF", "F", BOTH, Consumed),
                ("Equal", "=", CTRL, Consumed),
                ("Minus", "-", CTRL, Consumed),
                ("Digit0", "0", CTRL, Consumed),
                ("Minus", "_", BOTH, TabKey::Program),
            ] {
                assert_eq!(route(code, logical, mods), action);
            }
            let (paste, copy) = if platform == Platform::Windows {
                (Paste, CopySelection)
            } else {
                (TabKey::Program, TabKey::Program)
            };
            assert_eq!(route("KeyV", "v", CTRL), paste);
            assert_eq!(route_tab_key(&key("KeyC", "с", CTRL), ctx, || true), copy);
            for (name, mods, motion) in [
                ("PageUp", SHIFT, Motion::PageUp),
                ("PageDown", SHIFT, Motion::PageDown),
                ("ArrowUp", BOTH, Motion::Lines(1)),
                ("ArrowDown", BOTH, Motion::Lines(-1)),
                ("Home", BOTH, Motion::Top),
                ("End", BOTH, Motion::Bottom),
            ] {
                let k = key(name, name, mods);
                assert_eq!(route_tab_key(&k, ctx, || false), TabKey::Scroll(motion));
                assert_eq!(
                    route_tab_key(
                        &k,
                        KeyContext {
                            alternate: true,
                            ..ctx
                        },
                        || false
                    ),
                    TabKey::Program
                );
            }
        }
    }

    #[test]
    fn visibility_capture_and_front_choose_the_recipient_before_the_editor() {
        let tab = tab(Platform::Windows);
        let root = KeyContext {
            tab_front: false,
            ..tab
        };
        let hidden = KeyContext {
            shown: false,
            ..tab
        };
        let route = |ctx, key: &Stroke| route_tab_key(key, ctx, || false);
        let mut toggle = key("Backquote", "dead ^", BOTH);
        let plain = key("KeyQ", "q", ModifiersState::empty());
        for ctx in [tab, root, hidden] {
            assert_eq!(route(ctx, &toggle), Toggle);
        }
        toggle.repeat = true;
        assert_eq!(route(tab, &toggle), Consumed);
        toggle.repeat = false;
        toggle.logical = "Process".into();
        assert_eq!(route(hidden, &toggle), Consumed);
        assert_eq!(route(hidden, &plain), Consumed);
        assert_eq!(route(root, &plain), TabKey::Root);
        assert_eq!(
            route(KeyContext { page: true, ..tab }, &plain),
            TabKey::Page
        );
        for mods in [CTRL, BOTH] {
            let mut switch = key("Tab", "Tab", mods);
            assert_eq!(route(root, &switch), Switch);
            assert_eq!(route(tab, &switch), Switch);
            assert_eq!(route(hidden, &switch), Consumed);
            assert_eq!(
                route(
                    KeyContext {
                        exclusive: true,
                        ..tab
                    },
                    &switch
                ),
                TabKey::Program
            );
            assert_eq!(
                route(KeyContext { page: true, ..root }, &switch),
                TabKey::Page
            );
            assert_eq!(
                route(
                    KeyContext {
                        tab_exists: false,
                        ..root
                    },
                    &switch
                ),
                TabKey::Root
            );
            switch.pressed = false;
            assert_eq!(route(root, &switch), Consumed);
        }
        let close = key("KeyW", "w", BOTH);
        assert_eq!(route(root, &close), TabKey::Root);
        assert_eq!(
            route(
                KeyContext {
                    confirm_close: true,
                    ..root
                },
                &close
            ),
            Close
        );
    }

    #[test]
    fn program_edges_use_the_emulators_single_encoder() {
        let ctx = tab(Platform::Unix);
        let mods = ModifiersState::empty();
        let mut term = Term::new(Config::default());
        term.keyboard_owner(true);
        term.advance(b"\x1b=");
        let mut program = |key: Stroke| {
            assert_eq!(route_tab_key(&key, ctx, || false), TabKey::Program);
            term.pty_key(1, &key.raw())
        };
        assert_eq!(program(key("KeyV", "v", CTRL)), [0x16]);
        assert_eq!(program(key("KeyC", "c", CTRL)), [0x03]);
        assert_eq!(program(key("KeyZ", "я", CTRL)), [0x1a]);
        assert_eq!(program(key("F10", "F10", mods)), b"\x1b[21~");
        let mut alt = key("AltLeft", "Alt", ModifiersState::ALT);
        assert!(program(alt).is_empty());
        alt = key("AltLeft", "Alt", mods);
        alt.pressed = false;
        assert!(program(alt).is_empty());
        assert_eq!(program(key("KeyA", "a", mods)), b"a");
        let mut altgr = key("KeyQ", "@", CTRL | ModifiersState::ALT);
        altgr.altgr = true;
        assert_eq!(program(altgr), b"@");
        let mut digit = key("Numpad1", "1", mods);
        digit.numlock = Some(true);
        assert_eq!(program(digit), b"1");
        let mut end = key("Numpad1", "End", mods);
        end.numlock = Some(false);
        assert_eq!(program(end), b"\x1b[F");
        let mut repeat = key("KeyA", "a", mods);
        repeat.repeat = true;
        assert_eq!(program(repeat), b"a");
        let mut up = key("KeyA", "a", mods);
        up.pressed = false;
        assert!(program(up).is_empty());
    }
}
