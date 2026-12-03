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

use crate::shell::{Effect, Key, Shell};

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

/// What the textarea holds at an `input` event that is to be typed (0.22.3): an insertion Xiu did
/// not take at `beforeinput`. A script that sets the field's value and sends a plain `input` event
/// (a form fill done that way: `input_type` None, as the event is no InputEvent), a `beforeinput` that could not be cancelled, an insertion Xiu does not take at
/// `beforeinput` (insertFromPaste where no `paste` event came first, insertFromYank). `value` is
/// what the textarea holds less the text of a take this `input` is the follow-up of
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
    /// The overlay's shortcut (0.22.4, [`crate::overlay::is_shortcut`]): the shell's text shown
    /// or hidden, in its place among what was typed (what came before it is typed first).
    ToggleOverlay,
}

/// Gives `shell` what came from the textarea, oldest first (the overlay's shortcut in its place:
/// what came after it while the text is hidden reaches nothing); `seen` is told of each, before
/// the shell gets it. Whether anything changed what the shell shows.
pub fn give(
    typed: impl IntoIterator<Item = Typed>,
    shell: &mut Shell,
    mut seen: impl FnMut(&Typed),
) -> bool {
    let mut changed = false;
    for t in typed {
        seen(&t);
        let effect = match t {
            Typed::Key(key) => shell.key(key),
            Typed::Text(text) => shell.paste(&text),
            Typed::Preedit(text) => shell.set_preedit(&text),
            Typed::ToggleOverlay => shell.toggle_overlay(),
        };
        changed |= effect != Effect::None;
    }
    changed
}

/// A click or a tap on the overlay's circle in a browser (0.22.4, the review's race): the
/// overlay is toggled behind what the textarea queued before it. A page's keys and text wait in
/// the queue for the next frame while the pointer's events come at once, so a toggle that went
/// first would give a key typed while the text was hidden to the shell the click shows again,
/// and drop one typed just before a click that hides it. What was queued is given first, then
/// the toggle, as natively, where every event comes in its order.
pub fn give_then_toggle(
    queued: impl IntoIterator<Item = Typed>,
    shell: &mut Shell,
    seen: impl FnMut(&Typed),
) -> bool {
    give(
        queued
            .into_iter()
            .chain(std::iter::once(Typed::ToggleOverlay)),
        shell,
        seen,
    )
}

/// One of the textarea's events as plain values (0.22.3): the page's event read in xiu-app's
/// web_input.rs, every one of them as a DOM `Event` first, so what Xiu does about it is decided
/// here (`Textarea::on`) and tested without a browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextareaEvent<'a> {
    /// A `keydown`: KeyboardEvent.key, its code (the physical key, for the overlay's shortcut),
    /// keyCode, isComposing, whether it repeats (a key held) and the modifiers; `value` is what
    /// the textarea holds.
    Keydown {
        key: &'a str,
        code: &'a str,
        key_code: u32,
        is_composing: bool,
        repeat: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
        value: &'a str,
    },
    /// A `beforeinput`: its inputType, data, whether it can be cancelled, and what the textarea
    /// holds.
    BeforeInput {
        input_type: &'a str,
        data: Option<&'a str>,
        cancelable: bool,
        value: &'a str,
    },
    /// A `paste`: the clipboard's text, and what the textarea holds.
    Paste { text: &'a str, value: &'a str },
    /// A `compositionstart`, with what the textarea holds as the composition starts.
    CompositionStart(&'a str),
    /// A `compositionupdate`, with the composition so far.
    CompositionUpdate(&'a str),
    /// A `compositionend`, with the composed text.
    CompositionEnd(&'a str),
    /// An `input` event. `input_event` is what an InputEvent says; None for an event that is no
    /// InputEvent (a script's plain `input`). `value` is what the textarea holds.
    Input {
        input_event: Option<InputInfo<'a>>,
        value: &'a str,
    },
    /// A `change` event. A browser sends its own when the focus leaves a field whose value changed
    /// (a composition's text still in the textarea, say), so it is nobody's input: Xiu does
    /// nothing at it. Text a script left with only a `change` is typed at the next event that
    /// reads the textarea, before what that event brings (see `Textarea`).
    Change,
    /// The textarea lost the focus (`blur`); `value` is what it holds.
    Blur(&'a str),
    /// The 0 ms timer Xiu set at take number `n` has run (`Reaction::end_of_task`).
    TaskEnd(u64),
}

/// What an `input` event that is an InputEvent says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputInfo<'a> {
    pub input_type: &'a str,
    pub data: Option<&'a str>,
    pub is_composing: bool,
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
    /// A take was made: send `TaskEnd` with this number from a 0 ms timer.
    pub end_of_task: Option<u64>,
}

/// Text Xiu took (typed at once, its default prevented), and the input type of the `input` that
/// would follow it if the text got into the textarea all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Take {
    n: u64,
    text: String,
    follow: &'static str,
}

/// What Xiu keeps between its textarea's events (0.22.3): whether an input method composes, what it
/// shows of a composition, text held while one may be going on, and the text it took at a
/// `beforeinput` or a `paste`.
///
/// **Typed once.** Taken text is typed at once and its default prevented; if it got into the
/// textarea all the same (a browser's or an input method's quirk, or a script that sets the value
/// and sends `input` whatever defaultPrevented says), it is taken off the textarea's value at the
/// `input` that follows. The take is matched by sequence: only an InputEvent of the take's own
/// type that comes right after it (insertText after an insertText, with the same data;
/// insertFromPaste after a paste) is its follow-up. Every other event drops it, but for three that
/// may come between a take and its follow-up: a `change`, a paste's own `beforeinput`, and the
/// timer of another take. So a script's plain `input` (a form fill) is never cut, however late
/// the take's timer runs. The take is also dropped when a 0 ms timer set at it runs (`TaskEnd`);
/// that timer can run long after the take (a busy page runs it late, and so does a hidden one
/// whose timers the browser throttles), which is why the sequence decides first. While the
/// composing flag is up, a take's text that got into the textarea all the same may be held and
/// typed again (not seen in a browser: the quirk is a guard).
///
/// **Text left in the textarea** that no event typed (a script that sets the value and sends only
/// `change`, or nothing) is typed at the next event that reads the textarea, before what that
/// event brings: a key no input method had, a `beforeinput` or `paste` Xiu takes (while nothing
/// composes), an `input`, the start of a composition, or a blur. At a composition's start the
/// textarea is not emptied (that would upset the input method): what was typed there is noted as
/// its head and read past until the textarea is next emptied. An input method's text that comes
/// with no `compositionstart` (the flag let go at a blur while the engine still composes) is not
/// read past: it is typed at its `compositionend` only, and text left in front of it is lost.
///
/// **The composing flag** goes up at `compositionstart` or an update and down at `compositionend`;
/// so a composition that ends with no `compositionend` here (the focus moved, the input method
/// dropped it) never holds input up for good, it also goes down at a `blur`, at a `keydown` no
/// input method had (isComposing false, keyCode not 229, key not "Process"), and at an `input` no
/// input method sends (isComposing false and a type no input method uses, or no InputEvent at
/// all). A `change` never moves it.
///
/// **Held text is typed.** While the flag is up, an insertText with isComposing false may be the
/// composition's own commit (WebKit sends one before `compositionend`) or text of its own (an
/// on-screen keyboard's, with the flag stuck): it is held, shown at the cursor, and left in the
/// textarea. At `compositionend` the held text is typed before the composed text (once: a held
/// text that ends with the composed text is taken as WebKit's commit of it); at the next
/// `compositionstart` it is typed before the new composition (so it cannot be taken for the new
/// one's commit); when the flag lets go (a blur, a key, an input no input method sends)
/// everything the textarea holds is typed, in order, before what came. A composition still in the
/// textarea at a blur is typed there as committed, as a browser's own field keeps it; a
/// `compositionend` for it right after the blur types nothing more. While text is held, a paste
/// or a cancelable insertText is typed at once, before the held text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Textarea {
    composing: bool,
    /// The composition so far, as its last `compositionupdate` gave it.
    preedit: String,
    /// insertText held while the flag was up, oldest first.
    held: String,
    /// What the textarea held at a composition's start, typed then and left in place.
    head: String,
    taken: Option<Take>,
    takes: u64,
    /// What a blur typed of a composition, for a `compositionend` that comes right after it.
    blur_typed: Option<String>,
}

/// The input types an input method's own `input` events carry, WebKit's last one of a
/// composition among them (it comes before `compositionend`, isComposing false): while the
/// composing flag is up, an `input` of one of these is the composition's (insertText is held).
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

/// `value` less the text of `taken`, when it starts with it.
fn less_taken<'v>(value: &'v str, taken: Option<&Take>) -> &'v str {
    match taken {
        Some(take) => value.strip_prefix(take.text.as_str()).unwrap_or(value),
        None => value,
    }
}

impl Textarea {
    /// Whether an input method composes, as far as Xiu knows.
    pub fn composing(&self) -> bool {
        self.composing
    }

    /// Text taken at once: typed, its default prevented, the take noted for the event that
    /// follows (an `input` of `follow`).
    fn taken_text(&mut self, text: String, follow: &'static str) -> Reaction {
        self.takes = self.takes.wrapping_add(1);
        self.taken = Some(Take {
            n: self.takes,
            text: text.clone(),
            follow,
        });
        Reaction {
            prevent_default: true,
            typed: vec![Typed::Text(text)],
            end_of_task: Some(self.takes),
            ..Reaction::default()
        }
    }

    /// What the shell shows at the cursor: the held text and the composition after it.
    fn shown(&self) -> Typed {
        Typed::Preedit(format!("{}{}", self.held, self.preedit))
    }

    /// Nothing composes (any more): the held text and the rest of what the textarea holds
    /// (`value`, less its head and a take's text) are typed, in order, after the cursor's
    /// composition is taken off, and the textarea emptied.
    fn let_go(&mut self, value: &str, taken: Option<&Take>) -> Reaction {
        let showing = !self.held.is_empty() || !self.preedit.is_empty();
        self.composing = false;
        self.preedit.clear();
        let held = std::mem::take(&mut self.held);
        let head = std::mem::take(&mut self.head);
        // the head (typed at the composition's start) and then the held text are in the
        // textarea, first, unless a script set its value since
        let past_head = value.strip_prefix(head.as_str()).unwrap_or(value);
        let rest = less_taken(
            past_head.strip_prefix(held.as_str()).unwrap_or(past_head),
            taken,
        );
        let pending = held + rest;
        let mut typed = Vec::new();
        if showing {
            typed.push(Typed::Preedit(String::new()));
        }
        if !pending.is_empty() {
            typed.push(Typed::Text(pending));
        }
        Reaction {
            typed,
            clear: !value.is_empty(),
            ..Reaction::default()
        }
    }

    /// A composition starts: what the textarea holds and nobody typed (the held text, then the
    /// rest: a script's value, a composition left with no end) is typed now, before it. It is left
    /// in the textarea, as emptying it now would upset the input method, and noted as the head.
    fn started(&mut self, value: &str, taken: Option<&Take>) -> Reaction {
        self.composing = true;
        let past_head = value.strip_prefix(self.head.as_str()).unwrap_or(value);
        let past_held = past_head
            .strip_prefix(self.held.as_str())
            .unwrap_or(past_head);
        let rest = less_taken(past_held, taken);
        let showing = !self.held.is_empty() || !self.preedit.is_empty();
        self.preedit.clear();
        let pending = std::mem::take(&mut self.held) + rest;
        self.head = value.to_string();
        let mut typed = Vec::new();
        if showing {
            typed.push(Typed::Preedit(String::new()));
        }
        if !pending.is_empty() {
            typed.push(Typed::Text(pending));
        }
        Reaction {
            typed,
            ..Reaction::default()
        }
    }

    /// Text left in the textarea that no event typed comes before what `reaction` types, and the
    /// textarea is emptied: at an event Xiu takes (its default prevented, so nothing of its own
    /// gets there), while nothing composes.
    fn left_first(&self, reaction: &mut Reaction, value: &str, taken: Option<&Take>) {
        if self.composing || !reaction.prevent_default {
            return;
        }
        let left = less_taken(value, taken);
        if !left.is_empty() {
            reaction.typed.insert(0, Typed::Text(left.to_string()));
        }
        if !value.is_empty() {
            reaction.clear = true;
        }
    }

    /// What Xiu does about `event`.
    pub fn on(&mut self, event: TextareaEvent) -> Reaction {
        // a take is matched by the event right after it only, and a blur's commit by the
        // compositionend right after it: each event takes them, and only those keep them
        let taken = self.taken.take();
        let blur_typed = self.blur_typed.take();
        match event {
            TextareaEvent::Keydown {
                key,
                code,
                key_code,
                is_composing,
                repeat,
                ctrl,
                shift,
                alt,
                meta,
                value,
            } => {
                let an_input_methods_key =
                    is_composing || key_code == IME_KEY_CODE || key == "Process";
                let mut reaction = if an_input_methods_key {
                    Reaction::default()
                } else {
                    // a key no input method had: nothing composes, and what the textarea still
                    // holds comes before the key
                    self.let_go(value, taken.as_ref())
                };
                if !an_input_methods_key
                    && crate::overlay::is_shortcut(code, ctrl, shift, alt, meta)
                {
                    // the overlay's shortcut: nothing of it is typed, and the browser does nothing;
                    // held down, it does not flicker (a repeat does nothing)
                    reaction.prevent_default = true;
                    if !repeat {
                        reaction.typed.push(Typed::ToggleOverlay);
                    }
                    return reaction;
                }
                match keydown(key, key_code, is_composing, ctrl, alt, meta) {
                    Some(Keydown::Key(key)) => {
                        reaction.prevent_default = true;
                        reaction.typed.push(Typed::Key(key));
                    }
                    Some(Keydown::Keep) => reaction.prevent_default = true,
                    None => {}
                }
                reaction
            }
            TextareaEvent::BeforeInput {
                input_type,
                data,
                cancelable,
                value,
            } => {
                let mut reaction = match before_input(input_type, data, cancelable) {
                    Some(Input::Text(text)) => {
                        let follow = if input_type == "insertFromDrop" {
                            "insertFromDrop"
                        } else {
                            "insertText"
                        };
                        self.taken_text(text, follow)
                    }
                    Some(Input::Key(key)) => Reaction {
                        prevent_default: true,
                        typed: vec![Typed::Key(key)],
                        ..Reaction::default()
                    },
                    Some(Input::Drop) => Reaction {
                        prevent_default: true,
                        ..Reaction::default()
                    },
                    None => {
                        // a paste's own beforeinput comes between the paste and its input
                        if input_type == "insertFromPaste" {
                            self.taken = taken.clone().filter(|t| t.follow == "insertFromPaste");
                        }
                        Reaction::default()
                    }
                };
                self.left_first(&mut reaction, value, taken.as_ref());
                reaction
            }
            TextareaEvent::Paste { text, value } => {
                let mut reaction = if text.is_empty() {
                    Reaction {
                        prevent_default: true,
                        ..Reaction::default()
                    }
                } else {
                    self.taken_text(text.to_string(), "insertFromPaste")
                };
                self.left_first(&mut reaction, value, taken.as_ref());
                reaction
            }
            TextareaEvent::CompositionStart(value) => self.started(value, taken.as_ref()),
            TextareaEvent::CompositionUpdate(text) => {
                self.composing = true;
                self.preedit = text.to_string();
                Reaction {
                    typed: vec![self.shown()],
                    ..Reaction::default()
                }
            }
            TextareaEvent::CompositionEnd(text) => {
                self.composing = false;
                self.preedit.clear();
                // the textarea is emptied: its head goes with it
                self.head.clear();
                let held = std::mem::take(&mut self.held);
                let committed = if blur_typed.is_some_and(|b| !text.is_empty() && b.contains(text))
                {
                    // the blur right before typed this composition already
                    held
                } else if held.ends_with(text) {
                    // held text first; a commit held (WebKit's) is the composed text itself
                    held
                } else {
                    held + text
                };
                let mut typed = vec![Typed::Preedit(String::new())];
                if !committed.is_empty() {
                    typed.push(Typed::Text(committed));
                }
                Reaction {
                    typed,
                    clear: true,
                    ..Reaction::default()
                }
            }
            TextareaEvent::Input { input_event, value } => {
                let (input_type, data, is_composing) = match input_event {
                    Some(i) => (Some(i.input_type), i.data, i.is_composing),
                    None => (None, None, false),
                };
                // the take's own follow-up: an InputEvent of its type right after it (and of its
                // data, for insertText: a paste's or a drop's input carries none)
                let follow_up = taken.as_ref().filter(|t| {
                    input_type == Some(t.follow)
                        && (t.follow != "insertText" || data == Some(t.text.as_str()))
                });
                if self.composing && !is_composing && !input_type.is_some_and(an_input_methods) {
                    // an input no input method sends: nothing composes; what was held is typed
                    // first, then what this input brought. The textarea holds the head, the held
                    // text, then the rest (a take's text that got there is after the held text).
                    let head = std::mem::take(&mut self.head);
                    let past_head = value.strip_prefix(head.as_str()).unwrap_or(value);
                    let held = self.held.clone();
                    let own = less_taken(
                        past_head.strip_prefix(held.as_str()).unwrap_or(past_head),
                        follow_up,
                    );
                    let mut reaction = self.let_go(&held, None);
                    reaction
                        .typed
                        .extend(after_input(input_type, own, false).map(Typed::Text));
                    reaction.clear = true;
                    return reaction;
                }
                if self.composing && !is_composing && input_type == Some("insertText") {
                    // WebKit's commit before compositionend, or text of its own with the flag
                    // stuck: held, shown at the cursor, left in the textarea
                    self.held.push_str(data.unwrap_or_default());
                    self.preedit.clear();
                    return Reaction {
                        typed: vec![self.shown()],
                        ..Reaction::default()
                    };
                }
                let composing = is_composing || self.composing;
                Reaction {
                    typed: after_input(input_type, less_taken(value, follow_up), composing)
                        .map(Typed::Text)
                        .into_iter()
                        .collect(),
                    // a composition's text stays in the textarea until compositionend
                    clear: !composing,
                    ..Reaction::default()
                }
            }
            TextareaEvent::Change => {
                self.taken = taken;
                self.blur_typed = blur_typed;
                Reaction::default()
            }
            TextareaEvent::Blur(value) => {
                let was = self.composing;
                let showing = !self.held.is_empty() || !self.preedit.is_empty();
                let mut reaction = self.let_go(value, taken.as_ref());
                if was && !showing {
                    // a composition the cursor showed nothing of still clears the cursor
                    reaction.typed.insert(0, Typed::Preedit(String::new()));
                }
                if was {
                    self.blur_typed = reaction.typed.iter().find_map(|t| match t {
                        Typed::Text(text) => Some(text.clone()),
                        _ => None,
                    });
                }
                reaction.clear = true;
                reaction
            }
            TextareaEvent::TaskEnd(n) => {
                self.taken = taken.filter(|t| t.n != n);
                self.blur_typed = blur_typed;
                Reaction::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser_shell() -> Shell {
        let mut s = Shell::new(crate::shell::ShellInfo {
            version: "0.22.4".into(),
            renderer: "WebGL".into(),
            adapter: String::new(),
            account: "browser".into(),
            platform: crate::shell::Platform::Browser,
        });
        // the text shown, as after a click on the circle (it starts hidden)
        s.set_overlay(true);
        s.resize(40, 10);
        s
    }

    fn shown_text(s: &Shell) -> Vec<String> {
        let rows = s.view().rows.into_iter();
        rows.map(|r| r.text.trim_end().to_string()).collect()
    }

    #[test]
    fn a_key_queued_while_hidden_is_not_given_when_a_click_shows_the_text() {
        // the review's race (a): hidden, Enter queued, the circle clicked within the frame
        let mut s = browser_shell();
        give([Typed::Text("echo ab".into())], &mut s, |_| {});
        s.set_overlay(false);
        let mut seen = Vec::new();
        give_then_toggle([Typed::Key(Key::Enter)], &mut s, |t| seen.push(t.clone()));
        assert!(s.overlay());
        assert_eq!(
            s.input(),
            ("echo ab", 7),
            "the Enter typed while hidden ran the line"
        );
        assert!(
            !shown_text(&s).iter().any(|r| r == "ab"),
            "{:?}",
            shown_text(&s)
        );
        assert_eq!(seen, vec![Typed::Key(Key::Enter), Typed::ToggleOverlay]);
    }

    #[test]
    fn text_queued_before_a_click_that_hides_reaches_the_shell_first() {
        // the review's race (b): shown, x typed, the circle clicked within the frame
        let mut s = browser_shell();
        give([Typed::Text("echo ".into())], &mut s, |_| {});
        assert!(give_then_toggle([Typed::Text("x".into())], &mut s, |_| {}));
        assert!(!s.overlay());
        assert_eq!(
            s.input(),
            ("echo x", 6),
            "the x typed before the click was lost"
        );
        // shown again by the next click, nothing queued: the same line
        give_then_toggle(Vec::<Typed>::new(), &mut s, |_| {});
        assert!(s.overlay());
        assert_eq!(s.input(), ("echo x", 6));
    }

    #[test]
    fn the_shortcut_and_a_click_in_one_frame_toggle_twice_in_their_order() {
        let mut s = browser_shell();
        give([Typed::Text("ls".into())], &mut s, |_| {});
        // the shortcut hid it, text came while hidden, then the click shows it again
        give_then_toggle(
            [Typed::ToggleOverlay, Typed::Text("zz".into())],
            &mut s,
            |_| {},
        );
        assert!(s.overlay());
        assert_eq!(s.input(), ("ls", 2));
    }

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

    /// An InputEvent's `input`; its data is the value for the types whose data a browser fills.
    fn input<'a>(input_type: &'a str, is_composing: bool, value: &'a str) -> TextareaEvent<'a> {
        let data = matches!(
            input_type,
            "insertText" | "insertCompositionText" | "insertFromComposition"
        )
        .then_some(value);
        TextareaEvent::Input {
            input_event: Some(InputInfo {
                input_type,
                data,
                is_composing,
            }),
            value,
        }
    }

    /// An insertText `input` whose data is `data` and the textarea `value`.
    fn input_text<'a>(data: &'a str, value: &'a str) -> TextareaEvent<'a> {
        TextareaEvent::Input {
            input_event: Some(InputInfo {
                input_type: "insertText",
                data: Some(data),
                is_composing: false,
            }),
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
        key_with(key, key_code, is_composing, "")
    }

    fn key_with<'a>(
        key: &'a str,
        key_code: u32,
        is_composing: bool,
        value: &'a str,
    ) -> TextareaEvent<'a> {
        TextareaEvent::Keydown {
            key,
            code: "",
            key_code,
            is_composing,
            repeat: false,
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
            value,
        }
    }

    fn shortcut(is_composing: bool, value: &str) -> TextareaEvent<'_> {
        TextareaEvent::Keydown {
            key: "~",
            code: "Backquote",
            key_code: 192,
            is_composing,
            repeat: false,
            ctrl: true,
            shift: true,
            alt: false,
            meta: false,
            value,
        }
    }

    #[test]
    fn the_overlay_s_shortcut_toggles_it_and_types_nothing() {
        let mut area = Textarea::default();
        let r = area.on(shortcut(false, ""));
        assert_eq!(r.typed, vec![Typed::ToggleOverlay]);
        assert!(r.prevent_default);
        // text left in the textarea is typed first, so it reaches the shell while it is shown
        let r = area.on(shortcut(false, "ls"));
        assert_eq!(
            r.typed,
            vec![Typed::Text("ls".into()), Typed::ToggleOverlay]
        );
        assert!(r.clear);
        // an input method's key is its own, whatever its modifiers
        let r = area.on(shortcut(true, ""));
        assert_eq!(r, Reaction::default());
        // the same key without Shift, or with Alt, is no shortcut
        let mut plain = shortcut(false, "");
        if let TextareaEvent::Keydown { shift, .. } = &mut plain {
            *shift = false;
        }
        assert!(!area.on(plain).typed.contains(&Typed::ToggleOverlay));
        let mut alt = shortcut(false, "");
        if let TextareaEvent::Keydown { alt, .. } = &mut alt {
            *alt = true;
        }
        assert!(!area.on(alt).typed.contains(&Typed::ToggleOverlay));
        // held down: the repeats do nothing, and the browser gets none of them
        let mut held = shortcut(false, "");
        if let TextareaEvent::Keydown { repeat, .. } = &mut held {
            *repeat = true;
        }
        let r = area.on(held);
        assert!(r.typed.is_empty() && r.prevent_default);
    }

    fn insert_text(data: &str, cancelable: bool) -> TextareaEvent<'_> {
        TextareaEvent::BeforeInput {
            input_type: "insertText",
            data: Some(data),
            cancelable,
            value: "",
        }
    }

    fn text(t: &str) -> Vec<Typed> {
        vec![Typed::Text(t.into())]
    }

    fn preedit(t: &str) -> Typed {
        Typed::Preedit(t.into())
    }

    /// The text given to the shell, in order.
    fn texts(typed: &[Typed]) -> Vec<&str> {
        typed
            .iter()
            .filter_map(|t| match t {
                Typed::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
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
        r.end_of_task.expect("a take sets its timer");
        // the text got into the textarea all the same (a quirk, or a script that ignores
        // defaultPrevented): its own input, right after it, types nothing of it
        let r = area.on(input("insertText", false, "a"));
        assert_eq!(r.typed, Vec::new());
        assert!(r.clear);
    }

    #[test]
    fn a_form_fill_after_a_take_whose_timer_has_not_run_is_typed_whole() {
        // a test's insertText "l" (taken, prevented: no input follows), then a form fill of "ls"
        // before the take's 0 ms timer ran (a hidden page's timers are throttled): a plain input is
        // no follow-up of a take, so nothing of it is cut
        let mut area = Textarea::default();
        assert_eq!(area.on(insert_text("l", true)).typed, text("l"));
        assert_eq!(area.on(plain_input("ls")).typed, text("ls"));
        // nor is an input of another type, or of other data
        area.on(insert_text("l", true));
        assert_eq!(
            area.on(input("insertFromPaste", false, "ls")).typed,
            text("ls")
        );
        area.on(insert_text("l", true));
        assert_eq!(area.on(input_text("ls", "ls")).typed, text("ls"));
    }

    #[test]
    fn a_paste_taken_is_not_typed_again_at_its_input() {
        let mut area = Textarea::default();
        let r = area.on(TextareaEvent::Paste {
            text: "pasted",
            value: "",
        });
        assert_eq!(r.typed, text("pasted"));
        assert!(r.prevent_default && r.end_of_task.is_some());
        // a paste's own beforeinput comes between the paste and its input
        area.on(TextareaEvent::BeforeInput {
            input_type: "insertFromPaste",
            data: None,
            cancelable: true,
            value: "",
        });
        assert_eq!(
            area.on(input("insertFromPaste", false, "pasted")).typed,
            Vec::new()
        );
        // an empty clipboard: prevented, nothing typed, nothing taken
        let r = area.on(TextareaEvent::Paste {
            text: "",
            value: "",
        });
        assert!(r.prevent_default && r.typed.is_empty() && r.end_of_task.is_none());
    }

    #[test]
    fn a_take_lasts_until_the_next_event_or_its_timer() {
        let mut area = Textarea::default();
        // its timer ran: a script's later insertText input of the same text is typed
        let first = area.on(insert_text("x", true)).end_of_task.unwrap();
        area.on(TextareaEvent::TaskEnd(first));
        assert_eq!(area.on(input("insertText", false, "x")).typed, text("x"));
        // the timer of an older take does not drop a newer one
        let older = area.on(insert_text("x", true)).end_of_task.unwrap();
        area.on(TextareaEvent::TaskEnd(older));
        let newer = area.on(insert_text("y", true)).end_of_task.unwrap();
        assert_ne!(older, newer);
        area.on(TextareaEvent::TaskEnd(older));
        assert_eq!(area.on(input("insertText", false, "y")).typed, Vec::new());
        // any other event in between drops it: a keydown, a blur, a composition's start
        area.on(insert_text("k", true));
        area.on(key("Shift", 16, false));
        assert_eq!(area.on(input("insertText", false, "k")).typed, text("k"));
        area.on(insert_text("b", true));
        area.on(TextareaEvent::Blur(""));
        assert_eq!(area.on(input("insertText", false, "b")).typed, text("b"));
        // a change, which a browser sends as the focus leaves, does not
        area.on(insert_text("c", true));
        area.on(TextareaEvent::Change);
        assert_eq!(area.on(input("insertText", false, "c")).typed, Vec::new());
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
        area.on(TextareaEvent::CompositionStart(""));
        assert_eq!(
            area.on(TextareaEvent::CompositionUpdate("し")).typed,
            vec![preedit("し")]
        );
        // Chrome's: isComposing true; neither typed nor cleared
        let r = area.on(input("insertCompositionText", true, "し"));
        assert!(r.typed.is_empty() && !r.clear);
        // WebKit's last input of a composition, before compositionend, with isComposing false
        // and a type an input method uses: held (shown, not typed, left in the textarea)
        let r = area.on(input("insertText", false, "修"));
        assert_eq!(r.typed, vec![preedit("修")]);
        assert!(!r.clear && area.composing());
        // and typed once, at compositionend: the commit held is the composed text itself
        let r = area.on(TextareaEvent::CompositionEnd("修"));
        assert_eq!(r.typed, vec![preedit(""), Typed::Text("修".into())]);
        assert!(r.clear && !area.composing());
        // once it ended, the same input is typed
        assert_eq!(area.on(input("insertText", false, "a")).typed, text("a"));
    }

    #[test]
    fn an_input_that_says_it_composes_is_never_typed_whatever_the_flag() {
        // the flag is down (a blur let go of it) while the browser still composes: the event's
        // own isComposing keeps its text in the textarea, untyped
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        area.on(TextareaEvent::Blur(""));
        assert!(!area.composing());
        for event in [
            input("insertText", true, "し"),
            input("insertFromPaste", true, "し"),
            TextareaEvent::Input {
                input_event: Some(InputInfo {
                    input_type: "",
                    data: None,
                    is_composing: true,
                }),
                value: "し",
            },
        ] {
            let r = area.on(event.clone());
            assert!(r.typed.is_empty() && !r.clear, "{event:?}");
        }
    }

    #[test]
    fn a_compositionupdate_with_no_start_raises_the_flag() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionUpdate("し"));
        assert!(area.composing());
        // so WebKit's commit that follows is held for compositionend, not typed now
        let r = area.on(input("insertText", false, "修"));
        assert!(texts(&r.typed).is_empty() && !r.clear);
        assert_eq!(
            texts(&area.on(TextareaEvent::CompositionEnd("修")).typed),
            ["修"]
        );
    }

    #[test]
    fn a_blur_types_what_a_composition_left_as_a_field_keeps_it() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        area.on(TextareaEvent::CompositionUpdate("し"));
        // no compositionend came: the composition's text in the textarea is typed, once
        let r = area.on(TextareaEvent::Blur("し"));
        assert_eq!(r.typed, vec![preedit(""), Typed::Text("し".into())]);
        assert!(r.clear && !area.composing());
        // a compositionend for it right after the blur (Firefox's old order) types nothing more
        let r = area.on(TextareaEvent::CompositionEnd("し"));
        assert_eq!(texts(&r.typed), Vec::<&str>::new());
        // what comes next is read again: an on-screen keyboard's insertText that cannot be
        // cancelled
        area.on(insert_text("a", false));
        assert_eq!(area.on(input("insertText", false, "a")).typed, text("a"));
        // a blur with nothing composing and nothing left shows nothing new
        assert_eq!(area.on(TextareaEvent::Blur("")).typed, Vec::new());
        // a later composition's end is typed as ever
        area.on(TextareaEvent::CompositionStart(""));
        assert_eq!(
            texts(&area.on(TextareaEvent::CompositionEnd("し")).typed),
            ["し"]
        );
    }

    #[test]
    fn a_key_no_input_method_had_lets_go_of_the_flag() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        // an input method's keys keep it: isComposing, keyCode 229, or the key "Process" alone
        area.on(key("Process", 229, false));
        area.on(key("Process", 0, false));
        assert!(area.composing());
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
            area.on(TextareaEvent::CompositionStart(""));
            let r = area.on(event.clone());
            assert_eq!(r.typed, text("ls"), "{event:?}");
            assert!(r.clear && !area.composing(), "{event:?}");
        }
        // a composition's own inputs keep it
        for event in [
            input("insertCompositionText", true, "し"),
            input("insertFromComposition", false, "し"),
            input("deleteCompositionText", false, ""),
            input("deleteByComposition", false, ""),
            input("insertFromPaste", true, "し"),
        ] {
            let mut area = Textarea::default();
            area.on(TextareaEvent::CompositionStart(""));
            area.on(event.clone());
            assert!(area.composing(), "{event:?}");
        }
    }

    #[test]
    fn a_change_is_nobodys_input() {
        // a browser's own change while a composition's text is in the textarea: nothing typed,
        // the flag kept, so the compositionend after it types the text once
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        area.on(TextareaEvent::CompositionUpdate("かな"));
        area.on(input("insertCompositionText", true, "かな"));
        assert_eq!(area.on(TextareaEvent::Change), Reaction::default());
        assert!(area.composing());
        let r = area.on(TextareaEvent::CompositionEnd("かな"));
        assert_eq!(texts(&r.typed), ["かな"]);
        // a form fill's input and change: typed at the input, nothing at the change
        assert_eq!(area.on(plain_input("ls")).typed, text("ls"));
        assert_eq!(area.on(TextareaEvent::Change), Reaction::default());
        // text a change alone left (a script's) is typed once, at the blur
        assert_eq!(area.on(TextareaEvent::Change), Reaction::default());
        assert_eq!(texts(&area.on(TextareaEvent::Blur("pwd")).typed), ["pwd"]);
        // or before the next key
        area.on(TextareaEvent::Change);
        let r = area.on(key_with("Enter", 13, false, "pwd"));
        assert_eq!(
            r.typed,
            vec![Typed::Text("pwd".into()), Typed::Key(Key::Enter)]
        );
        assert!(r.clear && r.prevent_default);
    }

    /// The flag stuck up (a composition that ended with no compositionend here), and an on-screen
    /// keyboard's insertText that cannot be cancelled: held, in the textarea.
    fn held_a_b() -> Textarea {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        assert_eq!(area.on(insert_text("a", false)), Reaction::default());
        let r = area.on(input_text("a", "a"));
        assert_eq!(r.typed, vec![preedit("a")]);
        assert!(!r.clear);
        area.on(insert_text("b", false));
        let r = area.on(input_text("b", "ab"));
        assert_eq!(r.typed, vec![preedit("ab")]);
        area
    }

    #[test]
    fn held_text_is_typed_in_order_at_compositionend() {
        let mut area = held_a_b();
        // a new composition's start types it, before the composition (0.22.3 r4): held text from
        // before a start is never that composition's commit; it stays in the textarea, its head
        let r = area.on(TextareaEvent::CompositionStart("ab"));
        assert_eq!(r.typed, vec![preedit(""), Typed::Text("ab".into())]);
        assert!(!r.clear && area.composing());
        assert_eq!(
            area.on(TextareaEvent::CompositionUpdate("修")).typed,
            vec![preedit("修")]
        );
        let r = area.on(TextareaEvent::CompositionEnd("修"));
        assert_eq!(r.typed, vec![preedit(""), Typed::Text("修".into())]);
        assert!(r.clear);
        // a composition cancelled: the held text is still typed
        let mut area = held_a_b();
        assert_eq!(
            texts(&area.on(TextareaEvent::CompositionEnd("")).typed),
            ["ab"]
        );
    }

    #[test]
    fn held_text_is_typed_at_a_blur() {
        let mut area = held_a_b();
        let r = area.on(TextareaEvent::Blur("ab"));
        assert_eq!(r.typed, vec![preedit(""), Typed::Text("ab".into())]);
        assert!(r.clear && !area.composing());
    }

    #[test]
    fn held_text_comes_before_what_lets_go_of_the_flag() {
        // a key no input method had
        let mut area = held_a_b();
        let r = area.on(key_with("Enter", 13, false, "ab"));
        assert_eq!(
            r.typed,
            vec![
                preedit(""),
                Typed::Text("ab".into()),
                Typed::Key(Key::Enter)
            ]
        );
        assert!(r.clear && !area.composing());
        // an input no input method sends, after the held text or in place of it
        for (value, own) in [("abls", "ls"), ("ls", "ls")] {
            let mut area = held_a_b();
            let r = area.on(plain_input(value));
            assert_eq!(texts(&r.typed), ["ab", own], "{value}");
            assert!(r.clear && !area.composing());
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
            value: "",
        });
        assert_eq!(r.typed, vec![Typed::Key(Key::Enter)]);
        assert!(r.prevent_default && r.end_of_task.is_none());
        let r = area.on(TextareaEvent::BeforeInput {
            input_type: "insertReplacementText",
            data: Some("word"),
            cancelable: true,
            value: "",
        });
        assert!(r.prevent_default && r.typed.is_empty());
    }

    fn before_with<'a>(
        input_type: &'a str,
        data: Option<&'a str>,
        cancelable: bool,
        value: &'a str,
    ) -> TextareaEvent<'a> {
        TextareaEvent::BeforeInput {
            input_type,
            data,
            cancelable,
            value,
        }
    }

    #[test]
    fn text_a_change_left_comes_before_a_composition() {
        // the review's demo_d3: a script sets "pwd" and sends only change; then an input method
        // composes 修 (its key says 229, so it lets nothing go); every text is typed, in order
        let mut area = Textarea::default();
        assert_eq!(area.on(TextareaEvent::Change), Reaction::default());
        assert!(
            area.on(key_with("Process", 229, false, "pwd"))
                .typed
                .is_empty()
        );
        let r = area.on(TextareaEvent::CompositionStart("pwd"));
        assert_eq!(r.typed, text("pwd"));
        // left in the textarea: emptying it as a composition starts would upset the input method
        assert!(!r.clear && area.composing());
        area.on(TextareaEvent::CompositionUpdate("修"));
        let r = area.on(input("insertCompositionText", true, "pwd修"));
        assert!(r.typed.is_empty() && !r.clear);
        let r = area.on(TextareaEvent::CompositionEnd("修"));
        assert_eq!(texts(&r.typed), ["修"]);
        assert!(r.clear);
        assert!(area.on(TextareaEvent::Blur("")).typed.is_empty());
    }

    #[test]
    fn what_a_compositions_start_typed_is_read_past_until_the_textarea_is_emptied() {
        // a blur in the composition types the composition only
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart("pwd"));
        area.on(TextareaEvent::CompositionUpdate("し"));
        assert_eq!(texts(&area.on(TextareaEvent::Blur("pwdし")).typed), ["し"]);
        // so do a key no input method had and an input no input method sends
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart("pwd"));
        let r = area.on(key_with("Enter", 13, false, "pwd"));
        assert_eq!(r.typed, vec![Typed::Key(Key::Enter)]);
        assert!(r.clear);
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart("pwd"));
        assert_eq!(texts(&area.on(plain_input("pwdls")).typed), ["ls"]);
        // the head goes with the textarea's text at compositionend: the same text left again is
        // typed again
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart("pwd"));
        area.on(TextareaEvent::CompositionEnd(""));
        assert_eq!(
            texts(&area.on(key_with("Enter", 13, false, "pwd")).typed),
            ["pwd"]
        );
    }

    #[test]
    fn text_left_in_the_textarea_comes_before_what_xiu_takes() {
        // a cancelable insertText with no keydown (a test's Input.insertText): the left text first
        let mut area = Textarea::default();
        area.on(TextareaEvent::Change);
        let r = area.on(before_with("insertText", Some("x"), true, "pwd"));
        assert_eq!(texts(&r.typed), ["pwd", "x"]);
        assert!(r.prevent_default && r.clear);
        // a paste, an empty paste, and an on-screen keyboard's Enter
        let r = area.on(TextareaEvent::Paste {
            text: "p",
            value: "ls",
        });
        assert_eq!(texts(&r.typed), ["ls", "p"]);
        assert!(r.prevent_default && r.clear);
        let r = area.on(TextareaEvent::Paste {
            text: "",
            value: "a",
        });
        assert_eq!(r.typed, text("a"));
        assert!(r.prevent_default && r.clear);
        let r = area.on(before_with("insertLineBreak", None, true, "b"));
        assert_eq!(
            r.typed,
            vec![Typed::Text("b".into()), Typed::Key(Key::Enter)]
        );
        assert!(r.clear);
        // an insertion Xiu leaves to input is read there with it, in order
        assert_eq!(
            area.on(before_with("insertText", Some("c"), false, "d")),
            Reaction::default()
        );
        assert_eq!(area.on(input_text("c", "dc")).typed, text("dc"));
        // an empty textarea is not emptied again
        assert!(!area.on(insert_text("x", true)).clear);
        // while a composition may be going on, nothing is taken off the textarea
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        area.on(TextareaEvent::CompositionUpdate("し"));
        let r = area.on(before_with("insertText", Some("x"), true, "し"));
        assert_eq!(r.typed, text("x"));
        assert!(!r.clear);
    }

    #[test]
    fn held_text_is_never_taken_for_the_next_compositions_commit() {
        // the review's demo_d4: 修 held (the flag stuck), then a composition of 修 in an engine
        // that commits with no insertText: both are typed
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        area.on(insert_text("修", false));
        area.on(input_text("修", "修"));
        let mut typed = area.on(TextareaEvent::CompositionStart("修")).typed;
        area.on(TextareaEvent::CompositionUpdate("修"));
        area.on(input("insertCompositionText", true, "修修"));
        typed.extend(area.on(TextareaEvent::CompositionEnd("修")).typed);
        assert_eq!(texts(&typed), ["修", "修"]);
    }

    #[test]
    fn a_scripts_insert_text_input_without_the_takes_data_is_no_follow_up() {
        // the review's demo_d5: a script's InputEvent of insertText with no data after a take
        let mut area = Textarea::default();
        area.on(insert_text("l", true));
        let r = area.on(TextareaEvent::Input {
            input_event: Some(InputInfo {
                input_type: "insertText",
                data: None,
                is_composing: false,
            }),
            value: "ls",
        });
        assert_eq!(r.typed, text("ls"));
        // a paste's input carries no data, and is its paste's follow-up all the same
        area.on(TextareaEvent::Paste {
            text: "p",
            value: "",
        });
        assert_eq!(
            area.on(input("insertFromPaste", false, "p")).typed,
            Vec::new()
        );
    }

    #[test]
    fn a_take_that_got_in_after_held_text_is_not_typed_again() {
        // the review's demo_d6: "ab" held, a paste whose text got into the textarea anyway (after
        // the held text); its input lets go of the flag
        let mut area = held_a_b();
        let mut typed = area
            .on(TextareaEvent::Paste {
                text: "p",
                value: "ab",
            })
            .typed;
        area.on(before_with("insertFromPaste", None, true, "ab"));
        typed.extend(area.on(input("insertFromPaste", false, "abp")).typed);
        assert_eq!(texts(&typed), ["p", "ab"]);
    }

    #[test]
    fn a_takes_text_that_got_in_is_not_typed_again_at_a_key_a_blur_or_a_start() {
        // the quirk with no input after it: the next event's look at the textarea reads past it
        let mut area = Textarea::default();
        area.on(insert_text("k", true));
        let r = area.on(key_with("Enter", 13, false, "k"));
        assert_eq!(r.typed, vec![Typed::Key(Key::Enter)]);
        assert!(r.clear);
        area.on(insert_text("b", true));
        assert!(texts(&area.on(TextareaEvent::Blur("b")).typed).is_empty());
        area.on(insert_text("c", true));
        assert!(
            area.on(TextareaEvent::CompositionStart("c"))
                .typed
                .is_empty()
        );
        area.on(TextareaEvent::CompositionUpdate("し"));
        assert_eq!(texts(&area.on(TextareaEvent::Blur("cし")).typed), ["し"]);
    }

    #[test]
    fn a_blur_in_a_composition_that_showed_nothing_clears_the_cursor() {
        let mut area = Textarea::default();
        area.on(TextareaEvent::CompositionStart(""));
        assert_eq!(area.on(TextareaEvent::Blur("")).typed, vec![preedit("")]);
    }

    #[test]
    fn a_takes_timer_between_a_blur_and_its_compositionend_keeps_the_blurs_note() {
        let mut area = Textarea::default();
        let n = area.on(insert_text("x", true)).end_of_task.unwrap();
        area.on(TextareaEvent::CompositionStart(""));
        area.on(TextareaEvent::CompositionUpdate("し"));
        assert_eq!(texts(&area.on(TextareaEvent::Blur("し")).typed), ["し"]);
        area.on(TextareaEvent::TaskEnd(n));
        assert!(texts(&area.on(TextareaEvent::CompositionEnd("し")).typed).is_empty());
    }
}
