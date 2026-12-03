//! What the page's own text input means to the shell (0.22.1): in a browser Xiu types into a
//! hidden textarea of its own, which gets the keyboard, pastes, an input method's composition and
//! text inserted by other means (a browser's insertText); its events are read in Rust (xiu-app's
//! web.rs) and turned into the shell's keys here, so they are tested without a browser.
//!
//! A key that types text is left to the browser, which inserts it (a `beforeinput` of
//! `insertText`): read there, it is typed once. The keys that type nothing (Enter, Backspace,
//! Delete, the arrows, Home, End, PageUp, PageDown) are taken at `keydown` and their default
//! action prevented, so no `beforeinput` follows them; while an input method composes, keys are
//! its own: `isComposing`, or keyCode 229 (WebKit, Safari and every iOS browser, sends the key
//! that ends a composition after `compositionend`, with isComposing false and only 229 to say
//! the input method had it). Tab is kept in Xiu, as a terminal keeps it (0.22.2): its default
//! would move the focus off the page.

use crate::shell::Key;

/// The keyCode an input method's keys carry.
pub const IME_KEY_CODE: u32 = 229;

/// What a `keydown` is to Xiu, when it is Xiu's at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keydown {
    /// The shell's key; the default is prevented.
    Key(Key),
    /// Nothing for the shell, and the default prevented all the same (Tab).
    Keep,
}

/// What a `keydown` does: the shell's key for one that types nothing, Tab kept, or none (the
/// browser's own, to insert text, paste, or compose). `key` is KeyboardEvent.key, `key_code` its
/// keyCode.
pub fn keydown(
    key: &str,
    key_code: u32,
    composing: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
) -> Option<Keydown> {
    if composing || key_code == IME_KEY_CODE || key == "Process" {
        return None;
    }
    if key == "Tab" {
        return (!(ctrl || alt || meta)).then_some(Keydown::Keep);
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
    Some(Keydown::Key(named))
}

/// What a `beforeinput` brings to the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Text to type, its line ends entering lines (Shell::paste).
    Text(String),
    /// A key, for input that comes without a keydown (an on-screen keyboard).
    Key(Key),
    /// Taken and dropped: what would replace text the textarea does not hold (Xiu keeps it
    /// empty, so a replacement's range means nothing there and its text would be typed twice).
    Drop,
}

/// What a `beforeinput` of `input_type` with `data` brings, and whether it is taken (its default
/// action then prevented, so the textarea stays empty). A composition's text is not taken here:
/// it comes with the composition's own events. A paste is read from its `paste` event.
///
/// Text is taken only from a `beforeinput` that can be cancelled (0.22.3): one that cannot (some
/// on-screen keyboards' insertText) puts its text in the textarea whatever Xiu does, so it is read
/// from there at `input` (`after_input`) and typed once, not here and there both.
pub fn before_input(input_type: &str, data: Option<&str>, cancelable: bool) -> Option<Input> {
    match input_type {
        "insertReplacementText" => Some(Input::Drop),
        "insertText" | "insertFromDrop" if cancelable => data
            .filter(|d| !d.is_empty())
            .map(|d| Input::Text(d.to_string())),
        "insertLineBreak" | "insertParagraph" => Some(Input::Key(Key::Enter)),
        "deleteContentBackward" => Some(Input::Key(Key::Backspace)),
        "deleteContentForward" => Some(Input::Key(Key::Delete)),
        _ => None,
    }
}

/// What the textarea holds at an `input` (or `change`) event that is to be typed (0.22.3): text
/// that got there with no `beforeinput` Xiu took. A script that sets the field's value and sends
/// a plain `input` event (an automated browser's form fill: `input_type` None, as the event is no
/// InputEvent), a `beforeinput` that could not be cancelled, an insertion Xiu does not take at
/// `beforeinput` (insertFromPaste where no `paste` event came first, insertFromYank). The textarea
/// is emptied after every such event whatever this says, so nothing is ever typed twice from it.
///
/// Not typed: anything while an input method composes (`composing`: the event's isComposing, or
/// Xiu's own note that a composition started and has not ended; its text comes at
/// `compositionend`, and WebKit's last `input` of a composition can come before that); the
/// composition's own input types; a replacement (an autocorrection: its word was typed already);
/// line ends and deletions (keys, taken at `beforeinput`); undo, redo and formatting.
pub fn after_input(input_type: Option<&str>, value: &str, composing: bool) -> Option<String> {
    if composing || value.is_empty() {
        return None;
    }
    let typed = match input_type {
        None | Some("") => true,
        Some(
            "insertReplacementText"
            | "insertCompositionText"
            | "insertFromComposition"
            | "insertLineBreak"
            | "insertParagraph",
        ) => false,
        Some(other) => other.starts_with("insert"),
    };
    typed.then(|| value.to_string())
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
            assert_eq!(
                keydown(dom, 0, false, false, false, false),
                Some(Keydown::Key(key)),
                "{dom}"
            );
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
            "Unidentified",
        ] {
            assert_eq!(keydown(dom, 65, false, false, false, false), None, "{dom}");
        }
        // Ctrl+V (a paste) and Ctrl with an arrow are the browser's
        assert_eq!(keydown("v", 86, false, true, false, false), None);
        assert_eq!(keydown("ArrowLeft", 37, false, true, false, false), None);
        assert_eq!(keydown("Home", 36, false, false, false, true), None);
    }

    #[test]
    fn while_composing_every_key_is_the_input_methods() {
        assert_eq!(keydown("Enter", 13, true, false, false, false), None);
        assert_eq!(keydown("Process", 229, false, false, false, false), None);
        assert_eq!(keydown("Backspace", 8, true, false, false, false), None);
        // WebKit: the key that ends a composition, after compositionend, says only 229
        assert_eq!(keydown("Enter", 229, false, false, false, false), None);
        assert_eq!(keydown("Backspace", 229, false, false, false, false), None);
    }

    #[test]
    fn tab_stays_in_xiu_unless_a_modifier_makes_it_the_browsers() {
        assert_eq!(
            keydown("Tab", 9, false, false, false, false),
            Some(Keydown::Keep)
        );
        assert_eq!(keydown("Tab", 9, false, true, false, false), None);
        assert_eq!(keydown("Tab", 9, false, false, true, false), None);
        assert_eq!(keydown("Tab", 229, false, false, false, false), None);
    }

    #[test]
    fn inserted_text_and_line_ends_come_from_beforeinput() {
        assert_eq!(
            before_input("insertText", Some("修 paste test"), true),
            Some(Input::Text("修 paste test".into()))
        );
        // a replacement of text the empty textarea never held is dropped, never typed twice
        assert_eq!(
            before_input("insertReplacementText", Some("x"), true),
            Some(Input::Drop)
        );
        assert_eq!(before_input("insertText", Some(""), true), None);
        assert_eq!(before_input("insertText", None, true), None);
        assert_eq!(
            before_input("insertLineBreak", None, true),
            Some(Input::Key(Key::Enter))
        );
        assert_eq!(
            before_input("insertParagraph", None, true),
            Some(Input::Key(Key::Enter))
        );
        assert_eq!(
            before_input("deleteContentBackward", None, true),
            Some(Input::Key(Key::Backspace))
        );
        assert_eq!(
            before_input("deleteContentForward", None, true),
            Some(Input::Key(Key::Delete))
        );
    }

    #[test]
    fn a_composition_and_a_paste_are_not_taken_from_beforeinput() {
        assert_eq!(
            before_input("insertCompositionText", Some("し"), true),
            None
        );
        assert_eq!(
            before_input("insertFromComposition", Some("修"), true),
            None
        );
        assert_eq!(before_input("insertFromPaste", Some("x"), true), None);
        assert_eq!(before_input("historyUndo", None, true), None);
    }

    #[test]
    fn text_from_a_beforeinput_that_cannot_be_cancelled_is_left_to_input() {
        // the browser puts it in the textarea whatever Xiu does: read there, it is typed once
        assert_eq!(before_input("insertText", Some("a"), false), None);
        assert_eq!(before_input("insertFromDrop", Some("a"), false), None);
        assert_eq!(
            after_input(Some("insertText"), "a", false),
            Some("a".into())
        );
        // keys and a replacement are still taken (the textarea is empty: nothing to undo there)
        assert_eq!(
            before_input("deleteContentBackward", None, false),
            Some(Input::Key(Key::Backspace))
        );
        assert_eq!(
            before_input("insertLineBreak", None, false),
            Some(Input::Key(Key::Enter))
        );
        assert_eq!(
            before_input("insertReplacementText", Some("x"), false),
            Some(Input::Drop)
        );
    }

    #[test]
    fn what_a_script_left_in_the_textarea_is_typed_at_input() {
        // a form fill: the value set and a plain input event (no InputEvent, so no type)
        assert_eq!(
            after_input(None, "修 inserted\nls", false),
            Some("修 inserted\nls".into())
        );
        assert_eq!(after_input(Some(""), "x", false), Some("x".into()));
        // insertions Xiu does not take at beforeinput
        assert_eq!(
            after_input(Some("insertFromPaste"), "p", false),
            Some("p".into())
        );
        assert_eq!(
            after_input(Some("insertFromYank"), "y", false),
            Some("y".into())
        );
        // an empty textarea (what Xiu took at beforeinput never got there) types nothing
        assert_eq!(after_input(None, "", false), None);
        assert_eq!(after_input(Some("insertText"), "", false), None);
    }

    #[test]
    fn a_composition_line_ends_and_a_replacement_are_never_typed_at_input() {
        // while composing (the event says so, or Xiu saw compositionstart and no end yet)
        assert_eq!(after_input(None, "し", true), None);
        assert_eq!(after_input(Some("insertText"), "し", true), None);
        // WebKit's last input of a composition, before compositionend, isComposing false
        assert_eq!(
            after_input(Some("insertFromComposition"), "修", false),
            None
        );
        assert_eq!(
            after_input(Some("insertCompositionText"), "修", false),
            None
        );
        // an autocorrection's word was typed already; line ends and deletions are keys
        assert_eq!(
            after_input(Some("insertReplacementText"), "word", false),
            None
        );
        assert_eq!(after_input(Some("insertLineBreak"), "\n", false), None);
        assert_eq!(after_input(Some("insertParagraph"), "\n", false), None);
        assert_eq!(after_input(Some("deleteContentBackward"), "a", false), None);
        assert_eq!(after_input(Some("historyUndo"), "a", false), None);
        assert_eq!(after_input(Some("formatBold"), "a", false), None);
    }
}
