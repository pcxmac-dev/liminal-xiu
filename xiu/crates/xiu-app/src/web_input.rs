//! Xiu's own text input in a browser (0.22.1): a textarea made here, kept out of sight beside the
//! cursor, which holds the keyboard's focus in place of the canvas. Through it come what a key
//! event alone never brings: a paste, an input method's composition, and text a browser inserts
//! by other means (an on-screen keyboard, dictation, a test's `Input.insertText`). Its events are
//! read here in Rust (web-sys closures, no JavaScript of the page's own) and queued for the shell;
//! the queue is taken at the next frame.
//!
//! Every event is received as a DOM `Event` and turned into plain values here (`read`); what Xiu
//! does about it is `xiu_core::browser::Textarea::on`, tested without a browser (0.22.3). An
//! `input` that is no InputEvent (a script's) is read too, as one with no type; a `change` (a
//! browser sends its own as the focus leaves) is read as nobody's input.
//!
//! The canvas keeps its place for focus: a click on it, or a Tab into it, gives the focus to the
//! textarea at once. Full screen is the whole document's (`web.rs`), so the textarea is in it and
//! keeps the focus there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use crate::keyboard::{Keyboard, Stroke};
use crate::web::now_ms;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    ClipboardEvent, CompositionEvent, Event, HtmlCanvasElement, HtmlTextAreaElement, InputEvent,
    KeyboardEvent,
};
use winit::keyboard::ModifiersState;
use winit::window::Window;
use xiu_core::browser::{InputInfo, Reaction, Textarea, TextareaEvent, Typed};
use xiu_core::shell::{Effect, Shell};

/// The textarea's class (its look is in xiu.css: out of sight, nothing of its own shown).
pub const INPUT_CLASS: &str = "xiu-input";

/// The textarea's events Xiu reads.
const EVENTS: [&str; 10] = [
    "keydown",
    "keyup",
    "beforeinput",
    "paste",
    "compositionstart",
    "compositionupdate",
    "compositionend",
    "input",
    "change",
    "blur",
];

/// What came, oldest first, until the next frame takes it.
pub type Queue = Rc<RefCell<Vec<Typed>>>;

#[derive(Clone, Default)]
pub struct Owner {
    pub keyboard: Rc<RefCell<Keyboard>>,
    pub shell: Rc<RefCell<Option<Shell>>>,
    pub queue: Queue,
    right_alt: Rc<Cell<bool>>,
    followup: Rc<RefCell<crate::web_keys::Followup>>,
}

impl Owner {
    fn blur(&self) {
        self.right_alt.set(false);
        self.followup.borrow_mut().arm(None);
        let mut keys = self.keyboard.borrow_mut();
        if let Some(shell) = self.shell.borrow_mut().as_mut() {
            take(&self.queue, shell, &mut keys, now_ms() as u64);
        }
        keys.dismiss();
    }
}

/// Gives the shell what came, in order (the overlay's shortcut among it: what came after it while
/// the text is hidden reaches nothing); whether anything changed what it shows.
pub fn take(queue: &Queue, shell: &mut Shell, keyboard: &mut Keyboard, now: u64) -> bool {
    let typed: Vec<Typed> = queue.borrow_mut().drain(..).collect();
    let mut changed = false;
    for item in typed {
        given(&item);
        changed |= crate::web_keys::deliver(keyboard, shell, item, now) != Effect::None;
    }
    #[cfg(feature = "probe")]
    probe::line(shell.input().0);
    changed
}

/// A click or a tap on the overlay's circle (0.22.4): what came before it is given to the shell
/// first, then the overlay is toggled, so nothing typed while the text was
/// hidden reaches the shell that click shows, and nothing typed just before a click that hides
/// it is lost. Whether anything changed what the shell shows.
pub fn toggle(owner: &Owner) -> bool {
    owner.queue.borrow_mut().push(Typed::ToggleOverlay);
    owner.shell.borrow_mut().as_mut().is_some_and(|shell| {
        take(
            &owner.queue,
            shell,
            &mut owner.keyboard.borrow_mut(),
            now_ms() as u64,
        )
    })
}

/// What the shell is given, for a check's probe (`--features probe`; nothing otherwise).
fn given(_typed: &Typed) {
    #[cfg(feature = "probe")]
    probe::given(_typed);
}

/// Makes the textarea beside the canvas, gives it the focus, and listens to it; `window` is asked
/// for a frame whenever something came.
pub fn attach(
    canvas: &HtmlCanvasElement,
    owner: &Owner,
    window: &Arc<Window>,
) -> Option<HtmlTextAreaElement> {
    let document = canvas.owner_document()?;
    let input: HtmlTextAreaElement = document.create_element("textarea").ok()?.dyn_into().ok()?;
    input.set_class_name(INPUT_CLASS);
    for (name, value) in [
        ("aria-label", "Liminal 修: type here"),
        ("autocapitalize", "off"),
        ("autocomplete", "off"),
        ("autocorrect", "off"),
        ("spellcheck", "false"),
        ("rows", "1"),
    ] {
        let _ = input.set_attribute(name, value);
    }
    canvas.after_with_node_1(&input).ok()?;

    let state = Rc::new(RefCell::new(Textarea::default()));
    for name in EVENTS {
        listen(&input, name, {
            let (owner, window, area, state, canvas) = (
                owner.clone(),
                window.clone(),
                input.clone(),
                state.clone(),
                canvas.clone(),
            );
            move |event: Event| {
                #[cfg(feature = "probe")]
                let before = area.value();
                let now = now_ms() as u64;
                if owner.keyboard.borrow_mut().tick(now) {
                    window.request_redraw();
                }
                let consumed = match name {
                    "keydown" | "keyup" => event.dyn_ref::<KeyboardEvent>().is_some_and(|key| {
                        let mut keyboard = owner.keyboard.borrow_mut();
                        let mut bound = owner.shell.borrow_mut();
                        let Some(shell) = bound.as_mut() else {
                            return false;
                        };
                        take(&owner.queue, shell, &mut keyboard, now);
                        let keydown = name == "keydown";
                        let mut stroke = dom_stroke(key, keydown);
                        if stroke.code == "AltRight" {
                            owner.right_alt.set(keydown);
                        }
                        if keyboard.layout(now) != xiu_term::layout::Layout::System {
                            stroke.altgr |= owner.right_alt.get();
                        }
                        let taken = crate::web_keys::physical(
                            &mut keyboard,
                            shell,
                            &stroke,
                            key.is_composing(),
                            key.key_code(),
                            now,
                        );
                        let text = stroke.text.filter(|_| keydown && taken);
                        if let Some(n) = owner.followup.borrow_mut().arm(text) {
                            let follow = owner.followup.clone();
                            let end = Closure::once_into_js(move || follow.borrow_mut().end(n));
                            if let Some(browser) = web_sys::window() {
                                let _ = browser
                                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                                        end.unchecked_ref(),
                                        0,
                                    );
                            }
                        }
                        taken
                    }),
                    "blur" => false,
                    "input" | "beforeinput" => {
                        owner.keyboard.borrow_mut().exclusive(now)
                            || event.dyn_ref::<InputEvent>().is_some_and(|input| {
                                owner.followup.borrow_mut().consumes(
                                    name,
                                    &input.input_type(),
                                    &input.data().unwrap_or_else(|| area.value()),
                                )
                            })
                    }
                    _ => owner.keyboard.borrow_mut().exclusive(now),
                };
                if consumed {
                    event.prevent_default();
                    area.set_value("");
                    *state.borrow_mut() = Textarea::default();
                    window.request_redraw();
                } else if let Some(reaction) = read(name, &event, &area, &mut state.borrow_mut()) {
                    act(reaction, &event, &area, &owner.queue, &window, &state);
                }
                // Clicking our canvas momentarily moves focus there on the way back to its
                // textarea. Only a transfer out of Xiu releases the keyboard owner.
                if name == "blur" && !focus_to_canvas(&event, &canvas) {
                    owner.blur();
                    window.request_redraw();
                }
                #[cfg(feature = "probe")]
                probe::seen(name, &event, &before, &area.value());
            }
        });
    }
    // the canvas's focus is the textarea's: a click or a Tab on the canvas types here
    listen(canvas, "focus", {
        let area = input.clone();
        move |_: Event| {
            let _ = area.focus();
        }
    });
    if let Some(browser) = web_sys::window() {
        listen(&browser, "blur", {
            let (owner, window) = (owner.clone(), window.clone());
            move |_: Event| {
                owner.blur();
                window.request_redraw();
            }
        });
    }
    let _ = input.focus();
    Some(input)
}

fn focus_to_canvas(event: &Event, canvas: &HtmlCanvasElement) -> bool {
    wasm_bindgen_futures::js_sys::Reflect::get(event, &"relatedTarget".into())
        .is_ok_and(|to| &to == canvas.as_ref() as &wasm_bindgen::JsValue)
}

fn dom_stroke(key: &KeyboardEvent, pressed: bool) -> Stroke {
    let mut mods = ModifiersState::empty();
    mods.set(ModifiersState::SHIFT, key.shift_key());
    mods.set(ModifiersState::ALT, key.alt_key());
    mods.set(ModifiersState::CONTROL, key.ctrl_key());
    mods.set(ModifiersState::SUPER, key.meta_key());
    let logical = key.key();
    let text = (logical.chars().count() == 1).then(|| logical.clone());
    Stroke {
        code: key.code(),
        scan: None,
        logical,
        text,
        mods,
        pressed,
        repeat: key.repeat(),
        altgr: key.get_modifier_state("AltGraph"),
        caps: key.get_modifier_state("CapsLock"),
        numlock: Some(key.get_modifier_state("NumLock")),
    }
}

/// The page went in or out of full screen (`fullscreenchange`, or WebKit's prefixed
/// `webkitfullscreenchange` where a browser has only that; whoever did it: the square, Esc, the
/// browser): `window` is asked for a frame, drawn for the page as it is now, the square as the
/// restore mark or not (0.23.3; a change that leaves the canvas's size alone brings no resize of
/// its own). A browser that sends both asks twice, and winit draws one frame.
pub fn follow_full_screen(window: &Arc<Window>) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    for name in ["fullscreenchange", "webkitfullscreenchange"] {
        listen(&document, name, {
            let window = window.clone();
            move |_: Event| window.request_redraw()
        });
    }
}

/// The textarea's event `name` as plain values, and what Xiu does about it; None for an event
/// that is not of the kind its name says.
fn read(
    name: &str,
    event: &Event,
    area: &HtmlTextAreaElement,
    state: &mut Textarea,
) -> Option<Reaction> {
    let reaction = match name {
        "keydown" => {
            let event = event.dyn_ref::<KeyboardEvent>()?;
            let (key, code, value) = (event.key(), event.code(), area.value());
            state.on(TextareaEvent::Keydown {
                key: &key,
                code: &code,
                key_code: event.key_code(),
                is_composing: event.is_composing(),
                repeat: event.repeat(),
                ctrl: event.ctrl_key(),
                shift: event.shift_key(),
                alt: event.alt_key(),
                meta: event.meta_key(),
                value: &value,
            })
        }
        "beforeinput" => {
            let event = event.dyn_ref::<InputEvent>()?;
            let (input_type, data, value) = (event.input_type(), event.data(), area.value());
            state.on(TextareaEvent::BeforeInput {
                input_type: &input_type,
                data: data.as_deref(),
                cancelable: event.cancelable(),
                value: &value,
            })
        }
        "paste" => {
            let text = event
                .dyn_ref::<ClipboardEvent>()?
                .clipboard_data()
                .and_then(|d| d.get_data("text/plain").ok())
                .unwrap_or_default();
            state.on(TextareaEvent::Paste {
                text: &text,
                value: &area.value(),
            })
        }
        "compositionstart" => state.on(TextareaEvent::CompositionStart(&area.value())),
        "compositionupdate" | "compositionend" => {
            let text = event
                .dyn_ref::<CompositionEvent>()?
                .data()
                .unwrap_or_default();
            state.on(if name == "compositionend" {
                TextareaEvent::CompositionEnd(&text)
            } else {
                TextareaEvent::CompositionUpdate(&text)
            })
        }
        // an InputEvent's type, data and isComposing; a plain Event (a script's) has none
        "input" => {
            let typed = event
                .dyn_ref::<InputEvent>()
                .map(|e| (e.input_type(), e.data(), e.is_composing()));
            let value = area.value();
            state.on(TextareaEvent::Input {
                input_event: typed.as_ref().map(|(t, d, c)| InputInfo {
                    input_type: t,
                    data: d.as_deref(),
                    is_composing: *c,
                }),
                value: &value,
            })
        }
        "change" => state.on(TextareaEvent::Change),
        "blur" => state.on(TextareaEvent::Blur(&area.value())),
        _ => return None,
    };
    Some(reaction)
}

/// Does what `reaction` says about `event`.
fn act(
    reaction: Reaction,
    event: &Event,
    area: &HtmlTextAreaElement,
    queue: &Queue,
    window: &Arc<Window>,
    state: &Rc<RefCell<Textarea>>,
) {
    if reaction.prevent_default {
        event.prevent_default();
    }
    if !reaction.typed.is_empty() {
        #[cfg(feature = "probe")]
        reaction.typed.iter().for_each(probe::queued);
        queue.borrow_mut().extend(reaction.typed);
        window.request_redraw();
    }
    if reaction.clear {
        area.set_value("");
    }
    if let Some(n) = reaction.end_of_task {
        // a 0 ms timer ends the take if no event did first (it can run late: a busy page, or a
        // hidden one whose timers are throttled; the event right after the take decides first)
        let state = state.clone();
        let end = Closure::once_into_js(move || {
            state.borrow_mut().on(TextareaEvent::TaskEnd(n));
        });
        if let Some(page) = web_sys::window() {
            let _ =
                page.set_timeout_with_callback_and_timeout_and_arguments_0(end.unchecked_ref(), 0);
        }
    }
}

/// Listens to `name` events on `target` for as long as the page lives.
fn listen(target: &web_sys::EventTarget, name: &str, act: impl FnMut(Event) + 'static) {
    let handler = Closure::<dyn FnMut(Event)>::new(act);
    if target
        .add_event_listener_with_callback(name, handler.as_ref().unchecked_ref())
        .is_ok()
    {
        // the page's listeners live as long as the page
        handler.forget();
    }
}

/// What a check in a browser reads (`--features probe`, never in the build xiu/build_web.py makes):
/// every event the textarea got (with what it held before and after Xiu acted), what the shell was
/// given, and the line at its prompt, as JSON from the module's export `xiuProbe` (`xiuProbeClear`
/// forgets the events and what was given). Nothing of it is in the page Xiu serves.
#[cfg(feature = "probe")]
mod probe {
    use std::cell::RefCell;

    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::wasm_bindgen;
    use web_sys::{CompositionEvent, Event, InputEvent, KeyboardEvent};
    use xiu_core::browser::Typed;

    thread_local! {
        static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static GIVEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static QUEUED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static LINE: RefCell<String> = const { RefCell::new(String::new()) };
        static DRAWN: RefCell<(bool, usize, bool)> = const { RefCell::new((true, 0, false)) };
    }

    /// What the last frame drew: whether the overlay is shown, how many rows of text, whether a
    /// cursor.
    pub fn drawn(overlay: bool, rows: usize, cursor: bool) {
        DRAWN.with(|d| *d.borrow_mut() = (overlay, rows, cursor));
    }

    fn quote(text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('"');
        for c in text.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    pub fn seen(name: &str, event: &Event, before: &str, after: &str) {
        let mut fields = vec![
            format!("\"event\":{}", quote(name)),
            format!("\"before\":{}", quote(before)),
            format!("\"after\":{}", quote(after)),
            format!("\"cancelable\":{}", event.cancelable()),
            format!("\"prevented\":{}", event.default_prevented()),
            format!("\"trusted\":{}", event.is_trusted()),
        ];
        if let Some(e) = event.dyn_ref::<InputEvent>() {
            fields.push(format!("\"inputType\":{}", quote(&e.input_type())));
            fields.push(format!("\"data\":{}", quote(&e.data().unwrap_or_default())));
            fields.push(format!("\"isComposing\":{}", e.is_composing()));
        } else if let Some(e) = event.dyn_ref::<KeyboardEvent>() {
            fields.push(format!("\"key\":{}", quote(&e.key())));
            fields.push(format!("\"keyCode\":{}", e.key_code()));
            fields.push(format!("\"isComposing\":{}", e.is_composing()));
        } else if let Some(e) = event.dyn_ref::<CompositionEvent>() {
            fields.push(format!("\"data\":{}", quote(&e.data().unwrap_or_default())));
        } else {
            fields.push("\"plain\":true".to_string());
        }
        EVENTS.with(|e| e.borrow_mut().push(format!("{{{}}}", fields.join(","))));
    }

    fn typed(typed: &Typed) -> String {
        let (kind, text) = match typed {
            Typed::Key(key) => ("key", format!("{key:?}")),
            Typed::Text(text) => ("text", text.clone()),
            Typed::Preedit(text) => ("preedit", text.clone()),
            Typed::ToggleOverlay => ("overlay", String::new()),
        };
        format!("[{},{}]", quote(kind), quote(&text))
    }

    /// Queued for the shell at an event (it is given them at the next frame).
    pub fn queued(t: &Typed) {
        QUEUED.with(|q| q.borrow_mut().push(typed(t)));
    }

    /// Given to the shell at a frame.
    pub fn given(t: &Typed) {
        GIVEN.with(|g| g.borrow_mut().push(typed(t)));
    }

    pub fn line(text: &str) {
        LINE.with(|l| *l.borrow_mut() = text.to_string());
    }

    #[wasm_bindgen(js_name = xiuProbe)]
    pub fn xiu_probe() -> String {
        let events = EVENTS.with(|e| e.borrow().join(","));
        let given = GIVEN.with(|g| g.borrow().join(","));
        let queued = QUEUED.with(|q| q.borrow().join(","));
        let line = LINE.with(|l| quote(&l.borrow()));
        let (overlay, rows, cursor) = DRAWN.with(|d| *d.borrow());
        format!(
            "{{\"events\":[{events}],\"queued\":[{queued}],\"given\":[{given}],\"line\":{line},\"overlay\":{overlay},\"rows\":{rows},\"cursor\":{cursor}}}"
        )
    }

    #[wasm_bindgen(js_name = xiuProbeClear)]
    pub fn xiu_probe_clear() {
        EVENTS.with(|e| e.borrow_mut().clear());
        GIVEN.with(|g| g.borrow_mut().clear());
        QUEUED.with(|q| q.borrow_mut().clear());
    }
}

/// What a frame drew, for a check's probe (`--features probe` only).
#[cfg(feature = "probe")]
pub fn probe_drawn(overlay: bool, rows: usize, cursor: bool) {
    probe::drawn(overlay, rows, cursor);
}

/// Puts the textarea at the cursor (CSS pixels), so an input method's candidates open beside it.
pub fn place(input: &HtmlTextAreaElement, x: f64, y: f64, height: f64) {
    let style = input.style();
    let _ = style.set_property("left", &format!("{x:.0}px"));
    let _ = style.set_property("top", &format!("{y:.0}px"));
    let _ = style.set_property("height", &format!("{height:.0}px"));
}
