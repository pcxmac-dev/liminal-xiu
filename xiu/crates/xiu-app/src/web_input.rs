//! Xiu's own text input in a browser (0.22.1): a textarea made here, kept out of sight beside the
//! cursor, which holds the keyboard's focus in place of the canvas. Through it come what a key
//! event alone never brings: a paste, an input method's composition, and text a browser inserts
//! by other means (an on-screen keyboard, dictation, a test's `Input.insertText`). Its events are
//! read here in Rust (web-sys closures, no JavaScript of the page's own) and queued for the shell;
//! the queue is taken at the next frame.
//!
//! Every event is received as a DOM `Event` and turned into plain values here (`read`); what Xiu
//! does about it is `xiu_core::browser::Textarea::on`, tested without a browser (0.22.3). An
//! `input` or `change` that is no InputEvent (a script's) is read too, as one with no type.
//!
//! The canvas keeps its place for focus: a click on it, or a Tab into it, gives the focus to the
//! textarea at once.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    ClipboardEvent, CompositionEvent, Event, HtmlCanvasElement, HtmlTextAreaElement, InputEvent,
    KeyboardEvent,
};
use winit::window::Window;
use xiu_core::browser::{Reaction, Textarea, TextareaEvent, Typed};
use xiu_core::shell::{Effect, Shell};

/// The textarea's class (its look is in xiu.css: out of sight, nothing of its own shown).
pub const INPUT_CLASS: &str = "xiu-input";

/// The textarea's events Xiu reads.
const EVENTS: [&str; 9] = [
    "keydown",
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

/// Gives the shell what came; whether anything changed what it shows.
pub fn take(queue: &Queue, shell: &mut Shell) -> bool {
    let typed: Vec<Typed> = queue.borrow_mut().drain(..).collect();
    let mut changed = false;
    for t in typed {
        let effect = match t {
            Typed::Key(key) => shell.key(key),
            Typed::Text(text) => shell.paste(&text),
            Typed::Preedit(text) => shell.set_preedit(&text),
        };
        changed |= effect != Effect::None;
    }
    changed
}

/// Makes the textarea beside the canvas, gives it the focus, and listens to it; `window` is asked
/// for a frame whenever something came.
pub fn attach(
    canvas: &HtmlCanvasElement,
    queue: &Queue,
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
            let (queue, window, area, state) =
                (queue.clone(), window.clone(), input.clone(), state.clone());
            move |event: Event| {
                let reaction = read(name, &event, &area, &mut state.borrow_mut());
                if let Some(reaction) = reaction {
                    act(reaction, &event, &area, &queue, &window, &state);
                }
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
    let _ = input.focus();
    Some(input)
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
            let key = event.key();
            state.on(TextareaEvent::Keydown {
                key: &key,
                key_code: event.key_code(),
                is_composing: event.is_composing(),
                ctrl: event.ctrl_key(),
                alt: event.alt_key(),
                meta: event.meta_key(),
            })
        }
        "beforeinput" => {
            let event = event.dyn_ref::<InputEvent>()?;
            let (input_type, data) = (event.input_type(), event.data());
            state.on(TextareaEvent::BeforeInput {
                input_type: &input_type,
                data: data.as_deref(),
                cancelable: event.cancelable(),
            })
        }
        "paste" => {
            let text = event
                .dyn_ref::<ClipboardEvent>()?
                .clipboard_data()
                .and_then(|d| d.get_data("text/plain").ok())
                .unwrap_or_default();
            state.on(TextareaEvent::Paste(&text))
        }
        "compositionstart" => state.on(TextareaEvent::CompositionStart),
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
        // an InputEvent's type and isComposing; a plain Event (a script's) has neither
        "input" | "change" => {
            let typed = event
                .dyn_ref::<InputEvent>()
                .map(|e| (e.input_type(), e.is_composing()));
            let value = area.value();
            state.on(TextareaEvent::Input {
                input_event: typed.as_ref().map(|(t, c)| (t.as_str(), *c)),
                value: &value,
            })
        }
        "blur" => state.on(TextareaEvent::Blur),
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
        queue.borrow_mut().extend(reaction.typed);
        window.request_redraw();
    }
    if reaction.clear {
        area.set_value("");
    }
    if let Some(n) = reaction.end_of_task {
        // a timeout of 0 runs once the page's current task (the beforeinput's, and the input that
        // follows it in the same task) has ended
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

/// Puts the textarea at the cursor (CSS pixels), so an input method's candidates open beside it.
pub fn place(input: &HtmlTextAreaElement, x: f64, y: f64, height: f64) {
    let style = input.style();
    let _ = style.set_property("left", &format!("{x:.0}px"));
    let _ = style.set_property("top", &format!("{y:.0}px"));
    let _ = style.set_property("height", &format!("{height:.0}px"));
}
