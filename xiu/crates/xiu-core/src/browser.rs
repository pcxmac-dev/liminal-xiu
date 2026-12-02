//! What the page's own text input means to the shell (0.22.1): in a browser Xiu types into a
//! hidden textarea of its own, which gets the keyboard, pastes, an input method's composition and
//! text inserted by other means (a browser's insertText); its events are read in Rust (xiu-app's
//! web.rs) and turned into the shell's keys here, so they are tested without a browser.
//!
//! A key that types text is left to the browser, which inserts it (a `beforeinput` of
//! `insertText`): read there, it is typed once. The keys that type nothing (Enter, Backspace,
//! Delete, the arrows, Home, End, PageUp, PageDown) are taken at `keydown` and their default
//! action prevented, so no `beforeinput` follows them; while an input method composes, keys are
//! its own.

use crate::shell::Key;

/// What a `keydown` does: the shell's key for one that types nothing, or none (the browser's
/// own, to insert text, paste, or compose). `key` is KeyboardEvent.key.
pub fn keydown(key: &str, composing: bool, ctrl: bool, alt: bool, meta: bool) -> Option<Key> {
    if composing || key == "Process" {
        return None;
    }
    let named = match key {
        "Enter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "ArrowLeft" => Key::Left,
        "ArrowRight" => Key::Right,
        "ArrowUp" => Key::Up,
        "ArrowDown" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        _ => return None,
    };
    // Ctrl, Alt or Meta with one of these is the browser's (or the system's) shortcut
    if ctrl || alt || meta {
        return None;
    }
    Some(named)
}

/// What a `beforeinput` brings to the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Text to type, its line ends entering lines (Shell::paste).
    Text(String),
    /// A key, for input that comes without a keydown (an on-screen keyboard).
    Key(Key),
}

/// What a `beforeinput` of `input_type` with `data` brings, and whether it is taken (its default
/// action then prevented, so the textarea stays empty). A composition's text is not taken here:
/// it comes with the composition's own events. A paste is read from its `paste` event.
pub fn before_input(input_type: &str, data: Option<&str>) -> Option<Input> {
    match input_type {
        "insertText" | "insertReplacementText" | "insertFromDrop" => data
            .filter(|d| !d.is_empty())
            .map(|d| Input::Text(d.to_string())),
        "insertLineBreak" | "insertParagraph" => Some(Input::Key(Key::Enter)),
        "deleteContentBackward" => Some(Input::Key(Key::Backspace)),
        "deleteContentForward" => Some(Input::Key(Key::Delete)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_type_nothing_are_taken_at_keydown() {
        for (dom, key) in [
            ("Enter", Key::Enter),
            ("Backspace", Key::Backspace),
            ("Delete", Key::Delete),
            ("ArrowLeft", Key::Left),
            ("ArrowRight", Key::Right),
            ("ArrowUp", Key::Up),
            ("ArrowDown", Key::Down),
            ("Home", Key::Home),
            ("End", Key::End),
            ("PageUp", Key::PageUp),
            ("PageDown", Key::PageDown),
        ] {
            assert_eq!(keydown(dom, false, false, false, false), Some(key), "{dom}");
        }
    }

    #[test]
    fn keys_that_type_are_left_to_the_browser_so_they_type_once() {
        for dom in [
            "a",
            "修",
            " ",
            "Shift",
            "Control",
            "v",
            "Insert",
            "Tab",
            "Unidentified",
        ] {
            assert_eq!(keydown(dom, false, false, false, false), None, "{dom}");
        }
        // Ctrl+V (a paste) and Ctrl with an arrow are the browser's
        assert_eq!(keydown("v", false, true, false, false), None);
        assert_eq!(keydown("ArrowLeft", false, true, false, false), None);
        assert_eq!(keydown("Home", false, false, false, true), None);
    }

    #[test]
    fn while_composing_every_key_is_the_input_methods() {
        assert_eq!(keydown("Enter", true, false, false, false), None);
        assert_eq!(keydown("Process", false, false, false, false), None);
        assert_eq!(keydown("Backspace", true, false, false, false), None);
    }

    #[test]
    fn inserted_text_and_line_ends_come_from_beforeinput() {
        assert_eq!(
            before_input("insertText", Some("修 paste test")),
            Some(Input::Text("修 paste test".into()))
        );
        assert_eq!(
            before_input("insertReplacementText", Some("x")),
            Some(Input::Text("x".into()))
        );
        assert_eq!(before_input("insertText", Some("")), None);
        assert_eq!(before_input("insertText", None), None);
        assert_eq!(
            before_input("insertLineBreak", None),
            Some(Input::Key(Key::Enter))
        );
        assert_eq!(
            before_input("insertParagraph", None),
            Some(Input::Key(Key::Enter))
        );
        assert_eq!(
            before_input("deleteContentBackward", None),
            Some(Input::Key(Key::Backspace))
        );
        assert_eq!(
            before_input("deleteContentForward", None),
            Some(Input::Key(Key::Delete))
        );
    }

    #[test]
    fn a_composition_and_a_paste_are_not_taken_from_beforeinput() {
        assert_eq!(before_input("insertCompositionText", Some("し")), None);
        assert_eq!(before_input("insertFromComposition", Some("修")), None);
        assert_eq!(before_input("insertFromPaste", Some("x")), None);
        assert_eq!(before_input("historyUndo", None), None);
    }
}
