//! Xiu's own text input in a browser (0.22.1): a textarea made here, kept out of sight beside the
//! cursor, which holds the keyboard's focus in place of the canvas. Through it come what a key
//! event alone never brings: a paste, an input method's composition, and text a browser inserts
//! by other means (an on-screen keyboard, dictation, a test's `Input.insertText`). Its events are
//! read here in Rust (web-sys closures, no JavaScript of the page's own) and queued for the shell
//! as `xiu_core::browser` says; the queue is taken at the next frame.
//!
//! The canvas keeps its place for focus: a click on it, or a Tab into it, gives the focus to the
//! textarea at once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    ClipboardEvent, CompositionEvent, Event, HtmlCanvasElement, HtmlTextAreaElement, InputEvent,
    KeyboardEvent,
};
use winit::window::Window;
use xiu_core::browser::{Input, Keydown, after_input, before_input, keydown};
use xiu_core::shell::{Effect, Key, Shell};

/// The textarea's class (its look is in xiu.css: out of sight, nothing of its own shown).
pub const INPUT_CLASS: &str = "xiu-input";

/// What came from the textarea, for the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Key(Key),
    /// Text that came all at once: typed, each line end entering its line.
    Text(String),
    /// An input method's composition so far (empty: none).
    Preedit(String),
}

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

    let push = {
        let (queue, window) = (queue.clone(), window.clone());
        move |typed: Typed| {
            queue.borrow_mut().push(typed);
            window.request_redraw();
        }
    };

    // keys that type nothing; those that type are left to the browser, read at beforeinput
    listen(&input, "keydown", {
        let push = push.clone();
        move |event: KeyboardEvent| {
            let key = keydown(
                &event.key(),
                event.key_code(),
                event.is_composing(),
                event.ctrl_key(),
                event.alt_key(),
                event.meta_key(),
            );
            match key {
                Some(Keydown::Key(key)) => {
                    event.prevent_default();
                    push(Typed::Key(key));
                }
                Some(Keydown::Keep) => event.prevent_default(),
                None => {}
            }
        }
    });
    // text inserted (a key's character, insertText, an on-screen keyboard), line ends, deletions
    listen(&input, "beforeinput", {
        let push = push.clone();
        move |event: InputEvent| match before_input(
            &event.input_type(),
            event.data().as_deref(),
            event.cancelable(),
        ) {
            Some(Input::Text(text)) => {
                event.prevent_default();
                push(Typed::Text(text));
            }
            Some(Input::Key(key)) => {
                event.prevent_default();
                push(Typed::Key(key));
            }
            Some(Input::Drop) => event.prevent_default(),
            None => {}
        }
    });
    listen(&input, "paste", {
        let push = push.clone();
        move |event: ClipboardEvent| {
            event.prevent_default();
            let text = event
                .clipboard_data()
                .and_then(|d| d.get_data("text/plain").ok())
                .unwrap_or_default();
            if !text.is_empty() {
                push(Typed::Text(text));
            }
        }
    });
    // whether an input method composes: between compositionstart and compositionend (WebKit's last
    // input of a composition comes before its compositionend, with isComposing false)
    let composing = Rc::new(Cell::new(false));
    listen(&input, "compositionstart", {
        let composing = composing.clone();
        move |_: CompositionEvent| composing.set(true)
    });
    listen(&input, "compositionupdate", {
        let push = push.clone();
        move |event: CompositionEvent| push(Typed::Preedit(event.data().unwrap_or_default()))
    });
    listen(&input, "compositionend", {
        let (push, area, composing) = (push.clone(), input.clone(), composing.clone());
        move |event: CompositionEvent| {
            composing.set(false);
            push(Typed::Preedit(String::new()));
            let text = event.data().unwrap_or_default();
            if !text.is_empty() {
                push(Typed::Text(text));
            }
            area.set_value("");
        }
    });
    // what got into the textarea with no beforeinput taken (a script's value and its plain input
    // event, a beforeinput that could not be cancelled) is typed once (0.22.3); a composition's
    // text stays until compositionend; nothing else ever stays there
    for name in ["input", "change"] {
        listen(&input, name, {
            let (push, area, composing) = (push.clone(), input.clone(), composing.clone());
            move |event: Event| {
                let typed = event.dyn_ref::<InputEvent>();
                if composing.get() || typed.is_some_and(|e| e.is_composing()) {
                    return;
                }
                let kind = typed.map(|e| e.input_type());
                if let Some(text) = after_input(kind.as_deref(), &area.value(), false) {
                    push(Typed::Text(text));
                }
                area.set_value("");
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

/// Listens to `name` events on `target` for as long as the page lives.
fn listen<E: JsCast + 'static>(
    target: &web_sys::EventTarget,
    name: &str,
    mut act: impl FnMut(E) + 'static,
) {
    let handler = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        if let Ok(event) = event.dyn_into::<E>() {
            act(event);
        }
    });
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
