//! Keyboard routing used by the focusable textarea. The browser owns IME and ordinary
//! System text. An explicit mapping or diagnostic consumes the originating keydown.

use xiu_core::browser::{IME_KEY_CODE, Typed};
use xiu_core::shell::{Effect, Shell};

use crate::keyboard::{Keyboard, Route, Stroke};

/// A browser can send an insertText even after the physical keydown was cancelled. Match
/// only that key's OS text in this event-loop task. A later virtual insertion stays its own.
#[derive(Default)]
pub struct Followup {
    generation: u64,
    expected: Option<String>,
}

impl Followup {
    pub fn arm(&mut self, text: Option<String>) -> Option<u64> {
        self.generation = self.generation.wrapping_add(1);
        self.expected = text;
        self.expected.as_ref().map(|_| self.generation)
    }

    pub fn end(&mut self, generation: u64) {
        if self.generation == generation {
            self.expected = None;
        }
    }

    pub fn consumes(&mut self, name: &str, kind: &str, text: &str) -> bool {
        let matches = kind == "insertText" && self.expected.as_deref() == Some(text);
        if name != "beforeinput" || !matches {
            self.expected = None;
        }
        matches
    }
}

pub fn physical(
    keyboard: &mut Keyboard,
    shell: &mut Shell,
    key: &Stroke,
    ime: bool,
    key_code: u32,
    now: u64,
) -> bool {
    let composing = ime || key_code == IME_KEY_CODE || key.logical == "Process";
    if composing && !keyboard.exclusive(now) {
        return false;
    }
    if !composing
        && !keyboard.exclusive(now)
        && xiu_core::overlay::is_shortcut(
            &key.code,
            key.mods.control_key(),
            key.mods.shift_key(),
            key.mods.alt_key(),
            key.mods.super_key(),
        )
    {
        return false;
    }
    matches!(keyboard.route(shell, key, now), Route::Taken(_))
}

pub fn deliver(keyboard: &mut Keyboard, shell: &mut Shell, item: Typed, now: u64) -> Effect {
    match item {
        Typed::ToggleOverlay => {
            keyboard.dismiss();
            shell.toggle_overlay()
        }
        _ if keyboard.exclusive(now) => Effect::None,
        Typed::Key(key) => keyboard.editor(shell, key, now),
        Typed::Text(text) => keyboard.paste(shell, &text, now),
        Typed::Preedit(text) => shell.set_preedit(&text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::ModifiersState;
    use xiu_core::shell::{Key, Platform, ShellInfo};
    use xiu_term::layout::Layout;

    #[test]
    fn a_prevented_hardware_insert_is_dropped_once_and_an_old_timer_cannot_drop_new_input() {
        let mut follow = Followup::default();
        let first = follow.arm(Some("a".into())).unwrap();
        let second = follow.arm(Some("z".into())).unwrap();
        follow.end(first);
        assert!(follow.consumes("beforeinput", "insertText", "z"));
        assert!(follow.consumes("input", "insertText", "z"));
        assert!(!follow.consumes("input", "insertText", "z"));
        let _ = follow.arm(Some("z".into()));
        assert!(!follow.consumes("beforeinput", "insertFromPaste", "z"));
        let last = follow.arm(Some("z".into())).unwrap();
        follow.end(second);
        follow.end(last);
        assert!(!follow.consumes("beforeinput", "insertText", "z"));
    }

    #[test]
    fn the_browser_owns_system_text_and_ime_while_mapped_hardware_and_scan_events_are_taken() {
        let mut shell = Shell::new(ShellInfo {
            version: "test".into(),
            renderer: "test".into(),
            adapter: "test".into(),
            account: "browser".into(),
            platform: Platform::Browser,
        });
        if !shell.overlay() {
            shell.toggle_overlay();
        }
        let mut keyboard = Keyboard::default();
        let mut key = Stroke {
            code: "KeyZ".into(),
            scan: None,
            logical: "z".into(),
            text: Some("z".into()),
            pressed: true,
            repeat: false,
            mods: ModifiersState::empty(),
            altgr: false,
            caps: false,
            numlock: None,
        };
        assert!(!physical(&mut keyboard, &mut shell, &key, false, 90, 0));
        deliver(
            &mut keyboard,
            &mut shell,
            Typed::Text("keymap set german".into()),
            1,
        );
        deliver(&mut keyboard, &mut shell, Typed::Key(Key::Enter), 2);
        assert_eq!(keyboard.layout(3), Layout::parse("german").unwrap());
        assert_eq!(keyboard.saved(), Layout::parse("german").unwrap());
        assert!(!physical(&mut keyboard, &mut shell, &key, true, 229, 4));
        assert!(physical(&mut keyboard, &mut shell, &key, false, 90, 5));
        assert_eq!(shell.input().0, "y");
        keyboard.menu();
        keyboard.page.key("Enter", true, Layout::System);
        assert!(physical(&mut keyboard, &mut shell, &key, false, 90, 6));
        key.pressed = false;
        assert!(physical(&mut keyboard, &mut shell, &key, false, 90, 7));
        deliver(
            &mut keyboard,
            &mut shell,
            Typed::Text("dictation".into()),
            8,
        );
        assert_eq!(shell.input().0, "y");
    }
}
