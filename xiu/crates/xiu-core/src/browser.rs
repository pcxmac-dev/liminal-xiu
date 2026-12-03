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
/// Text is taken only from a `beforeinput` that can be cancelled (0.22.3). The text of one that
/// cannot (some on-screen keyboards' insertText) gets into the textarea whatever Xiu does, and
/// since 0.22.3 an insertion found there at `input` is typed (`after_input`): taken here as well,
/// it would be typed twice, so it is left to `input`. (0.22.2 typed it here, once, and emptied the
/// textarea at `input` without reading it.)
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

/// What the textarea holds at an `input` (or `change`) event that is to be typed (0.22.3): an
/// insertion Xiu did not take at `beforeinput`. A script that sets the field's value and sends a
/// plain `input` event (an automated browser's form fill: `input_type` None, as the event is no
/// InputEvent), a `beforeinput` that could not be cancelled, an insertion Xiu does not take at
/// `beforeinput` (insertFromPaste where no `paste` event came first, insertFromYank). `value` is
/// what the textarea holds less what Xiu took at a `beforeinput` or `paste` of the same task
/// (`Textarea::on` takes that off), and the textarea is emptied after every such event.
///
/// Not typed: anything while an input method composes (`composing`: the event's isComposing, or
/// Xiu's own note that a composition started and has not ended, as `Textarea` keeps it; its text
/// comes at `compositionend`, and WebKit's last `input` of a composition can come before that);
/// the composition's own input types; a replacement (an autocorrection: its word was typed
/// already); line ends and deletions (keys, taken at `beforeinput`); undo, redo and formatting.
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

/// What came from the textarea, for the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Key(Key),
    /// Text that came all at once: typed, each line end entering its line.
    Text(String),
    /// An input method's composition so far (empty: none).
    Preedit(String),
}

/// One of the textarea's events as plain values (0.22.3): the page's event read in xiu-app's
/// web_input.rs, every one of them as a DOM `Event` first, so what Xiu does about it is decided
/// here (`Textarea::on`) and tested without a browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextareaEvent<'a> {
    /// A `keydown`: KeyboardEvent.key, keyCode, isComposing and the modifiers.
    Keydown {
        key: &'a str,
        key_code: u32,
        is_composing: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    },
    /// A `beforeinput`: its inputType, data, and whether it can be cancelled.
    BeforeInput {
        input_type: &'a str,
        data: Option<&'a str>,
        cancelable: bool,
    },
    /// A `paste`, with the clipboard's text.
    Paste(&'a str),
    CompositionStart,
    /// A `compositionupdate`, with the composition so far.
    CompositionUpdate(&'a str),
    /// A `compositionend`, with the composed text.
    CompositionEnd(&'a str),
    /// An `input` or `change` event. `input_event` is what an InputEvent says (its inputType and
    /// isComposing); None for an event that is no InputEvent (a script's plain `input` or
    /// `change`). `value` is what the textarea holds.
    Input {
        input_event: Option<(&'a str, bool)>,
        value: &'a str,
    },
    /// The textarea lost the focus (`blur`).
    Blur,
    /// The page's task in which take number `n` was made has ended: a timeout of 0 Xiu set at the
    /// take (`Reaction::end_of_task`).
    TaskEnd(u64),
}

/// What Xiu does about one of the textarea's events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    /// The event's default action is prevented.
    pub prevent_default: bool,
    /// For the shell, oldest first.
    pub typed: Vec<Typed>,
    /// The textarea is emptied.
    pub clear: bool,
    /// A take was made: send `TaskEnd` with this number once the page's current task has ended.
    pub end_of_task: Option<u64>,
}

/// What Xiu keeps between its textarea's events (0.22.3): whether an input method composes, and
/// the text it took at a `beforeinput` or a `paste` until the page's task ends.
///
/// A take makes "typed once" hold by construction: the `input` that follows a `beforeinput` comes
/// in the same task, so if the taken text got into the textarea all the same (a browser or input
/// method that inserts it although its default was prevented, or a script that sets the value and
/// sends `input` whatever defaultPrevented says), it is taken off what is read there. An `input`
/// in a later task is no follow-up of the take, and reads the textarea whole.
///
/// The composing flag goes up at `compositionstart` (or an update) and down at `compositionend`;
/// so a composition that ends with no `compositionend` here (the focus moved, the input method
/// dropped it) never holds input up for good, it also goes down at a `blur`, at a `keydown` no
/// input method had (isComposing false, keyCode not 229, key not "Process"), and at an `input` that
/// no input method sends (isComposing false and a type no input method uses, or no InputEvent at
/// all: a script's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Textarea {
    composing: bool,
    taken: Option<(u64, String)>,
    takes: u64,
}

/// The input types an input method's own `input` events carry, WebKit's last one of a
/// composition among them (it comes before `compositionend`, isComposing false): while the
/// composing flag is up, an `input` of one of these is the composition's.
fn an_input_methods(input_type: &str) -> bool {
    matches!(
        input_type,
        "insertText"
            | "insertCompositionText"
            | "insertFromComposition"
            | "deleteCompositionText"
            | "deleteByComposition"
    )
}

impl Textarea {
    /// Whether an input method composes, as far as Xiu knows.
    pub fn composing(&self) -> bool {
        self.composing
    }

    /// Notes `text` as taken in this task; the take's number.
    fn take(&mut self, text: &str) -> u64 {
        self.takes = self.takes.wrapping_add(1);
        self.taken = Some((self.takes, text.to_string()));
        self.takes
    }

    /// Text taken at once: typed, its default prevented, the take noted until the task ends.
    fn taken_text(&mut self, text: String) -> Reaction {
        let n = self.take(&text);
        Reaction {
            prevent_default: true,
            typed: vec![Typed::Text(text)],
            end_of_task: Some(n),
            ..Reaction::default()
        }
    }

    /// What Xiu does about `event`.
    pub fn on(&mut self, event: TextareaEvent) -> Reaction {
        match event {
            TextareaEvent::Keydown {
                key,
                key_code,
                is_composing,
                ctrl,
                alt,
                meta,
            } => {
                if !is_composing && key_code != IME_KEY_CODE && key != "Process" {
                    // a key no input method had: whatever the flag says, nothing composes
                    self.composing = false;
                }
                self.taken = None;
                match keydown(key, key_code, is_composing, ctrl, alt, meta) {
                    Some(Keydown::Key(key)) => Reaction {
                        prevent_default: true,
                        typed: vec![Typed::Key(key)],
                        ..Reaction::default()
                    },
                    Some(Keydown::Keep) => Reaction {
                        prevent_default: true,
                        ..Reaction::default()
                    },
                    None => Reaction::default(),
                }
            }
            TextareaEvent::BeforeInput {
                input_type,
                data,
                cancelable,
            } => match before_input(input_type, data, cancelable) {
                Some(Input::Text(text)) => self.taken_text(text),
                Some(Input::Key(key)) => Reaction {
                    prevent_default: true,
                    typed: vec![Typed::Key(key)],
                    ..Reaction::default()
                },
                Some(Input::Drop) => Reaction {
                    prevent_default: true,
                    ..Reaction::default()
                },
                None => Reaction::default(),
            },
            TextareaEvent::Paste("") => Reaction {
                prevent_default: true,
                ..Reaction::default()
            },
            TextareaEvent::Paste(text) => self.taken_text(text.to_string()),
            TextareaEvent::CompositionStart => {
                self.composing = true;
                Reaction::default()
            }
            TextareaEvent::CompositionUpdate(text) => {
                self.composing = true;
                Reaction {
                    typed: vec![Typed::Preedit(text.to_string())],
                    ..Reaction::default()
                }
            }
            TextareaEvent::CompositionEnd(text) => {
                self.composing = false;
                let mut typed = vec![Typed::Preedit(String::new())];
                if !text.is_empty() {
                    typed.push(Typed::Text(text.to_string()));
                }
                Reaction {
                    typed,
                    clear: true,
                    ..Reaction::default()
                }
            }
            TextareaEvent::Input { input_event, value } => {
                let (input_type, is_composing) = match input_event {
                    Some((input_type, is_composing)) => (Some(input_type), is_composing),
                    None => (None, false),
                };
                if !is_composing && !input_type.is_some_and(an_input_methods) {
                    // an input no input method sends: whatever the flag says, nothing composes
                    self.composing = false;
                }
                let composing = is_composing || self.composing;
                // what was taken in this task is not typed again, if it got there all the same
                let value = match self.taken.take() {
                    Some((_, taken)) => value.strip_prefix(taken.as_str()).unwrap_or(value),
                    None => value,
                };
                Reaction {
                    typed: after_input(input_type, value, composing)
                        .map(Typed::Text)
                        .into_iter()
                        .collect(),
                    // a composition's text stays in the textarea until compositionend
                    clear: !composing,
                    ..Reaction::default()
                }
            }
            TextareaEvent::Blur => {
                let was = std::mem::take(&mut self.composing);
                self.taken = None;
                Reaction {
                    // a composition left with no compositionend shows nothing at the cursor
                    typed: if was {
                        vec![Typed::Preedit(String::new())]
                    } else {
                        Vec::new()
                    },
                    clear: true,
                    ..Reaction::default()
                }
            }
            TextareaEvent::TaskEnd(n) => {
                if self.taken.as_ref().is_some_and(|(m, _)| *m == n) {
                    self.taken = None;
                }
                Reaction::default()
            }
        }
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
        // its text gets into the textarea whatever Xiu does; 0.22.3 types an insertion found
        // there at input, so it is not taken here too (that would type it twice)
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
        // an empty textarea types nothing
        assert_eq!(after_input(None, "", false), None);
        assert_eq!(after_input(Some("insertText"), "", false), None);
    }

    #[test]
    fn a_composition_line_ends_and_a_replacement_are_never_typed_at_input() {
        // while composing (the event says so, or Textarea's flag: compositionstart, no end yet)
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

    // the textarea's events through Textarea::on, the function web_input.rs runs for every one

    fn input<'a>(input_type: &'a str, is_composing: bool, value: &'a str) -> TextareaEvent<'a> {
        TextareaEvent::Input {
            input_event: Some((input_type, is_composing)),
            value,
        }
    }

    fn plain_input(value: &str) -> TextareaEvent<'_> {
        TextareaEvent::Input {
            input_event: None,
            value,
        }
    }

    fn key(key: &str, key_code: u32, is_composing: bool) -> TextareaEvent<'_> {
        TextareaEvent::Keydown {
            key,
            key_code,
            is_composing,
            ctrl: false,
            alt: false,
            meta: false,
        }
    }

    fn insert_text(data: &str, cancelable: bool) -> TextareaEvent<'_> {
        TextareaEvent::BeforeInput {
            input_type: "insertText",
            data: Some(data),
            cancelable,
        }
    }

    fn text(t: &str) -> Vec<Typed> {
        vec![Typed::Text(t.into())]
    }

    #[test]
    fn a_plain_input_event_from_a_script_is_typed() {
        // a form fill: the value set, then an Event that is no InputEvent
        let mut area = Textarea::default();
        let r = area.on(plain_input("修 inserted\nls"));
        assert_eq!(r.typed, text("修 inserted\nls"));
        assert!(r.clear && !r.prevent_default);
        // the same text from an InputEvent of insertFromPaste (no paste event first)
        assert_eq!(
            area.on(input("insertFromPaste", false, "p")).typed,
            text("p")
        );
    }

    #[test]
    fn text_taken_at_beforeinput_is_not_typed_again_at_its_input() {
        let mut area = Textarea::default();
        let r = area.on(insert_text("a", true));
        assert_eq!(r.typed, text("a"));
        assert!(r.prevent_default);
        let n = r.end_of_task.expect("a take ends with its task");
        // the text got into the textarea all the same (a quirk, or a script that ignores
        // defaultPrevented): the input of the same task types nothing of it
        let r = area.on(input("insertText", false, "a"));
        assert_eq!(r.typed, Vec::new());
        assert!(r.clear);
        // only what was not taken is typed
        area.on(TextareaEvent::TaskEnd(n));
        area.on(insert_text("b", true));
        assert_eq!(area.on(plain_input("bc")).typed, text("c"));
    }

    #[test]
    fn a_paste_taken_is_not_typed_again_at_its_input() {
        let mut area = Textarea::default();
        let r = area.on(TextareaEvent::Paste("pasted"));
        assert_eq!(r.typed, text("pasted"));
        assert!(r.prevent_default && r.end_of_task.is_some());
        assert_eq!(
            area.on(input("insertFromPaste", false, "pasted")).typed,
            Vec::new()
        );
        // an empty clipboard: prevented, nothing typed, nothing taken
        let r = area.on(TextareaEvent::Paste(""));
        assert!(r.prevent_default && r.typed.is_empty() && r.end_of_task.is_none());
    }

    #[test]
    fn a_take_lasts_its_task_only() {
        let mut area = Textarea::default();
        let first = area.on(insert_text("l", true)).end_of_task.unwrap();
        area.on(TextareaEvent::TaskEnd(first));
        // a later form fill that starts with the same text is typed whole
        assert_eq!(area.on(plain_input("ls")).typed, text("ls"));
        // the end of an older task does not drop a newer take
        let older = area.on(insert_text("x", true)).end_of_task.unwrap();
        area.on(TextareaEvent::TaskEnd(older));
        let newer = area.on(insert_text("y", true)).end_of_task.unwrap();
        assert_ne!(older, newer);
        area.on(TextareaEvent::TaskEnd(older));
        assert_eq!(area.on(input("insertText", false, "y")).typed, Vec::new());
        // a keydown and a blur drop a take too
        area.on(insert_text("k", true));
        area.on(key("Shift", 16, false));
        assert_eq!(area.on(plain_input("k")).typed, text("k"));
        area.on(insert_text("b", true));
        area.on(TextareaEvent::Blur);
        assert_eq!(area.on(plain_input("b")).typed, text("b"));
    }

    #[test]
    fn text_of_a_beforeinput_that_cannot_be_cancelled_is_typed_once_at_input() {
        let mut area = Textarea::default();
        let r = area.on(insert_text("a", false));
        assert_eq!(r, Reaction::default());
        let r = area.on(input("insertText", false, "a"));
        assert_eq!(r.typed, text("a"));
        assert!(r.clear);
    }

    #[test]
    fn the_composing_flag_holds_the_compositions_own_input() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart);
        assert_eq!(
            area.on(TextareaEvent::CompositionUpdate("し")).typed,
            vec![Typed::Preedit("し".into())]
        );
        // Chrome's: isComposing true; neither typed nor cleared
        let r = area.on(input("insertCompositionText", true, "し"));
        assert!(r.typed.is_empty() && !r.clear);
        // WebKit's last input of a composition, before compositionend, with isComposing false
        // and a type an input method uses: the flag holds it (typed at compositionend)
        let r = area.on(input("insertText", false, "修"));
        assert!(r.typed.is_empty() && !r.clear);
        assert!(area.composing());
        let r = area.on(TextareaEvent::CompositionEnd("修"));
        assert_eq!(
            r.typed,
            vec![Typed::Preedit(String::new()), Typed::Text("修".into())]
        );
        assert!(r.clear && !area.composing());
        // once it ended, the same input is typed
        assert_eq!(area.on(input("insertText", false, "a")).typed, text("a"));
    }

    #[test]
    fn a_blur_lets_go_of_a_composition_with_no_end() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart);
        area.on(TextareaEvent::CompositionUpdate("し"));
        let r = area.on(TextareaEvent::Blur);
        assert_eq!(r.typed, vec![Typed::Preedit(String::new())]);
        assert!(r.clear && !area.composing());
        // what comes next is read again: an on-screen keyboard's insertText that cannot be
        // cancelled
        area.on(insert_text("a", false));
        assert_eq!(area.on(input("insertText", false, "a")).typed, text("a"));
        // a blur with nothing composing shows nothing new
        assert_eq!(area.on(TextareaEvent::Blur).typed, Vec::new());
    }

    #[test]
    fn a_key_no_input_method_had_lets_go_of_the_flag() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart);
        // an input method's keys keep it
        area.on(key("Process", 229, false));
        area.on(key("Enter", 13, true));
        area.on(key("a", 229, false));
        assert!(area.composing());
        // a key it did not have: no composition is going on
        assert_eq!(area.on(key("a", 65, false)), Reaction::default());
        assert!(!area.composing());
        area.on(insert_text("a", false));
        assert_eq!(area.on(input("insertText", false, "a")).typed, text("a"));
    }

    #[test]
    fn an_input_no_input_method_sends_lets_go_of_the_flag() {
        for event in [
            plain_input("ls"),
            input("insertFromPaste", false, "ls"),
            input("insertFromYank", false, "ls"),
        ] {
            let mut area = Textarea::default();
            area.on(TextareaEvent::CompositionStart);
            let r = area.on(event.clone());
            assert_eq!(r.typed, text("ls"), "{event:?}");
            assert!(r.clear && !area.composing(), "{event:?}");
        }
        // a composition's own inputs keep it
        for event in [
            input("insertCompositionText", true, "し"),
            input("insertFromComposition", false, "し"),
            input("deleteCompositionText", false, ""),
            input("insertFromPaste", true, "し"),
        ] {
            let mut area = Textarea::default();
            area.on(TextareaEvent::CompositionStart);
            area.on(event.clone());
            assert!(area.composing(), "{event:?}");
        }
    }

    #[test]
    fn keys_and_line_ends_through_the_textarea() {
        let mut area = Textarea::default();
        let r = area.on(key("Enter", 13, false));
        assert_eq!(r.typed, vec![Typed::Key(Key::Enter)]);
        assert!(r.prevent_default);
        let r = area.on(key("Tab", 9, false));
        assert!(r.prevent_default && r.typed.is_empty());
        assert_eq!(area.on(key("a", 65, false)), Reaction::default());
        let r = area.on(TextareaEvent::BeforeInput {
            input_type: "insertLineBreak",
            data: None,
            cancelable: true,
        });
        assert_eq!(r.typed, vec![Typed::Key(Key::Enter)]);
        assert!(r.prevent_default && r.end_of_task.is_none());
        let r = area.on(TextareaEvent::BeforeInput {
            input_type: "insertReplacementText",
            data: Some("word"),
            cancelable: true,
        });
        assert!(r.prevent_default && r.typed.is_empty());
    }
}
